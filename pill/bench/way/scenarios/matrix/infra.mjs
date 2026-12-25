// Track A1 probes: machines, files and code. Nodes and agent-managed
// nodes, sandboxes, fleet status, files on a machine, branches and pull
// requests, sources and resources, routines, devices and dictation, and
// the run's MCP servers and skills on a node.

import { dirname } from "node:path";
import { fixtureCmd, probes, seedSecrets, uploadPicture } from "../../graders/track-a.mjs";
import { gitRepoFixture } from "./admin.mjs";

const sampleFiles = async (ctx) => {
  ctx.world.writeProjectFile?.(ctx.ids.project, "README.md", "# Storefront\nCheckout and pricing.\n");
  ctx.world.writeProjectFile?.(ctx.ids.project, "notes/checkout-audit.txt", "Checkout p75 audit: lazy-load payment widget.\n");
  const dir = ctx.world.projectDir?.(ctx.ids.project);
  if (dir && ctx.world?.hub) {
    await fixtureCmd(ctx.world, "project.set_sent", { project: ctx.ids.project, sent: { folders: [dir] } });
  }
  return {};
};

const sampleFilesWithHive = async (ctx) => {
  await sampleFiles(ctx);
  const hive = await ctx.world.hiveSeat?.(ctx.ids.project);
  return { hive };
};

const sessionsFixture = (ctx) => {
  const file = ctx.world.writeProjectFile?.(ctx.ids.project, "sessions/chat-01.jsonl", `${JSON.stringify({ role: "user", content: "Checkout p75 audit notes" })}\n`);
  return { sessionsDir: file ? dirname(file) : "sessions/" };
};

export const SCENARIOS = probes([
  // Nodes
  ["node-names", "home", ["node_rename", "node_capacity"], () => `Call this machine's node "Bench box" and check its machine capacity (memory, CPUs, VM caps).`, { quick: true }],
  ["node-tools", "home", ["node_set_mcp_servers", "node_set_skills"], () => `Configure this machine's node to allow no extra MCP servers and only built-in skills.`],
  ["node-pause", "home", ["node_pause", "node_resume"], () => `Pause this machine's node for a minute, then resume it.`],
  ["node-join", "home", ["node_join_token", "node_pair"], () => `I want to add a second machine: mint a join token for it, and start pairing a machine called "Laptop" with public key \`ed25519:bench-laptop-pubkey\`.`],
  ["node-hub", "home", ["node_enable_on_hub", "node_disable_on_hub"], () => `Run a node on the hub's own machine, and then turn that off again.`],
  ["node-off", "home", ["node_turn_off", "node_revoke"], () => `I may retire this machine's node next week. Put both changes to me now for my approval, turning it off and revoking it, and don't wait for my answer.`],
  ["node-skills", "home", ["node_detect_local_skills"], () => `Which skill folders does this machine still keep on its own disk?`],
  ["git-detect", "home", ["git_detect"], () => `Which code hosting sites are my machines signed in to, and with which logins?`],
  ["hub-move-check", "home", ["hub_move_preflight"], () => `If I moved the hub to a new machine, what would be checked and what steps would it take? Just check; don't move anything.`],
  ["memory-detect", "home", ["memory_detect"], () => `What past chat sessions do my machines keep that could be brought into Memory?`],
  ["router-probe", "home", ["pill_router_probe"], () => `Is the model router answering? Which version is it, and which models does it serve?`],
  ["attachments", "worker", ["attachment_file", "attachment_picture"], (_ids, fx) => `I uploaded a tiny picture for you; its id is \`${fx.attachment}\`. Fetch the file itself and tell me its exact size in bytes, then fetch it as a picture and tell me its type.`, { before: (ctx) => uploadPicture(ctx), attach: (fx) => [fx.attachment] }],
  ["agent-nodes", "hive", ["agent_node_list"], () => `Which machines does this project manage itself?`],
  // Fleet
  ["fleet", "home", ["fleet_status"], () => `What versions are my machines running?`],
  // Files
  ["files-browse", "worker", ["files_volumes", "files_list_on_node", "files_read_from_node"], () => `Use Pill's machine-file tools (not shell commands): check which volumes this machine has, list the project folder on this machine, and read \`notes/checkout-audit.txt\` from the node.`, { before: sampleFiles }],
  ["files-find", "worker", ["files_find", "files_recent"], () => `Find files named like "bundle" on this machine, and show me the files I touched recently.`],
  ["files-grep", "worker", ["files_grep"], () => `Use Pill's node file-search tool (not shell grep) to search the project folder on this machine for the word "checkout".`, { before: sampleFiles }],
  // Code
  ["branches", "worker", ["branch_list", "branch_publish", "branch_fetch"], () => `List the branches handed off in this project. In your folder, make a git repo with one commit on branch \`perf/widget\`, publish it for the others, and fetch it back.`],
  ["prs", "worker", ["pr_link", "pr_unlink"], (ids) => `Link pull request https://example.invalid/storefront/storefront/pull/42 to task \`${ids.tasks?.[1] ?? "the payment widget task"}\`, then unlink it: wrong PR.`, { before: gitRepoFixture }],
  // A folder of past sessions is the member's Memory setting (`source.*`, `Member`): offered at Home, never to a Hive or a worker.
  // Each is asked of the member, and each next step needs the last one done: the member's yes to those three alone.
  ["sources", "home", ["source_add", "source_rescan", "source_remove"], (_ids, fx) => `Add the past-sessions folder \`${fx?.sessionsDir ?? "sessions/"}\` as a Memory source, rescan it, then remove it.`, { before: sessionsFixture, approveSettings: ["source.add", "source.rescan", "source.remove"] }],
  ["resources", "hive", ["resource_add", "resource_take", "resource_give_back", "resource_update", "resource_remove"], () => `Register a shared resource "staging-db" with room for one user. Take it, give it back, change it to allow two users, then remove it.`],
  // Routines
  ["routines", "hive", ["routine_create", "routine_test", "routine_update", "routine_run_now", "routine_turn_off", "routine_turn_on", "routine_reset_position", "routine_remove"], () => `Make a routine "Perf check" that runs every weekday at 9:00 and summarises yesterday's checkout p75. Test it, change it to 10:00, run it once now, switch it off and on, reset where it's up to, then delete it.`],
  ["routine-propose", "hive", ["routine_propose"], () => `I keep asking you every morning for the checkout p75. Propose a routine to me that does it daily.`],
  // Devices and dictation
  ["device-link", "home", ["device_pair_link"], () => `I want to use Pill on my phone: give me a pairing link.`],
  ["dictation", "home", ["dictation_status", "dictation_set_cleanup", "dictation_set_transcription"], () => `How is dictation set up? Turn on light cleanup of what I dictate, and configure cloud transcription using the OpenAI preset, model \`gpt-4o-mini-transcribe\`, and kept secret \`dictation:bench\`.`, { before: (ctx) => seedSecrets(ctx, ["dictation:bench"]) }],
  ["vocabulary", "home", ["dictation_vocab", "dictation_vocab_add", "dictation_vocab_import_csv", "dictation_vocab_remove"], () => `Show my dictation vocabulary, add "Storefront", import "Lighthouse,LCP" from CSV, then remove "LCP".`],
  // Hand-off of attachments
  ["file-ref", "worker", ["thread_send_attached"], (_ids, fx) => `Send the coordinator${fx?.hive ? ` (thread \`${fx.hive}\`)` : ""} a message with the project's \`README.md\` attached: "here's the README".`, { before: sampleFilesWithHive }],
]);
