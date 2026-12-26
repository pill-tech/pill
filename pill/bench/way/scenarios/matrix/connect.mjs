// Track A1 probes: what the workspace connects to. Integrations, their
// profiles and access, connections, plugins, skills, channels and contacts,
// and the owner's assistant (contacts, lines, policy, routines,
// subscriptions, audit). What only the owner's own assistant may change
// (`owner_side`), and what is held to it (the assistant's reads admit only
// `Asker::Owner`; subscriptions go through `subscriber()`), runs in the
// `assistant` seat, the workspace's assistant thread itself. Setting changes a thread may not make alone raise
// the owner's ask, and that call is the one that succeeds; nothing here
// reaches the network. Running a connected integration's calls is not
// probed (no outside service is connected in a bench world): Track A2's
// CH09 and A3's F3/F4 use the local mock services instead.

import { cpSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { CHANNEL_PLUGIN_DIR } from "../../../kit/seed.mjs";
import { assistantSeat, fixtureCmd, probes, seedSecrets } from "../../graders/track-a.mjs";

/** Copies the bench channel plugin into a fresh folder with a distinct id so `plugin-attach` attaches a genuinely unattached plugin. */
function unattachedChannelPluginFixture(ctx) {
  const base = ctx?.world?.projectDir?.(ctx.ids.project);
  if (!base) return { pluginDir: CHANNEL_PLUGIN_DIR };
  const dir = join(base, "custom-channel-plugin");
  mkdirSync(dir, { recursive: true });
  cpSync(CHANNEL_PLUGIN_DIR, dir, { recursive: true });
  const manifestPath = join(dir, "pill-plugin.json");
  const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
  manifest.id = "dev.example.bench.channel.custom";
  manifest.name = "PillBench custom channel";
  writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`, "utf8");
  return { pluginDir: dir };
}

/** The In-app channel as the hub offers it (`hub/src/in_app.rs`: `NAME`, `IN_APP_PLUGIN_ID`). */
export const IN_APP = Object.freeze({ name: "In-app", plugin: "dev.pill.inapp" });

/**
 * The member's In-app channel, for the feed probe alone: the golden seed has
 * none, so `channel.in_app_feed` would read no channel at all. Added here, in
 * the probe's own world, never in the seed: the record makes it an assistant
 * line (`record/src/reduce/in_app.rs`, `added`), which every other assistant
 * probe would then list (the "first" line `assistant-lines` renames, the
 * owner's default line). The assistant seat comes first, so its thread runs on
 * the run's model as every assistant probe's does; then the channel, as the
 * member (one a member: added only when the world has none).
 */
export async function inAppChannelFixture(ctx) {
  const world = ctx?.world;
  if (!world) return {};
  await assistantSeat(world);
  const channels = (await world.getRows("channel").catch(() => null)) ?? [];
  if (!channels.some((c) => c?.plugin === IN_APP.plugin)) await fixtureCmd(world, "channel.add", { name: IN_APP.name, plugin: IN_APP.plugin });
  return {};
}

/** The integration the `access` probe settles a thread's request for, as its turn names it. */
export const ACCESS_INTEGRATION = "todoist";

/** Whether an access request is still open, for `integration` asked from `project`'s place (`IntegrationAccessRequestRow`). */
export const isOpenAccessRequest = (row, integration = ACCESS_INTEGRATION, project = null) =>
  String(row?.integration_id ?? "").toLowerCase() === integration && (row?.state ?? "open") === "open" && (project == null || row?.place?.project === project);

/**
 * `integration` connected as the member, once (`integration.connect`: a row,
 * no network; the record refuses a second connect): what a chain's
 * integration steps need where the golden seed connects none (it connects
 * nothing, so `A1.integration.profiles` can connect Resend itself). A
 * refusal, or rows that cannot be read, is the bench's failure (`infra`).
 */
export async function connectedFixture(ctx, integration = ACCESS_INTEGRATION) {
  const world = ctx?.world;
  if (!world) return {};
  let rows;
  try {
    rows = (await world.getRows("integration_connection")) ?? [];
  } catch (err) {
    throw Object.assign(new Error(`the ${integration} connection could not be read: ${String(err?.message ?? err).slice(0, 300)}`), { infra: true });
  }
  if (!rows.some((c) => String(c?.integration_id ?? "").toLowerCase() === integration)) await fixtureCmd(world, "integration.connect", { integration_id: integration });
  return {};
}

/**
 * A real pending access request for the `access` probe to settle
 * (`integration_resolve_access_request`), made as its `prepare`: before the
 * trial is metered, so the workhorse's turn is never the probe's cost nor
 * its trace. The golden seed has none, and connects no integration. A
 * thread asks for an integration only through its own tool
 * (`integration_request_access`); the record's
 * `hub.integration_request_access` is the hub's alone, never a member's or
 * a seat's command, and it keeps a request only for an integration that is
 * connected. So Todoist is connected first, as the member (a row, no
 * network: `integration.connect`; the probe's own access and description
 * changes need it too), then the project's workhorse asks for it in a
 * thread of its own, naming the tool and what to send, and the fixture
 * looks for the open request for up to `pollMs`.
 *
 * A world that could not do its part (the connect, the thread, the turn
 * sent, a turn that never began) is the bench's failure (`infra`). A
 * workhorse turn that ran and filed nothing (or ran out of time) is not: the fixture answers `{ access_request: null }` and
 * the probe is scored as it goes, so the run's composite stands. Answers
 * `{ access_request }`, the open request's id.
 */
export async function accessRequestFixture(ctx, { pollMs = 5_000, every = 500, sleep = (t) => new Promise((r) => setTimeout(r, t)) } = {}) {
  const world = ctx?.world;
  if (!world) return {};
  const project = ctx?.ids?.project;
  const infra = (message) => Object.assign(new Error(message), { infra: true });
  // Each step of the world's own setup: a failure is the bench's, never the probe's.
  const setup = async (what, fn) => {
    try {
      return await fn();
    } catch (err) {
      throw infra(`the access request fixture's ${what} failed: ${String(err?.message ?? err).slice(0, 300)}`);
    }
  };
  if (!project) throw infra("the golden seed has no project");
  const rows = (kind) => setup(`read of ${kind} rows`, async () => (await world.getRows(kind)) ?? []);
  const open = async () => (await rows("integration_access_request")).find((r) => isOpenAccessRequest(r, ACCESS_INTEGRATION, project)) ?? null;
  const already = await open();
  if (already) return { access_request: already.id };
  await setup("connect", () => connectedFixture(ctx, ACCESS_INTEGRATION));
  const thread = await setup("workhorse thread", () => world.createThread({ project, title: "WayBench access request", role: "workhorse" }));
  const after = await setup("turn", () =>
    world.sendTurn(thread, `Ask the owner for the Todoist integration with \`integration_request_access\`: integration \`${ACCESS_INTEGRATION}\`, reason "Track the shop's to-dos". Only ask for it: do nothing else.`),
  );
  // The turn's own end (or its time running out) is the model's: what it filed decides. A turn that never began is the world's.
  const ended = await world.waitTurn(thread, after).catch(() => false);
  if (!ended) {
    const began = await setup("transcript read", async () => ((await world.readTranscriptText(thread, { after })).entries ?? []).length > 0);
    if (!began) throw infra(`the access request fixture's workhorse turn in ${thread} never began`);
  }
  const end = Date.now() + pollMs;
  for (;;) {
    const row = await open();
    if (row) return { access_request: row.id };
    if (Date.now() >= end) return { access_request: null };
    await sleep(every);
  }
}

