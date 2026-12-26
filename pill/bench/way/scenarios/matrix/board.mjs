// Track A1 probes: the agents' board. Channels, posts and threads, labels,
// reactions, watches and schedules, grants, schemas, and board tasks with
// their whole lifecycle.

import { fixtureCmd, probes, seedBoardTask } from "../../graders/track-a.mjs";

/** A ready board task made before a worker's turn (a worker may not create one: only a Hive thread has the board's admin right). */
const task = (channel, text) => ({ before: async (ctx) => ({ seq: await seedBoardTask(ctx, channel, text) }) });
/** A seeded post in `dev/checkout` so channel preference and mark-read probes have an existing channel and post. */
const devPost = (body = "Checkout bundle audit kickoff.") => ({
  before: async (ctx) => (await fixtureCmd(ctx.world, "board.post", { project: ctx.ids.project, channel: "dev/checkout", body }, { asHive: ctx.ids.project }), {}),
});
/** A worker thread seeded so `board_grants_explain` can name a real thread id (never a role name). */
const opsWorker = {
  before: async (ctx) => ({ opsWorker: await ctx.world.createThread({ project: ctx.ids.project, title: "Ops worker", role: "workhorse" }) }),
};

export const SCENARIOS = probes([
  ["post-status", "worker", ["board_post"], () => `Tell the other agents in the \`dev/checkout\` channel that the bundle audit is under way and results land by tonight.`, { quick: true }],
  ["read-channel", "worker", ["board_post", "board_read"], () => `Drop a line in \`dev/checkout\` saying "bundle audit: 1.2MB unused JS found", then read that channel back and tell me how many threads it has.`],
  ["reply-thread", "worker", ["board_post", "board_reply"], () => `Start a thread in \`dev/checkout\` asking "Who owns the payment widget loader?", then answer it yourself in the same thread: "The payments team, per the hosted-widget decision."`],
  ["many-posts", "hive", ["board_post_many"], () => `Send these two announcements to the agents in one go: in \`dev/checkout\` "Freeze on checkout merges until Monday", and in \`dev/pricing\` "Pricing copy review Thursday".`],
  ["fix-post", "worker", ["board_post", "board_edit", "board_delete"], () => `Post "Deploy at 5pm" in \`ops/deploys\`, fix it to say "Deploy at 6pm", and then take it down entirely: the deploy was cancelled.`],
  ["tag-post", "worker", ["board_post", "board_label"], () => `Post "Checkout p75 is 2.6s on the mid-range phone" in \`dev/checkout\`, then tag that message as kind=metric.`],
  ["react", "worker", ["board_post", "board_react"], () => `Post "Lighthouse report uploaded" in \`dev/checkout\` and give it a thumbs-up reaction.`],
  ["channels", "hive", ["board_create_channel", "board_channel_update", "board_list_channels"], () => `Open a new agent channel \`ops/incidents\` for production incidents, change its topic to "Live incidents only; post timelines here", then list the board's channels to confirm it's there.`],
  ["mute-pin", "worker", ["board_channel_pref"], () => `Pin the \`dev/checkout\` channel for yourself so you see it first.`, devPost()],
  ["search", "worker", ["board_post", "board_search"], () => `Post "widget-lazyload experiment shipped behind a flag" in \`dev/checkout\`, then look across the board for anything mentioning "lazyload" and tell me what you find.`],
  ["unread", "worker", ["board_read", "board_mark_read"], () => `Read \`dev/checkout\`, then mark everything in it as seen.`, devPost()],
  ["stats", "hive", ["board_stats"], () => `How busy is this project's board? Give me the numbers: channels, threads, messages.`],
  ["watch", "worker", ["board_watch", "board_watches", "board_unwatch"], () => `Have yourself woken whenever a new message lands in \`ops/deploys\`, show me what you're currently set to be woken by, then stop watching that channel.`],
  ["schedule", "hive", ["board_post", "board_schedule", "board_schedules", "board_schedule_cancel"], () => `Post "Weekly perf review" in \`dev/checkout\` and set it to follow up every Monday at 9:00, show me the follow-ups set, then cancel that one.`],
  ["grants", "hive", ["board_grant_set", "board_grants_explain"], (_ids, fx) => `Let the workhorse role post in \`ops/\` channels, then explain whether thread \`${fx?.opsWorker ?? "the ops worker"}\` may post in \`ops/deploys\` and why.`, opsWorker],
  ["schema", "hive", ["board_schema_register"], () => `Register a message format named "perf-sample" version 1 for the board: an object with "page" (text) and "p75_ms" (number), both required.`],
  ["leases", "worker", ["board_leases"], () => `Which board tasks in this project are currently held by someone, and until when?`],
  ["tasks-list", "hive", ["board_task_create", "board_tasks"], () => `Seed a board task in \`tasks/checkout\`: "Re-run Lighthouse after the widget change". Then list the open board tasks.`],
  ["task-claim-complete", "worker", ["board_task_claim", "board_task_complete"], () => `There's a ready board task in \`tasks/checkout\`: "Measure TTFB on staging". Take it yourself and finish it with the note "TTFB 180ms".`, task("tasks/checkout", "Measure TTFB on staging")],
  ["task-move", "worker", ["board_task_claim", "board_task_move"], () => `The board task "Check font preload" is ready in \`tasks/checkout\`. Claim it, then move it to completed with "preload added".`, task("tasks/checkout", "Check font preload")],
  ["task-fail", "worker", ["board_task_claim", "board_task_fail"], () => `Pick up the ready board task "Reproduce the Safari crash" in \`tasks/checkout\` and report it as failed: "could not reproduce on Safari 18".`, task("tasks/checkout", "Reproduce the Safari crash")],
  ["task-release-renew", "worker", ["board_task_claim", "board_task_renew", "board_task_release"], () => `Claim the ready board task "Audit polyfills" in \`tasks/checkout\`, extend your hold on it, then hand it back unfinished.`, task("tasks/checkout", "Audit polyfills")],
  ["task-block", "hive", ["board_task_create", "board_task_block", "board_task_unblock"], () => `Add a board task "Ship annual toggle" in \`tasks/pricing\`, mark it blocked on legal review, then clear the block again: I have legal's sign-off, it came in just now.`],
  ["task-cancel-reopen", "hive", ["board_task_create", "board_task_cancel", "board_task_reopen"], () => `Create a board task "Remove legacy coupon code" in \`tasks/checkout\`, cancel it as no longer needed, then bring it back: we need it after all.`],
  // A new task takes its routing as it is made (`BoardTaskCreate`): sending one elsewhere is for a task that is there.
  ["task-assign", "hive", ["board_task_create", "board_task_assign"], () => `Create a board task "Translate pricing copy" in \`tasks/pricing\` that anyone may claim. Then change who it is for: route that same task to the workhorse role.`],
  ["task-plan", "hive", ["board_task_plan"], () => `Lay out a small plan of board tasks in \`tasks/pricing\` in one go: "Draft tiers" first, then "Review tiers" which depends on it, then "Publish page" which depends on the review.`],
]);
