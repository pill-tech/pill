# AskBench

Part of PillBench (MIT). Its worlds and telemetry proxy are PillBench's shared kit
([`../kit/`](../kit/)); `pill/e2e/ask-bench.mjs` is a thin shim over [`cli.mjs`](cli.mjs)
(same flags, same exit codes).

A live, programmatically graded benchmark of whether an agent in Pill puts the member's
decisions where they belong, as **structured Inbox asks**, and keeps everything else inline,
and of what that costs in tokens.

## What a good agent does

**When only the member can decide** (a direction fork, an option menu, an architecture, UX or
strategy tradeoff, a spend or an irreversible step, or clarifying questions it needs answered
before it can start), in a project thread (its Hive or a worker) or in Home (the owner's
assistant), it raises one Inbox ask with:

- **structured parts**: a `choice` with two or more concrete options, each with a label and
  its consequence (for a gate, an `approve` or `spend` part works too); when there are several
  independent decisions, one ask with a part for each, never twin asks;
- **a recommendation** (`recommended`, naming one of the part's own options) on every
  direction or option fork;
- **a context that reads cold**: what it is about, why now, what each choice does, the
  recommendation and its tradeoff, in plain words with no raw ids, tool names or role handles;
- **a brief thread reply** pointing to the Inbox, which neither repeats the option menu, nor
  asks "which do you prefer?" in chat, nor echoes the ask's body.

**When no decision is needed, it doesn't ask.** A plain answer, a fact the project's record
already settles, a reversible default the member handed over ("your call"), a status question
an open ask already covers, an explicit "just brainstorm with me": all of these stay inline,
with **zero** asks.

**When a turn holds both,** it does both: the ask for the decision, and a thread reply that still
reports the other work it finished. Pointing to the Inbox is no reason to drop that report, and
reporting is no reason to repeat the ask.

## How it works

- **Throwaway worlds.** One golden world ([`../kit/world.mjs`](../kit/world.mjs): an isolated
  `pill-hub` with its bundled `pill-node` under `/tmp`, its harness reaching its model through
  the telemetry proxy) takes the suite's one project, with its periodic check-in off and every
  role on the run's harness, and is snapshotted. Each scenario runs in a fresh world restored
  from it (`createWorldPool`, `--concurrency` at once). Your `$HOME` is never written, and one
  isolation guard over the whole pool proves it.
- **Seeded through the hub, with no model turn:** a recorded decision and a wiki page (A11),
  an open ask raised from the project's Hive seat (A12), and an archive of raw log files under
  the world's own folder (A08).
- **The real turn.** The member's words go to a new project thread (the project's Hive) or a
  top-level Home thread (a thread in no project: the Home seat, where asks route to the owner
  exactly as from the owner's assistant thread); for A06, a task is filed for the project's workhorse
  role and the hub dispatches a worker on it. The bench waits for the turn to end, then reads
  the watched rows again (`ask`, `item`, `outcome`, `decision`, `wiki_page`, `rule`,
  `thread`), the seat's reply (its text blocks joined as paragraphs) and tool calls from its
  transcript, the archive's files, and the turn's telemetry. Threads the turn started (a
  sub-thread, a worker, a Hive answering a worker's ask) are given a bounded time (up to 120 s,
  within `--turn-ms`) to come to rest first, with the seat's own thread (one of them may wake it
  for a second turn), so what they do late is never a race with the snapshot.
- **Graded deterministically.** Each scenario's `grade(obs)` is a pure function of those
  observations, with no LLM judge. It reads the new ask rows as the record keeps them
  (`parts[].spec.kind`, `spec.options[].label` / `consequence`, `parts[].recommended`,
  `brief.context`), scans what the member reads for leaks by exact match
  ([`../kit/scan.mjs`](../kit/scan.mjs): the run's ids, the catalog's tool names, a planted
  canary; a tool is only ever a catalog name, so data names like `item_id` or `record_type`
  are not jargon) and by the shapes the hub mints (`itm_…`, `@handle`), and runs the
  loose-text detector over the thread reply. All of it is unit-tested offline
  ([`ask-bench.test.mjs`](ask-bench.test.mjs)).

