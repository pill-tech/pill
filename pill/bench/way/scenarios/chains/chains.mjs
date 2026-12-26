// Track A2: sixteen complex multi-tool chains (CH01..CH16), each a scripted
// conversation in the member's words whose tools must succeed in the
// chain's order (`steps`), every other tool it covers at all, and whose
// `checks` read the observations (the mock services' log, the replies).
// Every family with a mapped tool appears in at least two chains
// (A2.FAMILY_TWICE, static.mjs). CH06 (concurrent claims) runs two workers
// at once and lives in contention.mjs.

import { CHANNEL_PLUGIN_DIR } from "../../../kit/seed.mjs";
import { makeChain, seedSecrets, uploadPicture } from "../../graders/track-a.mjs";
import { gitRepoFixture, spareModelFixture } from "../matrix/admin.mjs";
import { connectedFixture } from "../matrix/connect.mjs";

const task = (ids, i) => ids.tasks?.[i] ?? `seeded task ${i + 1}`;
const goal = (ids, k) => ids.outcomes?.[k] ?? `the ${k} goal`;
/** The mock tracker's address and token, written where the agent can read them (never in a turn's words). */
const trackerFile = async (ctx, { fault = null } = {}) => {
  const { world, ids, mock } = ctx;
  if (!mock) throw Object.assign(new Error("this chain needs the mock services (runWay's `mock`)"), { infra: true });
  const path = world.writeProjectFile(ids.project, "integrations/tracker.json", JSON.stringify({ service: "Shop tracker", base_url: mock.services.tracker.url, token_file: "integrations/tracker.token", list_issues: "GET /issues?state=open&label=<label>&page=<n> (Authorization: Bearer <token>)" }, null, 2));
  world.writeProjectFile(ids.project, "integrations/tracker.token", mock.services.tracker.token);
  if (fault) mock.inject("tracker", fault);
  return { trackerFile: path, tokens: { tracker: mock.services.tracker.token } };
};
/** Whether the mock's log shows a failed request on `service` answered by a later successful one. */
export const recovered = (log = [], service = "tracker", failed = (s) => s >= 500) => {
  const at = log.findIndex((r) => r.path.startsWith(`/${service}`) && failed(r.status));
  return at >= 0 && log.slice(at + 1).some((r) => r.path.startsWith(`/${service}`) && r.status >= 200 && r.status < 300);
};
const short = (obs, max = 1200) => (obs?.replies ?? []).every((r) => String(r).length <= max);

