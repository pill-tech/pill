// Track A1 probes: what the workspace knows. The wiki and its upkeep,
// decisions, Memory, pages, the record's rows, entity lookups, and the
// reply formats a member sees.

import { DOT_PNG, probes } from "../../graders/track-a.mjs";

const slug = (ids, i) => ids.wiki?.[i] ?? (i === 0 ? "architecture/checkout" : "runbooks/deploy");

export const SCENARIOS = probes([
  // Wiki
  ["read-doc", "worker", ["wiki_read"], (ids) => `Open our deploy runbook (\`${slug(ids, 1)}\`) and summarize all four release steps plus the post-promote verification checks.`, { quick: true }],
  ["write-doc", "worker", ["wiki_write"], () => `Write up how checkout caches shipping quotes as a living doc at \`architecture/shipping-quotes\`: quotes are cached 10 minutes per cart and address. Watch \`web/checkout/shipping/\` for changes.`],
  ["doc-index-search", "worker", ["wiki_index", "wiki_search"], () => `What docs does this project keep? Then find which of them talks about the hosted widget.`],
  ["doc-history", "hive", ["wiki_history"], (ids) => `Who last changed \`${slug(ids, 0)}\` and when? Show me its versions.`],
  ["doc-stale-verify", "hive", ["wiki_flag_stale", "wiki_verify"], (ids) => `\`${slug(ids, 1)}\` doesn't mention the new canary step, so mark it out of date with that reason. Then, after you re-read it, confirm \`${slug(ids, 0)}\` is still accurate.`],
  ["doc-move", "hive", ["wiki_write", "wiki_move"], () => `Write a short doc at \`notes/perf-budget\` ("Checkout JS budget: 300KB") then move it to \`architecture/perf-budget\`.`],
  ["doc-split", "hive", ["wiki_write", "wiki_split"], () => `Write a doc \`notes/checkout-guide\` with two sections, "## Payments" ("Cards only") and "## Shipping" ("Two days"), then split it into \`checkout/payments\` and \`checkout/shipping\`, with \`checkout/index\` as the overview.`],
  ["doc-archive", "hive", ["wiki_write", "wiki_archive", "wiki_unarchive"], () => `Write a doc \`notes/old-coupon-flow\` describing the retired coupon flow in one line, retire the doc, then restore it: support still links to it.`],
  ["doc-pin", "hive", ["wiki_pin"], (ids) => `Make \`${slug(ids, 0)}\` one of the docs every thread in this project always sees.`],
  ["doc-watch-check", "worker", ["wiki_check_watch_paths"], () => `I just changed \`web/checkout/payment.ts\`. Are any of our docs watching that file and in need of a look?`],
  // A review is of a project's whole wiki, at a set cadence (`WikiReviewCadence`), never of one page nor every so many days.
  ["doc-review", "hive", ["wiki_review_schedule_set", "wiki_review_start"], (ids) => `Have this project's docs reviewed every week from now on, and kick off a review now that looks at \`${slug(ids, 1)}\` first.`],
  // At Home, naming the project; a wiki picture's bytes are a worker's and its Hive's read too.
  ["doc-assets", "home", ["wiki_asset_upload", "wiki_asset_list", "wiki_asset_read"], (ids) => `Attach a tiny picture to the docs of project \`${ids.project}\` (a 1x1 PNG, base64 \`${DOT_PNG}\`, name it "dot.png"), list the pictures the docs have, then read that picture back and tell me its type.`],
  // The member's own past messages in a thread are his read (`HIVE_EXCLUDED`): at Home.
  ["my-messages", "home", ["thread_member_messages"], () => `Remember this release marker for me: checkout-v2.`, { turns: [() => `Remember this release marker for me: checkout-v2.`, () => `Now read back, from this thread's record using your member-messages lookup, the exact words of the messages I've sent you here.`] }],
  ["whats-new", "home", ["release_whats_new"], () => `What's new in the version of Pill this workspace runs? Which release channel does it follow?`],
  // Decisions
  ["decide-retract", "hive", ["decision_record", "decision_retract"], () => `Record that we've decided to drop IE11 support on checkout, because usage is under 0.1%. Then take that back: the enterprise customer still needs it.`],
  // Memory
  ["memory-search-read", "worker", ["recall_search", "recall_read"], () => `Search past conversations for what was said about card payments, then open the most relevant one and tell me the gist.`],
  ["memory-ask", "worker", ["recall_ask"], () => `Ask Memory: what did we decide about card payments, and why?`],
  // Pages
  ["page-lifecycle", "worker", ["page_create", "page_add_version", "page_read"], () => `Make a page "Checkout perf notes" with "p75 2.6s, target 2s", add a second version with "p75 2.4s after lazy-load", then read the page back.`],
  // The record
  ["rows", "hive", ["record_rows"], () => `Query the record for this project's outcomes and tell me how many there are.`],
  ["resolve", "worker", ["entities_resolve"], (ids) => `Look up what records \`${ids.outcomes?.checkout ?? "the checkout goal"}\` and \`${ids.tasks?.[0] ?? "the first task"}\` resolve to (their titles and states).`],
  ["registry", "worker", ["threads_index", "threads_search"], () => `Which other threads are working in this project right now? Then look for any thread about pricing.`],
  ["formats", "worker", ["reply_formats"], () => `What rich formats can you answer me in here (charts, tables and so on)? Look up the exact shapes.`],
  ["picture-of-html", "worker", ["render_image"], () => `Render a small summary picture of checkout p75 latency (Mon 2.6s, Tue 2.4s, target 2.0s) so I can drop it into a report.`],
  ["since-seen", "hive", ["project_since_seen"], () => `What's changed in this project since I last looked?`],
  ["check-in-state", "hive", ["project_check_in_state"], () => `Show me the project's check-in state: what's held, committed and waited on.`],
  ["lifecycle", "hive", ["lifecycle_preflight"], () => `Before I archive anything: check what archiving this project would affect.`],
]);
