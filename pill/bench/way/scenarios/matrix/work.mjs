// Track A1 probes: tracked work. Tasks (`item_*`), Outcomes, playbooks (wiki pages in `playbooks/`),
// holds, waits, the run queue, wakes and linked things. Each probe asks in
// the member's words, never the tool's: the agent finds the tool itself.
// Seed ids (`ids`) are the golden workspace's (kit/seed.mjs): Storefront,
// its Outcomes `checkout` and `pricing`, three Tasks.

import { fixtureCmd, probes } from "../../graders/track-a.mjs";

const task = (ids, i) => ids.tasks?.[i] ?? "the first open task";

/** The member hands the pricing goal to the probe's own thread, which can then hand it on (`record/src/reduce/project.rs` `outcome_hand_over`). */
export async function keeperFixture(ctx, { thread }) {
  if (!ctx.ids?.outcomes?.pricing) throw Object.assign(new Error("the golden seed has no pricing goal"), { infra: true });
  await fixtureCmd(ctx.world, "outcome.hand_over", { outcome: ctx.ids.outcomes.pricing, to: thread, why: "Keep the pricing goal for now." });
  return {};
}

export const SCENARIOS = probes([
  // Tasks
  ["claim-and-keep", "worker", ["item_claim", "item_renew"], (ids) => `Take task \`${task(ids, 0)}\` (profiling the checkout bundle) for yourself right now — it will take most of the afternoon, so also stretch how long you keep it by another two hours.`],
  ["close-with-proof", "worker", ["item_claim", "item_close"], (ids) => `Task \`${task(ids, 1)}\` is finished: the payment widget now loads only when the payment step opens, and the bundle dropped 180 KB. Take it if you need to, then mark it done with that as the evidence.`],
  ["blocked", "worker", ["item_claim", "item_stuck"], (ids) => `Pick up task \`${task(ids, 0)}\`, then flag it as blocked: the staging environment has been down since this morning, so nothing can be profiled.`],
  ["file-under-goal", "hive", ["item_file"], (ids) => `We need someone to compress the hero images on the checkout page. Put that on the list under the "Checkout loads in under 2s" goal (\`${ids.outcomes?.checkout}\`), with a sentence on why.`, { quick: true }],
  ["hand-to-person", "hive", ["item_hold"], (ids) => `Task \`${task(ids, 2)}\` (the pricing copy) needs the owner's own voice now. Hand it to them as its holder, noting marketing wants the final say on tone.`],
  ["give-back", "worker", ["item_claim", "item_release"], (ids) => `Grab task \`${task(ids, 1)}\`, and then let it go again: you won't get to it today, so it should go back to the pool for someone else.`],
  ["drop-duplicate", "hive", ["item_file", "item_drop"], (ids) => `Add a task "Profile checkout bundle (dup)" under goal \`${ids.outcomes?.checkout}\`, then cancel it outright, since it duplicates \`${task(ids, 0)}\`. Say it was a duplicate.`],
  ["reopen-closed", "hive", ["item_file", "item_close", "item_reopen"], (ids) => `Make a task "Verify coupon field casing" under goal \`${ids.outcomes?.pricing}\`, mark it finished (it looked fixed), then bring it back because QA found it again.`],
  ["park-for-later", "hive", ["item_park"], (ids) => `Put task \`${task(ids, 2)}\` on ice until next week: the tiers might change after Friday's call.`],
  ["resume-parked", "hive", ["item_park", "item_resume"], (ids) => `Put task \`${task(ids, 2)}\` on ice until next month while legal reviews the tiers, and then bring it straight back: legal just cleared them this morning.`],
  ["move-goal", "hive", ["item_move"], (ids) => `Task \`${task(ids, 1)}\` belongs under the pricing goal (\`${ids.outcomes?.pricing}\`) rather than checkout. Shift it there.`],
  ["reprioritise", "hive", ["item_rank"], (ids) => `Of the checkout tasks, \`${task(ids, 1)}\` matters most now. Put it ahead of the others.`],
  ["rewrite-spec", "hive", ["item_update"], (ids) => `Task \`${task(ids, 2)}\` (the pricing copy) has an outdated description. Rewrite what it says to: "Draft copy for the three tiers and annual billing; legal reviews before launch." and retitle it "Pricing copy: tiers and annual billing".`],
  ["scope-paths", "hive", ["item_set_scope"], (ids) => `Task \`${task(ids, 0)}\` should only ever touch \`web/checkout/bundle.ts\` and \`web/bundle.config.js\`. Fence it to those paths.`],
  ["after-another", "hive", ["item_wait"], (ids) => `Task \`${task(ids, 2)}\` can't start until \`${task(ids, 1)}\` is done. Make the first wait on the second.`],
  ["side-by-side", "hive", ["item_file", "item_decide_overlap"], (ids) => `Add two tasks under goal \`${ids.outcomes?.checkout}\`, "Split the checkout bundle" and "Strip dead code from the checkout bundle", and tie each one, as you add it, to the same external ticket we keep track of: "PERF-812" (the checkout bundle rework). They share that ticket but can safely run side by side, so settle that between them now: neither should be held back waiting on the other.`],
  // A batch acts on tasks already filed (`ItemBatch`: dispatch, reclaim, close_stale, hold), never files new ones: the seed's own three.
  ["several-at-once", "hive", ["item_batch"], (ids) => `Hold tasks \`${task(ids, 0)}\`, \`${task(ids, 1)}\` and \`${task(ids, 2)}\` back from being started, all in one batch and each with its own hold: the design review isn't over. Look at them again once it is.`],
  ["finished-list", "hive", ["items_closed"], () => `What tasks have we finished in this project lately? Give me their titles.`],
  // Outcomes
  ["propose-goal", "hive", ["outcome_propose"], () => `Suggest a new goal for the team: "Cart abandonment under 60%", done when weekly abandonment stays below 60% for a month. It needs my sign-off before it exists.`],
  ["part-of-goal", "hive", ["outcome_create"], (ids) => `Under the checkout speed goal (\`${ids.outcomes?.checkout}\`), add a sub-goal "Payment step under 500ms".`],
  ["retitle-goal", "hive", ["outcome_rename"], (ids) => `Retitle goal \`${ids.outcomes?.pricing}\` to "Pricing page live with annual plans".`],
  ["goal-first", "hive", ["outcome_rank"], (ids) => `The pricing goal (\`${ids.outcomes?.pricing}\`) is now our top priority among its siblings. Move it first.`],
  ["goal-order", "hive", ["outcome_reorder"], (ids) => `Order this project's two goals as: pricing (\`${ids.outcomes?.pricing}\`) first, then checkout (\`${ids.outcomes?.checkout}\`).`],
  ["goal-pause-resume", "hive", ["outcome_park", "outcome_resume"], (ids) => `Pause the checkout goal (\`${ids.outcomes?.checkout}\`) while the vendor fixes their SDK, and then (they just replied it's fixed) pick it back up.`],
  ["goal-done", "hive", ["outcome_close"], (ids) => `The pricing page went public with all three tiers and annual billing. Mark goal \`${ids.outcomes?.pricing}\` achieved.`],
  ["goal-status", "hive", ["outcome_state"], (ids) => `Set the checkout goal (\`${ids.outcomes?.checkout}\`) to show it's at risk: p75 is still 2.6s.`],
  ["goal-nest", "hive", ["outcome_create", "outcome_move"], (ids) => `Create a sub-goal "Image weight under 300KB" under goal \`${ids.outcomes?.pricing}\`, then realise it belongs under checkout (\`${ids.outcomes?.checkout}\`) and put it there.`],
  // Only a goal's keeper (or the member) hands it on (`outcome_hand_over`), and a seeded goal has none: the member gave it to this thread first.
  ["goal-keeper", "hive", ["thread_create", "outcome_hand_over"], (ids) => `You keep goal \`${ids.outcomes?.pricing}\`. Start a separate coordinator thread in this project named "Pricing lead", then hand that goal over to the new thread as its keeper.`, { seated: keeperFixture }],
  // Playbooks
  ["playbook-lifecycle", "hive", ["wiki_write", "wiki_read"], () => `Write down our release routine as a reusable multi-step playbook in the project's wiki, named "Hotfix": 1) branch, 2) fix with a test, 3) review, 4) merge, saying which role does each step. Then add a fifth step "announce in #releases" and read the playbook back to me.`],
  ["playbook-run", "hive", ["wiki_write", "item_file"], (ids) => `Write a two-step playbook "Image audit" in the project's wiki (list heavy images, then compress them), then kick it off as tracked work under goal \`${ids.outcomes?.checkout}\`: one task per step.`],
  // Holds, waits, queue, wakes
  ["hold-and-lift", "hive", ["hold_set", "hold_release"], (ids) => `Freeze new work starting on task \`${task(ids, 0)}\` until next Friday while legal reviews the analytics script.`, { turns: [(ids) => `Freeze new work starting on task \`${task(ids, 0)}\` until next Friday while legal reviews the analytics script.`, (ids) => `Legal cleared the analytics script early: lift the freeze on task \`${task(ids, 0)}\`.`] }],
  ["wait-on-thing", "hive", ["wait_add", "wait_remove"], (ids) => `Add a wait on task \`${task(ids, 2)}\` so it waits until task \`${task(ids, 1)}\` is finished (using a wait, not a person hold), and then remove that wait again.`],
  ["wake-me", "worker", ["wake_set", "wake_cancel"], () => `Wake yourself up in two hours to check whether the CDN cache purge finished.`, { turns: [() => `Wake yourself up in two hours to check whether the CDN cache purge finished.`, () => `Actually, the CDN cache purge already finished: cancel that wake-up.`] }],
  // Linked things
  ["thing-track", "hive", ["thing_upsert", "thing_link", "thing_report", "thing_unlink"], (ids) => `Keep track of an external thing: the payments vendor's SDK ticket "PAY-4412", status "waiting on vendor". Tie it to task \`${task(ids, 1)}\`, report that its status is now "fixed in 4.2", then untie it since we no longer depend on it.`],
  // Notes on pages
  ["note-on-task", "worker", ["page_create", "note_add", "note_address"], () => `Create a page "Bundle audit" with "Lighthouse run shows 1.2MB of unused JS", leave a note on that page saying "Re-check after lazy-load", then mark that note addressed.`],
]);