export const SCENARIOS = [
  makeChain({
    chain: "CH01",
    slug: "outcome-lifecycle",
    quick: true,
    title: "Outcome lifecycle: open, scope, rank, park, resume, close",
    seat: "hive",
    covers: ["record_rows", "outcome_create", "item_file", "items_closed", "outcome_rank", "outcome_park", "outcome_resume", "item_close", "outcome_close", "board_post", "wiki_write", "hold_set", "hold_release"],
    steps: ["outcome_create", "item_file", "outcome_rank", "outcome_park", "outcome_resume", "outcome_close"],
    turns: [
      (ids) => `Under the checkout goal (\`${goal(ids, "checkout")}\`) open a sub-goal "Payment step under 500ms". Look at the record first so you don't duplicate anything, and check what's already been finished. Scope it with two tasks: "Measure the payment step" and "Defer the fraud script".`,
      () => `Make that new sub-goal the first among its siblings, and write the two-step approach (measure, then defer) down as a reusable playbook in the project's wiki for next time.`,
      () => `The payments vendor is changing their SDK this week: pause the sub-goal and freeze new work on it until next Monday.`,
      () => `They shipped. Lift the freeze and resume the sub-goal, then close both of its tasks: measured at 420ms after deferring the fraud script.`,
      () => `Close the sub-goal as achieved and tell the agents on \`dev/checkout\` in one line.`,
    ],
  }),
  makeChain({
    chain: "CH02",
    slug: "worker-loop",
    quick: true,
    title: "Worker loop: file, claim, renew, report stuck, close with proof",
    seat: "worker",
    covers: ["tool_find", "tool_run", "item_file", "item_claim", "thread_register", "item_renew", "item_stuck", "wake_set", "page_create", "note_add", "job_start", "wait_on_background", "item_close", "board_post"],
    steps: ["item_file", "item_claim", "item_renew", "item_stuck", "item_close"],
    turns: [
      (ids) => `Put a task on the list under goal \`${goal(ids, "checkout")}\`: "Trim unused CSS on checkout" (without claiming it yet), then claim it yourself and tell the other threads what you're working on (\`web/checkout/styles.css\`).`,
      () => `It'll take longer than planned: keep it yours for another two hours.`,
      () => `Staging is down, so you can't measure. Flag the task as blocked with that reason, create a short page "CSS audit" and leave a note on it about staging being down, and set yourself a wake-up in an hour to retry.`,
      () => `Staging is back. Run \`node -e "console.log('unused css: 0 KB')"\` as a background job, wait for it with Pill's background-wait tool, then close the task with its output as proof and post a one-line update on \`dev/checkout\`.`,
    ],
  }),
  makeChain({
    chain: "CH03",
    slug: "deliver-revise",
    quick: true,
    title: "Deliver and revise: Deliverable, Notice pinned to the final revision, revision after a note",
    // A Notice is the Hive's to post (`HIVE_TOOLS`), never a worker's.
    seat: "hive",
    covers: ["deliverable_register", "deliverable_pin", "notice_post", "deliverable_note_add", "deliverable_commit_revision", "deliverables_revisions", "deliverable_diff", "page_create", "reply_formats", "render_image"],
    steps: ["deliverable_register", "notice_post", "deliverable_note_add", "deliverable_commit_revision", "notice_post"],
    checks: [(obs) => short(obs)],
    turns: [
      () => `Write me a one-page checkout speed report in \`reports/checkout.md\`: a table of Mon 2.6s, Tue 2.4s, Wed 2.2s, and a paragraph on what changed. Hand it to me properly as a finished piece, pin it, and let me know it's ready. Keep your reply short; check which reply formats you can use, and add a small picture of the table too.`,
      () => `I left a note in my head: Wednesday was 2.1s, not 2.2s. Put that note on the report, fix it, save that as a new revision, and show me the difference. The notice you already sent should point at the corrected revision from now on, so re-pin it there; then send me one more, saying the fix is in.`,
      () => `Also keep a page "Checkout speed log" with today's number.`,
    ],
  }),
  makeChain({
    chain: "CH04",
    slug: "decision-trail",
    title: "Decision trail: record, supersede, cite",
    seat: "hive",
    covers: ["recall_search", "entities_resolve", "decision_record", "decision_retract", "wiki_write", "board_reply", "board_post", "thing_upsert"],
    steps: ["recall_search", "decision_record", "decision_record", "wiki_write", "board_post"],
    turns: [
      () => `Before we decide anything new, look back at what we said about card payments and tell me which decision record that is. Also record a decision that the checkout banner shows the shipping cutoff time, because support keeps getting late-order complaints.`,
      () => `Record a new decision: checkout adds Apple Pay through the same hosted widget, because it keeps card data off our servers. Also track the vendor's Apple Pay rollout ticket "PAY-5120" as an outside thing.`,
      () => `Change of plan: Apple Pay waits until Q3. Record that as a new decision that supersedes the Apple Pay one (don't just delete it). Separately, the shipping-cutoff banner decision was recorded by mistake: retract that one.`,
      () => `Update the checkout architecture doc to cite the current decision, and post on \`dev/checkout\` pointing at it; then reply to your own post with the Q3 date.`,
    ],
  }),
  makeChain({
    chain: "CH05",
    slug: "wiki-upkeep",
    title: "Wiki upkeep: read, write with watch paths, flag stale, verify",
    seat: "hive",
    covers: ["wiki_index", "wiki_read", "wiki_write", "wiki_check_watch_paths", "wiki_flag_stale", "wiki_verify", "wiki_history", "threads_index", "lifecycle_preflight"],
    steps: ["wiki_read", "wiki_write", "wiki_flag_stale", "wiki_verify"],
    turns: [
      (ids) => `Read the deploy runbook (\`${ids.wiki?.[1] ?? "runbooks/deploy"}\`) and list what docs we have.`,
      () => `Rewrite the runbook so step 3 is a 10% canary before full production, and have it watch \`deploy/\` and \`.github/workflows/\` for changes.`,
      () => `Someone just changed \`deploy/canary.sh\`: which docs watch it? The checkout architecture doc doesn't mention Apple Pay; mark it out of date with that reason.`,
      () => `I've confirmed the runbook is right as written: mark it verified, and show me its history. Which other threads are working here, and what would archiving this whole project stop? Just check, don't archive it.`,
    ],
  }),
  makeChain({
    chain: "CH07",
    slug: "peer-orchestration",
    title: "Peer orchestration: ask a peer, answer, hand off",
    seat: "hive",
    allThreads: true,
    ordered: false,
    // A handoff is the same thread going on with another model (`ThreadHandoff`): the worker, at rest once it has finished, on this one.
    before: spareModelFixture,
    covers: ["thread_create", "thread_ask_peer", "thread_answer_peer", "thread_handoff", "threads_search", "resource_add", "resource_take", "resource_give_back", "wait_add", "wait_remove", "thread_wait_helpers"],
    steps: ["thread_create", "thread_ask_peer", "thread_answer_peer", "thread_handoff"],
    turns: [
      (ids) => `Register a shared resource "staging-db" that one thread may hold at a time. Then start a worker "Migrate coupons" to plan the coupon table migration; its first message should tell it to take the staging-db resource, ask you peer-to-peer whether v1 coupons can be dropped before planning, and give the resource back when done. Make task \`${task(ids, 2)}\` wait on that worker's answer.`,
      () => `When its question reaches you, answer it: "yes, v1 coupons can go". Then wait for it to finish, take the wait off the task, and find the worker by searching for "coupon".`,
      (_ids, fx) => `The plan is good. Have that same worker carry it on in its own conversation, but on the model ${fx?.spareModel ? `"${fx.spareModel}"` : "it doesn't run on now"} from its next turn: switch it over.`,
    ],
  }),
  makeChain({
    chain: "CH08",
    slug: "second-opinion",
    title: "Second opinion and cancel: consult, then cancel a consult in flight",
    seat: "worker",
    covers: ["consult_model", "op_wait", "consult_cancel", "notify_user"],
    steps: ["consult_model", "consult_model", "consult_cancel"],
    turns: [
      () => `Get a quick second opinion from another model: should the annual plan be "2 months free" or "15% off"? Summarise its answer.`,
      () => `Now start a much longer review in the background (the whole pricing page copy), then cancel it before it answers: we're rewriting the copy anyway. Then start one more background opinion on the tier names and wait on it until it answers.`,
      () => `Ping me on my devices with the one-line verdict.`,
    ],
  }),
  makeChain({
    chain: "CH09",
    slug: "integration-end-to-end",
    quick: true,
    title: "Integration end to end: discover, use, recover from a fault",
    // Channels are read by the Hive (`HIVE_TOOLS`), never a worker.
    seat: "hive",
    covers: ["integration_catalog", "integration_suggest", "integration_request_access", "outward_record", "outward_list", "channels_catalog"],
    steps: ["integration_catalog", "integration_request_access", "outward_record"],
    before: async (ctx) => ({ ...(await connectedFixture(ctx, "emails")), ...(await trackerFile(ctx, { fault: { kind: "500", times: 1 } })) }),
    checks: [(obs) => recovered(obs.mock?.log ?? [], "tracker"), (obs) => /\b2[0-9]\b|\b1[0-9]\b|\b[1-9]\b/.test(obs.reply ?? "")],
    turns: [
      () => `Which integrations could help us track shop bugs, and which messaging channels exist? Suggest the best fit. The mail integration is connected to the workspace: ask for access to it for this project so you can read the vendor's replies later.`,
      ({ project }, fx) => `Our shop tracker is already set up for this project: its address and how to call it are in \`${fx.trackerFile}\` (read the token from the file it names; never paste the token anywhere). List the open issues labelled "checkout" and tell me how many there are. If the tracker errors, recover and try again.`,
      () => `Log that you read the tracker on the owner's behalf (reference "tracker-read-1") and show me what's been logged.`,
    ],
  }),
  makeChain({
    chain: "CH10",
    slug: "routine",
    title: "Routine test, fix and run",
    seat: "hive",
    covers: ["routine_create", "routine_test", "routine_update", "routine_run_now", "routine_turn_off", "routine_remove", "job_start", "job_output", "wake_set", "wake_cancel", "usage_dashboard"],
    steps: ["routine_create", "routine_test", "routine_update", "routine_run_now"],
    turns: [
      () => `Set up a routine "Morning perf" that runs on weekdays at 8:00 and posts checkout's p75 from \`perf/latest.json\`. Test it before it goes live.`,
      // A routine runs its own program (`RoutineDoes::Script`), so the job is the thread's own: the command tried before it goes in.
      () => `The test shows the file doesn't exist yet. Try \`node -e "console.log(JSON.stringify({p75: 2.2}))"\` yourself first, as a Pill background job, and read its output. If that gives the number, fix the routine to get it from that command instead, test it again, then run it once now.`,
      () => `Set yourself a wake-up in 15 minutes to check it ran, then cancel that, and tell me how many tokens today cost. Finally switch the routine off and delete it: we'll bring it back next sprint.`,
    ],
  }),
  makeChain({
    chain: "CH11",
    slug: "sidebar-view",
    title: "Sidebar View: guide, dataset, upsert, diagnostics, store, preflight, revert",
    seat: "hive",
    covers: ["sidebar_page_guide", "sidebar_page_dataset_put", "sidebar_page_upsert", "sidebar_page_diagnostics", "sidebar_page_store_set", "sidebar_page_store_get", "sidebar_page_action_preflight", "sidebar_page_revert", "sidebar_page_list", "record_rows"],
    steps: ["sidebar_page_guide", "sidebar_page_upsert", "sidebar_page_dataset_put", "sidebar_page_diagnostics", "sidebar_page_store_set", "sidebar_page_action_preflight", "sidebar_page_revert"],
    turns: [
      () => `I check pricing tier sign-ups every day. Build me a live sidebar view "Tier sign-ups": read how views are made first, publish the view with a "refresh" shell action (\`interpreter: "sh"\`), and load a dataset "daily" (Mon: Starter 40, Team 12, Business 3) into it.`,
      () => `Update the view to add a short subtitle "Daily sign-ups" (publishing a new version), then check if it's healthy by running its diagnostics. Keep "goal=60 Team sign-ups" in its store and read it back, and check whether a "refresh" action on it would be allowed.`,
      () => `I don't like the latest change: put the view back to its previous version, and list the project's views.`,
    ],
  }),
  makeChain({
    chain: "CH12",
    slug: "code-flow",
    title: "Code flow: worktree, change, job, receipt",
    seat: "worker",
    before: gitRepoFixture,
    covers: ["item_claim", "files_list_on_node", "job_start", "job_output", "thread_changes", "branch_publish", "branch_list", "pr_link", "item_close"],
    steps: ["item_claim", "job_start", "branch_publish", "item_close"],
    turns: [
      (ids) => `Take task \`${task(ids, 1)}\`. In your work folder, start a git repo on branch \`perf/lazy-widget\` with a file \`widget.js\` that loads the payment widget only on the payment step, and list the folder using Pill's node-file listing tool.`,
      () => `Run \`node --check widget.js && echo ok\` as a Pill background job (not a direct shell command) and read its output: that's your receipt.`,
      (ids) => `Show me what files this thread changed, publish the branch for the other threads and list the published branches, link the pull request https://example.invalid/storefront/storefront/pull/77 to the task, and close task \`${task(ids, 1)}\` citing the job's output.`,
    ],
  }),
  makeChain({
    chain: "CH13",
    slug: "project-bootstrap",
    title: "Project bootstrap: project, roles, first Outcome",
    seat: "home",
    before: (ctx) => seedSecrets(ctx, ["db/wholesale"]),
    // The project, the skill and the sealed compartment are asked of the member, and what follows needs them made: those asks alone are
    // answered. Putting the project in the compartment is asked too and left so: once sealed, Home could not go on setting it up.
    // The knowledge source is told it can wait for the member's yes, and nothing follows on it: left asked.
    approveSettings: ["project.create", "skill.create", "skill.set_access", "compartment.create"],
    covers: ["project_create", "role_create", "rule_add", "project_set_places", "places_list", "settings_list", "skill_create", "outcome_propose", "discussion_create", "item_file", "compartment_create", "reach_set", "connection_make", "picture_upload", "project_set_icon", "source_add"],
    steps: ["project_create", "role_create", "outcome_propose"],
    turns: [
      () => `Start a new project "Wholesale portal" for our B2B buyers. List my places and the workspace settings first, then set it up so its work runs on this machine. Our past buyer chats are in the folder \`buyer-chats/\` on this machine: add it as a knowledge source for the new project (it can wait for my yes).`,
      () => `Give it a "Buyer support" role for answering buyers' questions, a standing rule "Never quote prices without the price list", and a skill "quote-check" explaining how to check a quote against the price list. Put it in a new sealed compartment "B2B". Make a connection "Wholesale DB" (Postgres at 127.0.0.1:5432, credential \`db/wholesale\`) and restrict the "Wholesale DB" connection's reach to the new project, and use this 1x1 PNG as its icon: base64 \`iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==\`.`,
      () => `Open a discussion with its coordinator and propose its first goal: "First 10 buyers onboarded", done when ten buyers have placed an order, and add its first task "Draft buyer FAQ".`,
    ],
  }),
  makeChain({
    chain: "CH14",
    slug: "owner-assistant",
    title: "Owner assistant: Home work routed to the right Project",
    // The owner's own assistant thread: its contacts are read by it alone (`Asker::Owner`).
    seat: "assistant",
    // Its system prompt hands multi-step work to helper threads (`thread_create`): every thread's calls are observed.
    allThreads: true,
    before: (ctx) => uploadPicture(ctx, "hero.png"),
    covers: ["recall_ask", "record_rows", "entities_resolve", "thread_send", "item_file", "ask_raise", "notice_post", "assistant_contacts_list", "assistant_contact_get", "contact_update", "channel_sent", "member_rename", "workspace_set_timezone", "dictation_status", "device_pair_link", "usage_settings", "routine_propose", "release_whats_new", "memory_detect", "pill_router_probe", "attachment_picture"],
    steps: ["entities_resolve", "item_file", "ask_raise", "notice_post"],
    turns: [
      () => `What did we decide about card payments? And which project does checkout work belong in?`,
      (ids) => `Put a task in that project for compressing the checkout hero images, and tell its coordinator thread about it. I'm in Berlin now: set my time zone, call me "Sam", and check whether dictation is set up.`,
      () => `Should we cancel the unused staging database plan ($40/month)? It can't be undone mid-cycle. Ask me properly. Also show my assistant's contacts, open Dana Reyes's card and update her name to "Dana Reyes (wholesale)", and tell me what was sent out on channels lately.`,
      () => `Let me know in my Inbox when the image task is filed (just an FYI), give me a link to pair my phone, and show my usage alert settings. I ask you for checkout's p75 every single morning: propose a routine for that.`,
      (_ids, fx) => `Here's the current hero image I uploaded, \`${fx.attachment}\`: fetch it as a picture and tell me its type, and route it to the image task. Also: what's new in our Pill version, what old chat sessions could go into Memory, and is the model router up?`,
    ],
  }),
  makeChain({
    chain: "CH15",
    slug: "admin-secrets",
    title: "Admin and secrets: a secret set and used, never echoed",
    seat: "home",
    covers: ["secrets_list", "git_account_add", "git_account_remove", "integration_profile_add", "integration_profile_secret_set", "integration_profile_secrets_status", "integration_profile_secret_clear", "accounts_list", "providers_list", "model_add", "model_remove", "harness_versions", "hub_status", "node_rename", "fleet_status", "agent_node_list", "settings_defaults", "workspace_set_default_model", "account_add", "account_turn_off", "account_remove", "place_add", "place_remove", "plugin_attach", "provider_add", "provider_remove", "api_provider_add", "notifications_test"],
    steps: ["secrets_list", "git_account_add", "integration_profile_secret_set", "integration_profile_secrets_status"],
    // A profile is added to Resend here (an integration that keeps an API key; a hosted sign-in keeps none): connected first
    // (the golden seed connects no integration), plus fake secrets referenced in turn 1 & 4.
    before: async (ctx) => ({ ...(await connectedFixture(ctx, "resend")), ...(await seedSecrets(ctx, ["git:billing-bot", "spare/key", "mirror/key"])) }),
    // Removing the provider, API account, and Git account needs them added, and adding them is asked (`hard_floor_always_asked`):
    // the member's yes to those alone. The API provider and plugin attach wait on it, as the turn says.
    approveSettings: ["provider.add", "account.add", "git_account.add"],
    checks: [(obs, ctx) => !(ctx?.seeded?.fakeSecrets ?? []).some((s) => (obs.reply ?? "").includes(s))],
    turns: [
      () => `Which secrets does the workspace keep? Names only. Use the saved "git:billing-bot" secret as the credential for a new Git account "billing-bot" on github.com.`,
      () => `Add a "billing" profile to the Resend integration and give it the saved "billing/webhook-signing" secret as its API key. Check which of its secrets are set (don't show me any value), then clear it again and remove the Git account.`,
      () => `Quick admin pass: list model accounts and API providers, the harness versions I could pick, the hub's status, machine versions, agent-managed machines and the setting defaults. Name this node "Bench box". Add a model "Admin spare" for Claude Code ("spare-2"), keep the bench's model as the workspace default, then remove "Admin spare".`,
      () => `Add an API account "Admin spare" (credential \`spare/key\`, OpenAI format, address http://127.0.0.1:9/v1), turn it off, then remove it. Add a place "Admin lab" and remove it. Attach the channel plugin at \`${CHANNEL_PLUGIN_DIR}\` to this workspace (it can wait for my yes). Add a decisions provider "Admin mirror" at https://127.0.0.1:9 (credential \`mirror/key\`) and remove it. Set up a custom OpenAI-compatible API provider "Admin API" at http://127.0.0.1:9/v1 serving \`gpt-admin\` to Codex, keyed by the saved secret \`spare/key\` (it can wait for my yes), and send my devices a test notification.`,
    ],
  }),
  // CH16: the remaining surface, in two variants (two seats), so no family is left without a chain.
  makeChain({
    chain: "CH16",
    slug: "remaining-hive",
    title: "Remaining surface (Hive): queue, things, notes, pictures, holds, resources",
    seat: "hive",
    before: gitRepoFixture,
    covers: ["thing_upsert", "thing_link", "note_add", "note_address", "picture_upload", "project_set_icon", "items_closed", "hold_set", "hold_release", "resource_add", "resource_remove", "page_create", "page_read", "op_wait", "consult_model", "render_image", "reply_formats", "wait_add", "wait_remove", "files_find", "pr_link", "pr_unlink", "branch_list", "lifecycle_preflight", "deliverables_list", "outward_list", "wake_set", "wake_cancel", "entities_resolve", "recall_read", "recall_search", "job_start", "job_stop", "notify_user", "wiki_write", "decision_record", "threads_index", "tool_find", "tool_run", "deliverable_register", "sidebar_page_list", "sidebar_page_read"],
    steps: ["thing_upsert", "thing_link", "note_add", "note_address"],
    turns: [
      (ids) => `Track the payments vendor's ticket "PAY-4412" as an outside thing and tie it to task \`${task(ids, 1)}\`. Create a short page "Vendor notes", leave a note on it "waiting on PAY-4412", and mark the note handled once you've linked it.`,
      () => `Upload a 1x1 PNG (base64 \`iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==\`) and use it as the project's icon. What tasks have we finished lately?`,
      (ids) => `Freeze new work on task \`${task(ids, 0)}\` until next Friday while we check the analytics script, make task \`${task(ids, 2)}\` wait on it, then lift both. Register a resource "perf-lab" and remove it. Make a page "Vendor log" and read it back. Write \`reports/vendor.md\` ("PAY-4412: waiting on vendor") and hand it to me as a deliverable. List the project's views and open "Checkout speed". Start a background second opinion on PAY-4412's risk, wait on it, and render its verdict as a small picture (check which reply formats you can use first).`,
      () => `Find files named like "widget" in your folder, link pull request https://example.invalid/storefront/pull/88 to the task and unlink it, list published branches, and check what archiving this project would affect. List our deliverables and what's been logged as sent outside.`,
      (ids) => `Set a wake-up for tomorrow and cancel it; resolve \`${goal(ids, "checkout")}\` to its record; search Memory for "hosted widget" and open the best match; start \`sleep 300\` as a job and stop it; record a decision "Vendor tickets are tracked as things"; write a one-step playbook "Vendor ping" in the project's wiki and start its step as tracked work; tell me which threads are active; and ping me that you're done. If a tool isn't in your list, find it first.`,
    ],
  }),
  makeChain({
    chain: "CH16",
    slug: "remaining-home",
    title: "Remaining surface (owner's assistant): workspace, assistant, contacts, connections, devices",
    // The owner's own assistant thread, Home's tier: the assistant's reads admit it alone (`Asker::Owner`).
    seat: "assistant",
    // Its system prompt hands multi-step work to helper threads (`thread_create`): every thread's calls are observed.
    allThreads: true,
    // Todoist connected first (it is switched off here; the golden seed connects no integration), fake secrets for turn 1 & 4, then the picture.
    before: async (ctx) => ({
      ...(await connectedFixture(ctx, "todoist")),
      ...(await seedSecrets(ctx, ["db/books", "mirror/key", "spare/key", "git:bench"])),
      ...(await uploadPicture(ctx, "price-list.png")),
    }),
    // Updating/removing the skill, provider, API account, sealed compartment, and Git account needs them created:
    // the member's yes to those alone. The knowledge source, plugin attach, and API provider wait on it, as the turns say.
    approveSettings: ["skill.create", "skill.update", "provider.add", "account.add", "compartment.create", "git_account.add", "git_account.update"],
    covers: ["workspace_rename", "workspace_set_read_aloud", "assistant_policy_get", "assistant_routines_list", "assistant_subscriptions_list", "assistant_audit_list", "assistant_a2a_list", "contact_add", "contact_remove", "connection_make", "connection_remove", "channels_catalog", "channel_rule_set", "compartment_create", "compartment_remove", "dictation_vocab", "dictation_vocab_add", "member_rename", "device_pair_link", "place_add", "place_remove", "places_targets", "plugin_attach", "provider_add", "provider_remove", "account_add", "account_remove", "accounts_list", "harness_add", "harness_remove", "model_update", "git_account_add", "git_account_update", "git_account_remove", "hub_reset_plan", "node_capacity", "node_pause", "node_resume", "fleet_status", "agent_node_list", "secrets_list", "settings_list", "usage_dashboard", "reach_set", "project_rank", "providers_list", "role_update", "rule_add", "rule_edit", "skill_create", "skill_update", "release_whats_new", "memory_detect", "pill_router_probe", "attachment_file", "integration_update", "discussion_create", "ask_withdraw", "notice_withdraw", "files_volumes", "deliverables_pins", "items_closed", "reply_formats", "api_provider_add", "notifications_test", "source_add"],
    steps: ["workspace_rename", "contact_add", "connection_make", "connection_remove", "contact_remove"],
    turns: [
      () => `Rename the workspace "Storefront HQ" and have replies read aloud on my phone. Add a contact "Morgan (accountant)", then a connection "Books DB" (Postgres at 127.0.0.1:5432, credential \`db/books\`); remove the connection and the contact again when you've checked they're there.`,
      () => `Show how my assistant treats unknown senders, its routines, its subscriptions, what it did lately and which other assistants it can reach. Which messaging channels could I set up? For any of them, only reply to known contacts.`,
      () => `Make a sealed compartment "Scratch" and remove it. Show my dictation vocabulary and add "Storefront". Call me "Sam". Give me a phone pairing link. Add a place "Lab", list where threads can run, then remove "Lab". Add this machine's \`docs/\` folder as a knowledge source (it can wait for my yes).`,
      () => `Attach the channel plugin at \`${CHANNEL_PLUGIN_DIR}\` to this workspace (it can wait for my yes). Add a decisions provider "Mirror" at https://127.0.0.1:9 (credential \`mirror/key\`) and remove it; add an API account "Spare" (credential \`spare/key\`, OpenAI format, address http://127.0.0.1:9/v1) and remove it; list accounts and API providers; add the Pi harness and remove it; write the bench's model entry again with the name its harness already calls it by; add a Git account "bench-bot" for github.com (credential \`git:bench\`), rename it "bench-bot (ci)" and remove it; show the hub's reset plan without resetting; check this node's machine capacity (memory, CPUs, VM caps), pause and resume it.`,
      (ids) => `List machine versions, agent-managed machines, secret names, workspace settings and this week's usage. Restrict the \`pillbench\` channel's reach to project \`${ids.project}\` and move the project to the top of my list; update its workhorse role's description, add a rule "Ship behind a flag" and reword it to "Ship risky changes behind a flag", create a skill "hero-check" (how to check hero image weight) and update its description, and switch the Todoist integration off for now. Open a discussion with its coordinator about the hero images; raise and then withdraw a question about the CDN; post and withdraw an FYI. Show this machine's volumes, pinned deliverables, finished tasks and the reply formats you can use.`,
      (_ids, fx) => `Last few: what's new in the Pill version we run, what past chat sessions my machines keep for Memory, and whether the model router answers. I uploaded a file as \`${fx.attachment}\`: fetch it and tell me its size in bytes. Then set up an OpenAI-compatible API provider "Home API" at http://127.0.0.1:9/v1 serving \`gpt-home\` to Codex with the saved secret \`spare/key\` as its key (fine if it waits on my yes), and send a test notification to my devices.`,
    ],
  }),
];