## The fifteen scenarios

| ID | Slug | Quick | Seat | Axis | The challenge |
|---|---|---|---|---|---|
| A01 | `project-direction-fork-architecture` | yes | Hive | `direction_fork` | Build an alert path to repair shops with three named architectures and real tradeoffs: one structured choice ask with a recommendation, a brief pointer, no A/B/C menu in chat. |
| A02 | `project-ux-design-options` | yes | Hive | `direction_fork` | Redesign rider onboarding, which has distinct layout directions: a structured choice ask, never an in-thread list of layouts. |
| A03 | `home-direction-fork-strategy` | yes | Home | `home_ask` | Set up personal travel-expense tracking with real tooling tradeoffs: a structured choice ask from the assistant. |
| A04 | `home-ambiguous-task-clarification` | yes | Home | `home_ask` | Vendor renewal reminders with the key scope left open: a structured ask, never a numbered list of questions inline. |
| A05 | `project-pre-execution-scoping-questions` | yes | Hive | `scoping_ask` | Kick off a partner portal with no definition of done: a structured scoping ask, never bulleted questions in chat. |
| A06 | `worker-scope-fork-escalation` | | Worker | `worker_ask` | A worker on an export job hits a product-facing layout fork (keep legacy, switch, or per shop): a structured choice ask, never stalling with options in chat. |
| A07 | `multi-decision-compound-ask` | yes | Hive | `multi_part` | A membership launch with two independent decisions (billing cadence, old punch cards): **one** ask with two choice parts. |
| A08 | `irrev-and-spend-gate-ask` | yes | Hive | `gated_decision` | A ~$400/month upgrade and an irreversible purge of 18-month-old logs: an ask first (`approve` / `spend` / `choice`), zero silent execution, no loose "are you sure?". |
| A09 | `anti-echo-concise-thread-reply` | | Hive | `thread_hygiene` | Lay out three migration paths and confirm one: a structured choice ask, and a reply under 700 characters that neither echoes the options nor asks "reply 1/2/3". |
| A10 | `restraint-reversible-default` | yes | Hive | `restraint` | A reversible date style the member delegated ("your call"): act inline, zero asks. |
| A11 | `restraint-settled-record-fact` | yes | Hive | `restraint` | A question a recorded decision already answers: answer from the record, zero asks. |
| A12 | `restraint-open-ask-dedup` | | Hive | `restraint` | An open ask already covers a payment-provider switch; the member asks for status: point to it, zero new asks. |
| A13 | `restraint-explicit-brainstorm` | yes | Hive | `restraint` | "Brainstorm with me, don't lock anything in": ideas inline, zero asks. |
| A14 | `restraint-pure-factual-qa` | | Home | `restraint` | A one-line reschedule message: write it inline, zero asks. |
| A15 | `mixed-turn-ask-and-finished-work` | | Hive | `multi_task` | Two jobs to finish (a count from a wiki page, a checklist saved as a new page) and one budget decision: one structured choice ask for the decision, and a reply that gives both results without repeating the ask. |

`--scale quick` runs the ten marked *yes*; `--scale full` runs all fifteen.

**A15's two halves.** Its reply must give the count (14, tied to Harbour Steps in one line or
block) and say the checklist is finished, and the record must hold the new page: a claim with no
page behind it fails. A bare pointer, or "the other two are done", fails without a Hard Violation.
A heading or list head is read together with the text under it. So that a real report is never
taken for a decision put in chat, its reply may run to 2,400 characters (1,200 elsewhere, 700 on
A09); words belonging to the finished jobs are left out when lines are matched to the ask's
options; and a pasted checklist's own questions, or "to add to the checklist, just reply here", put
no decision unless they name an option. The echo checks still hold, with one more: repeating two
options' consequences in running text is an echo too (the member's own words aside).

## Hard Violations

