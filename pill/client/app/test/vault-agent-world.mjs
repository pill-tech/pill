// A vault agents keep their own credentials in (AVW-2), on a real hub that offers it, as every hub does (`agent_vault_writes`): what threads
// of two projects and of Home stored and rotated (`secret.store`, as an agent calls it), what the owner keeps by hand,
// and logins synced from a password manager: the hub's own 1Password adapter, with `op` itself stood in by a script that
// answers with two made-up items and may archive none. Every name, key and number is made up.
// Used by the real-hub test (vault-agent-writes.test.mjs) and its contact sheet (vault-agent-shots.mjs).

import { chmodSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { J, cmd, madeId, rows, waitFor } from "./asks-interactive-world.mjs";
import { vaultApp } from "./vault-password-world.mjs";

export const FEATURES = "vault_sync_ui,agent_vault_writes";
const SEED = ["JBSW", "Y3DP", "EHPK", "3PXP"].join("");
const login = (username, password, ...urls) => J({ username, password, urls });

const ITEMS = [
  { id: "oppager0001", title: "PagerDuty", user: "alerts@northwind.example", url: "https://alerts.northwind.example" },
  { id: "opfigma0001", title: "Figma", user: "design@northwind.example", url: "https://figma.com" },
];
/** `op`, as the adapter runs it: its version, the list, and every listed item whole, one JSON document after another. */
const op = (items) => `#!${process.execPath}
const ITEMS = ${J(items)};
const at = process.argv.slice(2);
const row = (i) => ({ id: i.id, title: i.title, version: 3, vault: { id: "vlt1", name: "Team" }, category: "LOGIN", updated_at: "2026-12-20T09:00:00Z", additional_information: i.user, urls: [{ primary: true, href: i.url }] });
const whole = (i) => ({ ...row(i), fields: [{ id: "username", type: "STRING", purpose: "USERNAME", label: "username", value: i.user }, { id: "password", type: "CONCEALED", purpose: "PASSWORD", label: "password", value: "made-up-" + i.id }] });
if (at[0] === "--version") console.log("2.30.3");
else if (at[0] === "item" && at[1] === "list") console.log(JSON.stringify(ITEMS.map(row)));
else if (at[0] === "item" && at[1] === "get") console.log(ITEMS.filter((i) => at[2] === "-" || at[2] === i.id).map((i) => JSON.stringify(whole(i))).join("\\n"));
else if (at[0] === "item" && at[1] === "delete") (console.error("[ERROR] the service account does not have permission to perform this action"), process.exit(1));
else process.exit(1);
`;

/** The app on such a hub; `offered: false`, on one told to leave agents' writes out; `synced`: more items its password manager holds. */
export async function agentVaultApp({ offered = true, password = false, synced = [], ...opts } = {}) {
  const bin = mkdtempSync(join(tmpdir(), "pill-op-"));
  writeFileSync(join(bin, "op"), op([...ITEMS, ...synced]));
  chmodSync(join(bin, "op"), 0o755);
  const path = process.env.PATH;
  process.env.PATH = `${bin}${delimiter}${path ?? ""}`;
  try {
    return await vaultApp({ offered: password, features: offered ? FEATURES : "vault_sync_ui,-agent_vault_writes", ...opts });
  } finally {
    process.env.PATH = path;
  }
}

/** Keeps `value` under `name` as `thread` does, through its own tool's command. */
export const store = (app, thread, name, kind, value, more = {}) => cmd(app.hub, "secret.store", { name, kind, value, ...more }, thread);

/** Fills the vault. The names and threads it made; `names.*` are what the tests open. `synced`: as many more items as `agentVaultApp` was given. */
export async function stockAgents(app, synced = 0) {
  const { hub } = app;
  const [cobalt, harbor] = app.world.projects;
  const thread = (title, project) => {
    const id = madeId(cmd(hub, "thread.create", { title, harness: "claude-code", ...(project ? { project } : {}) }));
    if (!id) throw new Error(`no thread "${title}"`);
    return id;
  };
  const metrics = thread("Set up the metrics dashboard", cobalt);
  const rotate = thread("Rotate the staging credentials", cobalt);
  const release = thread("Publish the companion package", harbor);
  const travel = thread("Book the team offsite");

  // The owner's own.
  const save = (name, kind, label, value) => cmd(hub, "secret.save", { name, kind, label, value });
  save("TRAVEL_CARD", "card", "Travel card", J({ cardholder: "A Member", number: ["4242", "4242", "4242", "4242"].join(" "), exp_month: 12, exp_year: 2030, cvv: "987" }));
  save("GITHUB_LOGIN", "password", "GitHub", login("a-member", "made-up-one", "https://github.com"));
  save("DEPLOY_KEY", "api_key", "Deploy key", "made-up-deploy-key-0123");

  // Cobalt's: a login its agents rotated twice, its one-time code, and a key only Cobalt reaches.
  store(app, metrics, "cobalt/grafana", "password", login("setup@northwind.example", "made-up-a", "https://grafana.northwind.example"), { label: "Grafana" });
  const code = (account) => `otpauth://totp/Grafana:${account}?secret=${SEED}&issuer=Grafana`;
  // From its second version on it carries its own code key: the first, put back, takes that away.
  for (const password of ["made-up-b", "made-up-c"])
    store(app, rotate, "cobalt/grafana", "password", J({ username: "metrics-bot@northwind.example", password, urls: ["https://grafana.northwind.example"], totp_uri: code("metrics-bot") }), { replace: true });
  store(app, metrics, "cobalt/grafana-2fa", "totp", code("setup"), { label: "Grafana code" });
  store(app, rotate, "cobalt/grafana-2fa", "totp", code("metrics-bot"), { replace: true });
  store(app, rotate, "cobalt/grafana-2fa", "totp", code("metrics-bot"), { replace: true });
  // The owner's own edit over it.
  cmd(hub, "secret.save", { name: "cobalt/grafana-2fa", kind: "totp", label: "Grafana code", replace: true, value: J({ secret: SEED, issuer: "Grafana", account: "metrics-bot", digits: 6, period: 30, algorithm: "SHA1" }) });
  store(app, metrics, "cobalt/sentry-token", "api_key", "made-up-sentry-1", { label: "Sentry token" });
  for (let n = 2; n <= 8; n++) store(app, n % 2 ? metrics : rotate, "cobalt/sentry-token", "api_key", `made-up-sentry-${n}`, { replace: true });
  // One in a project of a longer name, rotated once.
  const backlog = rows(hub, "project").find((p) => p.name === "Platform backlog")?.id;
  if (!backlog) throw new Error("the demo has no Platform backlog");
  const registry = thread("Move the package registry to its new home", backlog);
  store(app, registry, "platform/registry", "password", login("registry-bot@northwind.example", "made-up-f", "https://registry.northwind.example"), { label: "Package registry" });
  store(app, registry, "platform/registry", "password", login("registry-bot@northwind.example", "made-up-g", "https://registry.northwind.example"), { replace: true });
  // A sealed project's: its own alone, whatever its kind, and told to no other.
  cmd(hub, "compartment.create", { name: "Client work", sealed: true });
  cmd(hub, "project.create", { name: "Northwind audit" });
  const audit = rows(hub, "project").find((p) => p.name === "Northwind audit").id;
  cmd(hub, "project.set_compartment", { project: audit, compartment: rows(hub, "compartment").find((c) => c.name === "Client work").id });
  store(app, thread("Review the client's portal", audit), "audit/portal", "password", login("auditor@northwind.example", "made-up-h", "https://portal.northwind.example"), { label: "Client portal" });
  // Harbor's, and Home's.
  store(app, release, "harbor/npm-publish", "api_key", "made-up-npm-1", { label: "npm publish token" });
  store(app, travel, "offsite/airline", "password", login("offsite@northwind.example", "made-up-d", "https://book.airline.example"), { label: "Airline portal" });

  // Synced, by the hub's own adapter.
  cmd(hub, "vault.source_add", { provider: "onepassword", label: "Team 1Password", locality: "hub", schedule: { every: "manual" }, scope: { vaults: ["Team"] }, credential: `ops_${"made0up0".repeat(6)}` });
  const source = rows(hub, "workspace")[0]?.vault_sources?.[0]?.id;
  cmd(hub, "vault.source_sync", { id: source, mode: "pull" });
  await waitFor("its logins synced", () => rows(hub, "workspace")[0].vault_sources[0].status.item_count === ITEMS.length + synced);

  return { cobalt, harbor, audit, source, threads: { metrics, rotate, release, travel }, names: { long: "platform/registry", sealed: "audit/portal", login: "cobalt/grafana", code: "cobalt/grafana-2fa", key: "cobalt/sentry-token", home: "offsite/airline", card: "TRAVEL_CARD", own: "DEPLOY_KEY" } };
}

/**
 * Spreads when each was made and written over the last weeks, for a picture: everything here was stored a moment ago.
 * Only the times beside each version are written, in the demo's own `keys.db`; what is sealed is not touched.
 */
export function backdate({ hub }) {
  const db = new DatabaseSync(join(hub, "keys.db"));
  const HOUR = 3_600_000;
  const now = Date.now();
  try {
    db.exec("PRAGMA busy_timeout = 5000");
    const made = db.prepare("SELECT s.name, s.version FROM secret s JOIN secret_meta m ON m.name = s.name WHERE m.origin = 'agent' ORDER BY s.name").all();
    for (const [i, { name, version }] of made.entries()) {
      // The newest some hours ago, each before it four days and some hours older.
      const at = (v) => now - (3 + i * 2) * HOUR - (version - v) * (101 + i) * HOUR;
      db.prepare("UPDATE secret_meta SET created_at = ?, updated_at = CASE WHEN updated_at IS NULL THEN NULL ELSE ? END WHERE name = ?").run(at(1), at(version), name);
      for (const row of db.prepare("SELECT version FROM secret_history WHERE name = ?").all(name)) db.prepare("UPDATE secret_history SET set_at = ? WHERE name = ? AND version = ?").run(at(row.version), name, row.version);
    }
  } finally {
    db.close();
  }
}

/** The policy the workspace's row keeps for a secret. */
export const policyKeptFor = (app, name) => rows(app.hub, "workspace")[0].vault_policies?.find((p) => p.secret === name) ?? null;
