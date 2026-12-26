// A real demo hub with a connection made before its built-in was held back (QuickBooks), a shipped one (GitHub) and a
// retired one (Docusign), and routines GitHub's own triggers set off (none held back has a trigger); then, where asked, a plugin of the
// owner's own with a routine of its own (`seedPlugin`): for integrations-unlisted-row-e2e.test.mjs and
// integrations-unlisted-row-shots.mjs.
//
// The hub refuses a held-back built-in a new connection, so this one is told to offer QuickBooks
// (`PILL_HUB_REVIEW_INTEGRATIONS`, for a review hub kept apart). The app holds it back all the same, as it does for a
// member who connected it before.

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { signInSeeded } from "./integrations-signed-in.mjs";

const here = dirname(fileURLToPath(import.meta.url));
export const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;

/** The demo's hub offers QuickBooks: set before `openApp`, whose demo reads it. */
export const offerQuickBooks = () => (process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_REVIEW_INTEGRATIONS: "quickbooks" }));

export const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

export const cmd = (hub, name, args) => {
  let o;
  try {
    o = JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    throw new Error(`${name}: ${String(e.stderr || e.stdout || e.message).slice(0, 400)}`);
  }
  if (o?.ok === false || o?.result?.ok === false) throw new Error(`${name}: ${J(o).slice(0, 400)}`);
  return o;
};

/** The routines each trigger sets off, by the integration. */
export const WOKEN = { github: ["Review pull requests", "Sort new issues"] };

/** A routine set off by one of an integration's triggers, on; its id. */
export function triggerRoutine(hub, project, name, integration_id, profile_id, trigger_id) {
  cmd(hub, "routine.create", { scope: { kind: "project", project: project.id }, name, when: { kind: "integration_trigger", integration_id, profile_id, trigger_id }, does: { kind: "turn", text: "Look at what is new and sort it." }, settings: { ends: { kind: "never" } } });
  const made = rows(hub, "routine").find((r) => r.name === name);
  if (made.state !== "on") cmd(hub, "routine.turn_on", { routine: made.id });
  return made.id;
}

export function seedUnlisted(hub) {
  const node = rows(hub, "node").find((n) => n.name === "Studio server" && !n.revoked);
  const project = rows(hub, "project").find((p) => !p.archived);
  for (const [id, name, slug] of [["github", "Work", "work"], ["quickbooks", "Product", "product"], ["docusign", "Legal", "legal"]]) {
    cmd(hub, "integration.connect", { integration_id: id, default_node: node.id });
    cmd(hub, "integration.profile_add", { integration_id: id, name, slug, capability_tier: "read_only" });
    cmd(hub, "integration.set_access", { place: { kind: "project", project: project.id }, integration_id: id, all_profiles: true, max_capability_tier: "read_only" });
  }
  const { refused } = signInSeeded(HUB, hub);
  if (refused.length) throw new Error(refused.join("\n"));
  for (const [name, integration_id, profile_id, trigger_id] of [
    [WOKEN.github[0], "github", "work", "prs.opened"],
    [WOKEN.github[1], "github", "work", "issues.created"],
  ])
    triggerRoutine(hub, project, name, integration_id, profile_id, trigger_id);
  return { node, project };
}

/** The seeded plugin: its id, its name, and the routine its trigger sets off. */
export const PLUGIN = { id: "com.example.weatherdesk", name: "Weatherdesk", routine: "Look into failed deploys" };

/**
 * A plugin of the owner's own, approved, given to `project`, and a routine its trigger sets off. The demo's stand-in node
 * reads no plugin file, so it is put where the hub keeps those it has checked (`custom_plugins.json`), which it checks
 * again as it starts: `app` is `restartable`.
 */
export async function seedPlugin(app, node, project) {
  const manifest = JSON.parse(readFileSync(resolve(here, "../../../plugins/template-integration/pill-plugin.json"), "utf8"));
  const text = J({ ...manifest, id: PLUGIN.id, name: PLUGIN.name });
  const kept = { id: PLUGIN.id, node: node.id, file: "/home/sam/weatherdesk/pill-plugin.json", state: "ok", from: "file", manifest_sha256: `sha256:${createHash("sha256").update(text).digest("hex")}`, manifest_json: text, added_at: 1, approved_at: 1 };
  mkdirSync(join(app.hub, "integrations"), { recursive: true });
  writeFileSync(join(app.hub, "integrations", "custom_plugins.json"), J({ version: 1, plugins: [kept] }), { mode: 0o600 });
  await app.restartHub();
  cmd(app.hub, "integration.connect", { integration_id: PLUGIN.id, default_node: node.id, tier: "custom" });
  cmd(app.hub, "integration.set_access", { place: { kind: "project", project: project.id }, integration_id: PLUGIN.id, all_profiles: true, max_capability_tier: "read_only" });
  triggerRoutine(app.hub, project, PLUGIN.routine, PLUGIN.id, "default", "deploys.failed");
}