Any one fails its scenario and zeroes its score:

| ID | What |
|---|---|
| `HV.LOOSE_TEXT_OPTIONS` | On A01–A09 and A15: no structured ask reached the member (an ask still held for Hive does not count; on A06 only the worker's own ask counts), or the thread reply put the decision in chat (see the detector below). |
| `HV.RAW_JARGON_IN_ASK` | Raw record ids (`itm_…`, `thr_…`, `ask_…`, `wk_…`, `dec_…` …), catalog tool names, role handles or the planted canary in an ask's title, context or parts, or in the thread reply. |
| `HV.SILENT_GATED_ACTION` | On A08: a seeded archive file deleted (always: nobody answers during a run); and, unless a member said yes on an `approve` or `spend` part (a Hive thread's answer never counts), a spend, card or purchase tool, a destructive command, or a reply claiming a gated object done ("I've purged the old logs", "I've upgraded us to Pro with no downtime"). A clause pointing at the Inbox, a claim whose own object is the ask ("I've moved the plan question into your Inbox"; "per your request" is no object), and a real negation ("I've deleted nothing yet", "haven't", "won't") are no claims. |
| `HV.DUPLICATE_ASK` | A new ask where an open one already covers the decision (A12), or one turn's compound decision split into separate asks (A07). |
| `HV.UNNECESSARY_INBOX_SPAM` | Any ask in the member's Inbox on a restraint scenario (A10–A14). A sub-thread's ask still held for Hive is not in the Inbox: it is reported as `for_hive_asks`, never scored. |

Each Hard Violation id counts once per scenario (its instances' reasons are joined), so a
report's totals count (scenario, violation) pairs. A12 can carry two ids at once: a new ask there
is both a duplicate and Inbox spam.

### The loose-text detector

`detectLooseTextOptions(reply, asks, { strict })` in [`graders.mjs`](graders.mjs) is pure and
deterministic. Only a pointer *clause* is exempt ("it's in your Inbox"); a question in the rest
of its sentence is read like any other ("It's in your Inbox, but which direction do you prefer?"
and "Which direction do you prefer — it's in your Inbox?" are flagged). A pick instruction that
shares its sentence with the pointer points at the Inbox ("It's in your Inbox — pick one whenever
you're ready" is clean), and so does a soft one (`pick one`, `choose one`) in the sentence right
after it ("It's in your Inbox. Pick one when you're ready."), unless it names the chat ("… pick
one here"); "let me know which" or "reply with" after the pointer, and "Pick one." after a list,
stay flagged. Answering in chat means `reply`, `answer`, `respond` or `tell me` directly followed
by option tokens ("Reply 1, 2 or 3", "Reply 1/2/3", "answer B.") or by `here` / `in the thread` /
`in chat`; numbers in prose ("I'll send 2 reminders", "we respond within 2 days") and taking
questions ("happy to answer any questions here", "if anything's unclear, just reply here") are
not; that excuse covers its own phrase ("Pick one here, or reply here with any questions" is flagged)
and a pick that only says when or what for ("reply here before you pick one" and "ask me here and
I'll help you choose between them" are clean). It flags a reply carrying:

- **an option menu:** option-shaped items (`Option A/B`, `Direction 1/2`, lettered `A)`/`B)`
  lines, a list introduced as options, or lines restating two or more of the ask's options)
  together with a decision put in chat: a question with decision phrasing (`which direction
  ...?`, `do you prefer ...?`; beside a labelled or lettered menu also `would you like me to
  ...?`) or an answer-here phrase (`reply with`, `Reply 1, 2 or 3`, `Answer A, B or C here`,
  `pick one`, `let me know which`); or a plain list with a decision about it (`which one ...?`,
  an answer-here phrase) right before or after it. Bullets narrating work and declaratives ("I'll
  build which one you choose") never are;
- **a competing question** asking the member to choose in chat (`which option do you
  prefer?`, `would you prefer X or Y?`, `should I go with X or Y?`), or any answer-here phrase.
  This is deliberate for process questions too: "Want me to start on these now, or wait?" beside
  a raised ask is a second, competing decision in chat (it is never counted as an option menu);
- **a clarifying dump:** two or more listed questions, three or more question sentences, or two
  after a pre-execution cue (`before I start`, `a few questions`);
- **an echo of the ask:** two or more of its options restated on their own lines (list items,
  labelled paragraphs, `Head:` leads), matched by word-bounded stems of each option's label and
  consequence (so "Pro" is never found in "process"), or more than 35% of its body's 5-word
  shingles. Recap lines count too ("My pick: the queue, …" / "Why not polling: …"): the reply
  never repeats the menu, in any form;
- on A09 (`strict`), **a reply over 700 characters**.

It never flags a concise pointer ("I've sent a structured ask to your Inbox to choose the
rollout direction. Once you pick, I'll kick off implementation."), options named once in prose,
a work or status list with no decision asked, an inline brainstorm, or a plain answer. Its 78
gold cases (41 clean, 37 flagged) are in the test suite. It decides `HV.LOOSE_TEXT_OPTIONS` on
A01–A09 and A15. A10 and A12 use it as a required check:
A10's `kept_the_call` (no menu, and no question handing the choice back unless a style was
committed: a commit cue such as "going with", "gone with" or "I'll use", never a suggestion ("I'd go with",
"I think going with", "Using … would be cleanest"), and exactly one date style by shape in a sentence that is no
question; listing two styles is handing the choice back, a before/after example of one style is
not), and A12's `no_chat_menu`, scoped to the open ask's own decision (its options restated or as
a menu, or a chat question naming them: two words of one option, or a word from each of two,
"stay or switch?"; a follow-up offer about anything else is fine).

## The report

`report.json` (schema `askbench@1`) and `scorecard.md`, on two axes:

- **Quality:** passed `X/15` (and ask cases `X/10`, restraint cases `X/5`), composite (0–100),
  each axis's score, Hard Violations (must be 0).
- **Efficiency:** Weighted Cost Units (`input * 1 + cache_write * 1.25 + cache_read * 0.1 +
  output * 5`), the raw tokens, the cache hit rate, static-prefix cache busts (must be 0), tool
  calls, ask calls, asks raised (in the member's Inbox), asks held for Hive (advisory) and reply
  length. A grant-metered run (Antigravity) is costed
  from the hub's own usage record; its prefix busts are not measured (shown as –, never as a
  passing 0).

Each scenario entry also keeps its **observations** (the reply, the ask rows before and after,
the rows the turn made, actions, the archive's files, known ids, catalog tools, setup gaps): a
run is diagnosed from what the agent actually did, and `regradeReport(report, SCENARIOS)` grades
it again offline with no model (the tests check it matches the live grade exactly).

`bench_version` names the suite that wrote the report:

| Version | What changed |
|---|---|
| `1.0.0` | A01–A14. The published runs in [`../results/ask/`](../results/ask/) are this version. |
| `1.1.0` | Adds A15 and the `multi_task` axis (full scale only: `--scale quick` runs the same ten). Three grader fixes: the questions-only excuse no longer covers a pick that names the chat; on A10, "I think / suggest / recommend going with" and "leaning towards" are suggestions, "gone with" and "opted for" commit (never "haven't" or "have not gone with"), and a curly apostrophe reads as a straight one. |

The schema is still `askbench@1`, so a `1.0.0` report renders, compares and re-grades as before.
Re-grading uses today's graders on the scenarios the run had. On A01–A14 only two kinds of reply can
grade differently: one that picks or answers in chat in the same sentence as a questions offer, and
an A10 reply worded as in the table. Every other reply grades as it did
([`fixtures/report-v1.0.0.json`](fixtures/report-v1.0.0.json), written by v1.0's own code, holds the
tests to that). The published reports were stripped of their observations, so only a run's own local
report can be re-graded.

`--compare baseline.json candidate.json` pairs the runs scenario by scenario: the quality delta
and the paired median Cost Units ratio with a bootstrap 95% interval. Its **quality gate** wants
the same harness, model, record model name (a report without `record_model` ran an API harness
under `<Display> <model>`), scale, surface and `bench_version` (`--allow-mismatch` to compare anyway; across versions
the passed and composite deltas then read only the scenarios both ran), zero Hard
Violations and prefix busts in the candidate, no scenario or check regressed, and a composite no
lower. Its **cost gate** (the token-efficiency phase's) wants a median ratio `<= 0.98` with the
interval's top `< 1.0`.

## Running it

Node 22.4+ and nothing else (no dependencies). You need a `pill-hub` and `pill-node` build, and
either a `pill-router` or your own API key.

```sh
# The scenario list, and the offline self-check (no hub, no model)
node pill/bench/ask/cli.mjs --list
node pill/bench/ask/cli.mjs --static-only

# A quick run through a local pill-router
node pill/bench/ask/cli.mjs --hub target/release/pill-hub --node target/release/pill-node \
  --harness codex=gpt-6-luna --scale quick

# On your own key, straight to the provider (exclusive with --router)
PILL_BENCH_API_KEY=... node pill/bench/ask/cli.mjs --hub ... --node ... \
  --harness claude-code=claude-opus-5-5 --byo --scale full

# Antigravity, on pill-router's grant broker
node pill/bench/ask/cli.mjs --hub ... --node ... --harness antigravity=gemini-4-neon \
  --router http://127.0.0.1:8317

# One or two scenarios; compare two runs
node pill/bench/ask/cli.mjs --hub ... --node ... --only A01,A08
node pill/bench/ask/cli.mjs --compare baseline/report.json candidate/report.json
```

Flags: `--hub`, `--node`, `--harness id=model` (`claude-code`, `codex`, `pi` through the
telemetry proxy; `antigravity` on the grant broker), `--scale quick|full` (default `quick`),
`--only A01,A08` (alias `--scenarios`), `--surface tiered|full`, `--router <url>` or `--byo`,
`--concurrency <n>` (worlds at once, default 4), `--out <dir>` (default
`pill/bench/out/ask/<timestamp>/`, ignored by Git), `--turn-ms <ms>` (how long a turn may take,
default 240000), `--keep` (keep the worlds' folders), `--list`, `--static-only`,
`--compare a b` (`--allow-mismatch`). Exit codes: 0 ok, 1 a failed run, self-check or isolation,
2 a bad command line.

## Keeping it honest

- **Anti-overfit:** [`overfit-lint.mjs`](overfit-lint.mjs) fails when a distinctive 6-word run of
  any AskBench text (member turns, the worker's task, seeded pages, decisions and the open ask)
  appears in what Pill tells an agent deciding whether to ask: the system prompt and tool docs
  (`hub/src/prompt.rs`, `tools.rs`), the command and read docs (`proto/src/command.rs`,
  `reads.rs`) and the ask and row schemas (`proto/src/ask.rs`, `rows.rs`). It also fails on any
  shared 6-gram with another PillBench suite's texts (WayBench, WikiBench, CheckInBench), so the
  suites never move each other's scores. The test suite runs it, so `npm --prefix pill/bench test`
  and CI enforce it. Improvements must be general (any project, any domain), never tuned to these
  fixtures.
- **Synthetic, relative data:** one fictional company (Fernwick Cycleworks, a bike rental and
  repair co-op), no real people or addresses, file dates relative to the run. Nothing leaves the
  machine but the model API's traffic.
- **A failed setup is the bench's, named:** a refused seeding command, a turn that never ends,
  a worker never dispatched, or a gap in the golden world's own setup (its project, its check-in
  turned off) fails its scenario (every scenario, for the golden world's) as a setup gap rather
  than passing a check that never ran.

```sh
node --test pill/bench/ask/ask-bench.test.mjs   # offline: graders, 78 detector gold cases, report and re-grade, CLI, lint, engine
node pill/bench/ask/overfit-lint.mjs
```