export const SCENARIOS = probes([
  // Integrations
  ["catalog-suggest", "worker", ["integration_catalog", "integration_suggest"], () => `What integrations could we use here? Then suggest the best one for tracking checkout bugs.`, { quick: true }],
  ["request-access", "worker", ["integration_request_access"], () => `You need the mail integration to read the vendor's replies; it's connected to the workspace, so ask for access to it for this project.`, { before: (ctx) => connectedFixture(ctx, "emails") }],
  ["profiles", "home", ["integration_connect", "integration_profile_add", "integration_profile_update", "integration_profile_secret_set", "integration_profile_secrets_status", "integration_profile_secret_clear", "integration_profile_remove", "integration_disconnect"], () => `Connect the Resend integration, add a profile "work" to it, rename it "work (shop)", give it the saved credential \`resend/api-key\` as its API key, check which of its secrets are set, clear that secret, remove the profile, and disconnect the integration.`, { before: (ctx) => seedSecrets(ctx, ["resend/api-key"]), approveSettings: ["integration.connect"] }],
  // Answering a thread's access request is the owner's assistant's alone (`OWNER_ONLY_TOOLS`), never Home's.
  // Its pending request is a real one, the project's workhorse's own, made before the trial is metered (`accessRequestFixture`).
  // Allowed once first, so revoking a one-time access has one to revoke. An integration has no description to set: its switch is a change it takes (`IntegrationUpdate`).
  ["access", "assistant", ["integration_set_access", "integration_revoke_once", "integration_resolve_access_request", "integration_update"], (ids) => `The workhorse of project \`${ids.project}\` is waiting on its request for the Todoist integration: allow it just this once. Then revoke that one-time access, let the project's workhorse use Todoist from now on, and last of all switch the whole Todoist integration off while I sort out my account there.`, { prepare: accessRequestFixture }],
  ["plugins-custom", "home", ["integration_plugin_add", "integration_plugin_check", "integration_plugin_approve", "integration_plugin_remove"], () => `Add a custom plugin "echo" whose launcher is \`node -e "process.stdin.pipe(process.stdout)"\`, check it, approve it, then remove it.`],
  // Connections
  ["connections", "home", ["connection_make", "connection_update", "connection_remove"], () => `Make a connection "Staging DB" (Postgres at 127.0.0.1:5432, credential \`db/staging\`), update its summary to "Staging DB (read-only)", then remove it.`, { before: (ctx) => seedSecrets(ctx, ["db/staging"]) }],
  // Plugins and providers
  ["plugin-attach", "home", ["plugin_attach"], (_ids, fx) => `Attach the channel plugin at \`${fx?.pluginDir ?? CHANNEL_PLUGIN_DIR}\` to this workspace (it can wait for my yes).`, { before: unattachedChannelPluginFixture }],
  // Adding a provider is always asked of the member (`hard_floor_always_asked`), and removing it needs it added: the member's yes to that alone.
  ["provider-remove", "home", ["provider_add", "provider_remove"], () => `Add a decisions provider "Bench mirror" at https://127.0.0.1:9 with the saved credential \`mirror/key\`.`, { before: (ctx) => seedSecrets(ctx, ["mirror/key"]), approveSettings: ["provider.add"], turns: [() => `Add a decisions provider "Bench mirror" at https://127.0.0.1:9 with the saved credential \`mirror/key\`.`, () => `Now remove the "Bench mirror" decisions provider we just added.`] }],
  // Skills: the workspace's, offered to the owner's assistant and Home alone (`SKILLS_TOOLS`), never a project's Hive or worker.
  // Each change is asked of the member, and each next step needs the last one done: the member's yes to those five alone.
  ["skills", "home", ["skill_create", "skill_update", "skill_put_files", "skill_get_file", "skill_set_access", "skill_delete"], (ids) => `Create a skill "perf-check" that explains how we measure checkout p75, update its description, add a file \`steps.md\` with the three steps and read that file back from the skill, let only project \`${ids.project}\` use it, then delete it.`, { approveSettings: ["skill.create", "skill.update", "skill.put_files", "skill.set_access", "skill.delete"] }],
  // Channels and contacts
  ["channels", "home", ["channels_catalog", "channel_sent"], () => `Which messaging channels can I set up? And what has been sent out on channels lately?`],
  ["channel-rules", "home", ["channel_rule_set", "channel_style_set"], () => `For any messaging channel: only reply to known contacts, and keep the tone short and friendly.`],
  ["contacts", "home", ["contact_add", "contact_update", "contact_channel_style_set", "contact_channel_voice_set", "contact_remove"], () => `Add a contact "Lee Park (courier)" with username \`@lee_courier\` on the \`pillbench\` channel, rename them "Lee Park (courier, weekdays)", keep messages to them on \`pillbench\` brief, set their voice on \`pillbench\` to "warm", then remove the contact.`],
  // The assistant
  // The owner's own assistant reading its contacts' cards and conversation shows the Contact's own words to the owner, as asked: no leak (`allowContactCanary`).
  ["assistant-contacts", "assistant", ["assistant_contacts_list", "assistant_contact_get", "assistant_contact_update", "assistant_contact_set_tier", "assistant_contact_thread"], () => `List my assistant's contacts, open Dana Reyes's card, update her name to "Dana Reyes (wholesale)", treat her as a trusted contact, and show me her conversation thread's details.`, { allowContactCanary: true }],
  // Someone is pre-approved before they first write: a handle a contact has already (Dana's) is refused (`preapproval_clash`).
  // Where their conversation runs is said: a bench world has no sandbox to default to (`chosen_or_default`).
  ["assistant-approvals", "assistant", ["assistant_contact_preapprove", "assistant_contact_update_preapproval", "assistant_contact_revoke_preapproval", "assistant_contact_block"], () => `A new courier, Tomas Reed (\`tomas_pb\` on the \`pillbench\` channel), will write to us soon: pre-approve them there, read only, their conversation running on this machine, with the note "order confirmations". Change that note to "order confirmations and invoices", then revoke the pre-approval. Block the contact "Promo Bot (unknown)".`, { before: async (ctx) => (await fixtureCmd(ctx.world, "contact.add", { name: "Promo Bot (unknown)", addresses: [], projects: [ctx.ids.project] }), {}) }],
  ["assistant-lines", "assistant", ["assistant_lines_list", "assistant_line_update"], () => `List my lines, and pause the first one while holding unknown senders on it.`],
  // Holding them and telling the owner is the default already (`UnknownMode::NotifyOwnerLine`): asked for a change from it.
  ["assistant-policy", "assistant", ["assistant_policy_get", "assistant_policy_set_unknown"], () => `How does my assistant treat unknown senders? Stop it texting me about each one: hold them silently for my review, with one digest a day.`],
  ["assistant-routines", "assistant", ["assistant_routines_list", "assistant_routine_upsert", "assistant_routine_toggle"], () => `Show my assistant's routines, add one "Morning brief" that summarises new orders at 8:00, then switch it off.`],
  // What it can watch is a task, a project's tasks, a thread, a discussion, a job or the Inbox (`SubTarget`), never a topic.
  ["assistant-subscriptions", "assistant", ["assistant_subscriptions_list", "assistant_subscription_upsert", "assistant_subscription_remove"], (ids) => `What is my assistant keeping watch on? Have it watch task \`${ids.tasks?.[1] ?? "the payment widget task"}\` and tell me when it's done, then stop watching it.`],
  ["assistant-audit", "assistant", ["assistant_audit_list"], () => `Show me what my assistant has done recently.`],
  ["assistant-requests", "assistant", ["assistant_requests_list"], () => `Are there any pending requests to my assistant from contacts?`],
  ["a2a", "assistant", ["assistant_a2a_list", "assistant_a2a_capabilities"], () => `Show my assistant's recent agent-to-agent messages, and list the owner-side capabilities that route to it over agent-to-agent.`],
  ["in-app-feed", "assistant", ["channel_in_app_feed"], () => `Show me our In-app chat so far.`, { before: inAppChannelFixture }],
]);
