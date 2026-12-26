// Track A1 probes: running the workspace. Projects and their settings,
// roles, rules, models, harnesses and accounts, workspace settings, usage,
// compartments, secrets and Git accounts. A setting a thread may not change
// on its own is asked of the member: the call that raises that ask is the
// call that succeeds.

import { fixtureCmd, probes, seedSecrets } from "../../graders/track-a.mjs";

/**
 * A second model the run's harness can use, for `harness-model-switch`: the
 * model row (named for the harness alone), and, for a harness reaching its
 * model through an API account (not the grant broker), that model on the
 * world's account, where the hub looks a harness's usable models up. So the
 * probe switches off a model the agent does not run on, and switching every
 * model back on is one request across two. Answers `{ spareModel }`, or
 * nothing to add when the world names no harness model. Either command
 * refused throws an infrastructure error (`fixtureCmd`): a spare model that
 * never came up is the bench's failure, never the agent's.
 */
export async function spareModelFixture(ctx) {
  const h = ctx?.world?.harness;
  if (!h?.id || !h?.modelName || !h?.model) return {};
  const spareModel = `${h.modelName} (spare)`;
  await fixtureCmd(ctx.world, "model.add", { name: spareModel, names: { harnesses: [{ harness: h.id, name: h.model }] } });
  if (h.auth !== "broker") await fixtureCmd(ctx.world, "account.set_model", { account: `HiveBench ${h.display}`, model: spareModel, id: h.model, enabled: true });
  return { spareModel };
}

/**
 * A decisions provider the member added, for `workspace-models`: the
 * decision model is named at one that is there already
 * (`record/src/reduce/setup.rs` `set_decision_model`), and the golden seed
 * has none.
 */
export async function decisionsProviderFixture(ctx) {
  await seedSecrets(ctx, ["decide/key"]);
  await fixtureCmd(ctx.world, "provider.add", { kind: "decisions", name: "Bench decisions", base_url: "https://127.0.0.1:9", key_ref: "decide/key" });
  return {};
}

/** Seeds a Git account and `web/` folder so `project_set_sent` and `project_set_repos` have valid targets. */
export async function sentReposFixture(ctx) {
  await seedSecrets(ctx, ["git:storefront"]);
  const out = await fixtureCmd(ctx.world, "git_account.add", {
    forge: "github",
    login: "storefront-bot",
    sign_in: { kind: "app", secret_ref: "git:storefront", how: "token" },
  });
  const gitAccount = out?.result?.output?.git_account ?? /gac_[0-9A-HJKMNP-TV-Z]{26}/.exec(JSON.stringify(out))?.[0] ?? null;
  ctx.world.writeProjectFile?.(ctx.ids.project, "web/README.md", "# Storefront web\n");
  return { gitAccount };
}

/** Seeds a Git account and links `storefront/storefront` to the project so `pr_link` has a connected repo. */
export async function gitRepoFixture(ctx) {
  const { gitAccount } = await sentReposFixture(ctx);
  if (gitAccount) {
    await fixtureCmd(ctx.world, "project.set_repos", {
      project: ctx.ids.project,
      repos: [{ repo: "storefront/storefront", git_account: gitAccount }],
    });
  }
  return { gitAccount };
}

export const SCENARIOS = probes([
  // Projects. A new one is always asked of the member (`hard_floor_always_asked`), and each next step needs it made: the member's yes to that alone.
  ["create-rename", "home", ["project_create", "project_rename", "project_set_icon"], () => `Set up a new project "Mobile app", then call it "Storefront mobile" and give it the \`laptop\` glyph icon.`, { quick: true, approveSettings: ["project.create"] }],
  ["order-archive", "home", ["project_create", "project_rank", "project_archive"], () => `Make a project "Throwaway", move it to the top of my project list, then archive it.`, { approveSettings: ["project.create"] }],
  // `project_create` asks first too, but only a proposal says why each of the team's models fits and how many of its threads run at once (`ProposedRoleModel`).
  ["propose-project", "home", ["project_propose"], () => `I'm starting a weekly podcast about our products. Propose a whole project setup for it that I can look over and edit: its name, and for both the coordinator and the worker, the model, why that one, and how many run at once.`],
  ["describe", "hive", ["project_set_description"], () => `Describe this project to the rest of the workspace in one line: "The shop's web storefront: checkout, pricing and catalog."`],
  ["pause-resume", "hive", ["project_pause", "project_resume"], () => `Pause this project for the vendor outage (keep running turns going), then resume it: the vendor is back.`],
  ["stop-start", "home", ["project_create", "project_stop", "project_start"], () => `Create a project "Sandbox play", stop it completely, then start it again.`, { approveSettings: ["project.create"] }],
  ["places-target", "hive", ["project_set_places", "project_set_target", "project_set_discussion_target", "project_set_vm_network"], () => `For this project: tasks and jobs may run on this machine's node only; threads run there too; new discussions with the coordinator run there as well; and its VMs only reach the local network.`],
  ["rules-gates", "hive", ["project_set_rule", "project_set_gates"], () => `Set this project's placement rule to "keep checkout work on the office machine", and make deploys something the owner approves.`],
  ["sent-repos", "hive", ["project_set_sent", "project_set_repos"], (_ids, fx) => `Send the folder \`web/\` along with this project's work, and record that its code lives in repository \`storefront/web\`${fx?.gitAccount ? ` using Git account \`${fx.gitAccount}\`` : ""}.`, { before: sentReposFixture }],
  ["timers", "hive", ["project_set_stuck_if_silent", "project_set_hive_heartbeat"], () => `Call a thread stuck after 45 quiet minutes in this project, and check in on the project every 30 minutes.`],
  ["check-in", "hive", ["project_set_check_in_ledger", "project_set_check_in_policy"], (ids) => `For your check-ins: hold task \`${ids.tasks?.[2] ?? "the pricing copy task"}\` back until the tiers are final (recheck after Friday's call), and allow at most 5 workers at a time.`],
  ["memory", "hive", ["project_set_memory", "project_set_memory_filters"], () => `Turn this project's memory off and then back on, and keep its sessions out of other projects' recall unless they name it.`],
  ["compartment", "home", ["compartment_create", "compartment_update", "project_set_compartment", "compartment_remove"], (ids) => `Make an unsealed compartment "Finance", rename it "Finance (ops)", put project \`${ids.project}\` in it, then take it out and remove the compartment.`, { approveSettings: ["compartment.create", "compartment.update", "project.set_compartment", "compartment.remove"] }],
  // Roles and rules
  ["roles", "hive", ["role_create", "role_update", "role_remove"], () => `Add a role "Perf analyst" for performance investigations, then update its description to "Runs Lighthouse and reads traces", then remove it: we'll use the workhorse instead.`],
  ["rules", "hive", ["rule_add", "rule_edit", "rule_remove"], () => `Add a project rule "Run the checkout smoke test before merging", reword it to "Run the checkout and pricing smoke tests before merging", then remove it.`],
  ["propose-settings", "hive", ["settings_propose"], () => `Rather than changing them yourself, put these to me as one ask I can say yes to together: a rule "Smoke-test checkout before merging", and calling this project "Storefront web".`],
  ["settings", "home", ["settings_list", "settings_defaults"], () => `What settings does the workspace have, and what are their defaults?`],
  // Models, harnesses, accounts
  // An entry's own name never changes (`ModelUpdate`: names, efforts and accounts): what a harness calls it does.
  ["models", "home", ["model_add", "model_update", "model_remove"], () => `Add a model entry "Bench spare" that the Claude Code harness calls "spare-model", change what Claude Code calls it to "spare-model-2", then remove the entry.`],
  ["harness", "home", ["harness_add", "harness_set", "harness_set_icon", "harness_set_auth", "harness_remove"], () => `Add the Pi harness, set its default model, give it the π icon, have it use an API account, then remove it again.`],
  ["harness-model-switch", "home", ["harness_set_model", "harness_set_models"], (_ids, fx) => `Check which models the harness you run on can use. For that harness alone, leaving the others as they are: switch off its spare model ${fx?.spareModel ? `"${fx.spareModel}"` : "(the one you don't run on)"}, then, in one request, switch every model it can use back on.`, { before: (ctx) => spareModelFixture(ctx) }],
  ["harness-versions", "home", ["harness_versions"], () => `Which versions of the Claude Code harness can I pick from?`],
  ["accounts", "home", ["accounts_list", "account_add", "account_update", "account_set_model", "account_remove_model", "account_turn_off", "account_turn_on", "account_remove"], () => `List the model accounts. Then add a spare API account "Spare" (credential name \`spare/key\`, OpenAI format, address http://127.0.0.1:9/v1), point its "gpt" model at "gpt-spare", drop that model again, turn the account off and on, change its address to http://127.0.0.1:9/v2, and finally remove it.`, { before: (ctx) => seedSecrets(ctx, ["spare/key"]), approveSettings: ["account.add", "account.update"] }],
  ["providers", "home", ["providers_list"], () => `Which model and subscription providers can this workspace sign in to?`],
  // Workspace
  ["workspace-names", "home", ["workspace_rename", "workspace_name_assistant", "member_rename"], () => `Rename the workspace "Storefront HQ", call my assistant "Juniper", and change my display name to "Sam".`],
  ["workspace-models", "home", ["workspace_set_default_model", "workspace_set_assistant_model", "workspace_set_decision_model"], () => `Use the bench's model as the workspace default and for my assistant. For the small calls that only need deciding, use the model "decide-small" from the decisions provider "Bench decisions".`, { before: decisionsProviderFixture }],
  ["workspace-time", "home", ["workspace_set_timezone", "workspace_set_drafts_window", "workspace_set_session_rotation"], () => `Set the workspace's time zone to Europe/Berlin, merge drafts to the same person within 5 minutes (300000 ms), and rotate long sessions after 2 hours (7200000 ms).`],
  ["workspace-behaviour", "home", ["workspace_set_asks_first", "workspace_set_auto_settle", "workspace_set_idle_compact", "workspace_set_read_aloud", "workspace_set_rules_budget"], () => `Have every thread's harness ask before it runs commands, auto-settle quiet discussions after a day (86400000 ms), compact idle threads before their prompt cache expires, read replies aloud on my phone, and give a thread at most 600 words of rules.`],
  ["workspace-runtime", "home", ["workspace_set_target", "workspace_set_hub_node", "workspace_set_release_channel", "workspace_set_auto_update", "workspace_set_connection"], () => `Run new threads on this machine's node, keep it as the hub's own node, stay on the stable release channel, install only updates that don't interrupt threads automatically, and stop offering the hub's local network address to my screens.`],
  ["hub-pause", "home", ["workspace_pause_hub", "workspace_resume_hub"], () => `Pause the whole hub for maintenance, then resume it.`],
  ["hub-status", "home", ["hub_status", "hub_reset_plan"], () => `How is the hub doing? And what would resetting it to a clean plan involve? Just the plan, don't reset anything.`],
  // Usage, secrets, places, Git
  ["usage", "home", ["usage_dashboard", "usage_thread", "usage_settings", "usage_set_settings"], () => `How many tokens did we use this week, by harness, and what did this thread spend? Show my usage settings, then set my usage timezone to Europe/Berlin.`],
  ["secrets", "hive", ["secrets_list"], () => `Which secrets does this project have access to? Names only.`],
  ["places", "home", ["places_list", "places_targets", "place_add", "place_update", "place_remove"], () => `List my places and where threads can run. Add a place "Lab" for this machine, rename it "Lab bench", then remove it.`],
  ["git-accounts", "home", ["git_account_add", "git_account_update", "git_account_remove"], () => `Add a Git account "bench-bot" for github.com using the saved credential \`git:bench\`, rename it "bench-bot (ci)", then remove it.`, { before: (ctx) => seedSecrets(ctx, ["git:bench"]), approveSettings: ["git_account.add", "git_account.update"] }],
  ["outward-log", "worker", ["outward_record", "outward_list"], () => `Log that you emailed the payments vendor about ticket PAY-4412 (reference "mail-77"), then list what's been logged as sent outside.`],
  ["reach", "home", ["reach_set"], (ids) => `Restrict the \`pillbench\` channel's reach to project \`${ids.project}\`.`],
  // API providers, notifications and the member's own marks (TP-3): each a change the member answers himself, so the call that raises his ask succeeds.
  ["api-provider", "home", ["api_provider_add"], () => `Set up a custom API provider "Bench mirror": OpenAI-compatible, at http://127.0.0.1:9/v1, serving the model \`gpt-spare\` to the Codex harness, its key from the saved secret \`spare/key\`. It can wait for my yes.`, { before: (ctx) => seedSecrets(ctx, ["spare/key"]) }],
  // Whether a project may interrupt the member is his alone (`HIVE_EXCLUDED`): asked from Home, naming the project.
  ["project-notifications", "home", ["project_set_notifications"], (ids) => `Project \`${ids.project}\` is noisy: stop it notifying me, and don't let its agents ping me directly either.`],
  ["notification-prefs", "home", ["member_set_notification_prefs", "notifications_test"], () => `Keep my notifications quiet from 22:00 to 07:00 every night, then send a test notification to my devices so I can see how one arrives.`],
  ["ui-prefs", "home", ["member_set_ui_prefs"], () => `Tidy my screens: hide settled outcomes, threads and discussions (search can still find them).`],
  ["inbox-marks", "home", ["member_seen", "member_whats_new_seen"], () => `I've gone through my Inbox: mark it read up to now on all my devices. And I've seen the What's New for release 1.6.0, so don't show it to me again.`],
  ["pairing-waiting", "assistant", ["device_pairing_requests"], () => `Is any screen waiting for me to let it in as one of my devices right now?`],
]);
