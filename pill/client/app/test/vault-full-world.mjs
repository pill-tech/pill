// A vault at the size a person really has (54 items) on a real hub, for the vault's own screens and the ask that picks
// from it: API keys, plain secrets, cards, one-time codes and logins typed in by hand, two items an agent's ask saved,
// and logins synced from 1Password, KeePassXC and Bitwarden (`sync`), which come in through the hub's own sync
// from the stand-in node (`PILL_STAND_IN_LOGINS`) and, for Bitwarden, which the hub reads itself, a stand-in `bw`. Every value is made up. Read by test/vault-table-shots.mjs.

import { chmodSync, mkdtempSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { openApp } from "./browser.mjs";
import { HUB, J, askOf, cmd as run, madeId, rows, sleep } from "./asks-interactive-world.mjs";

/** A command, its refusal said in one line. */
const cmd = (hub, name, args, thread) => {
  try {
    return run(hub, name, args, thread);
  } catch (e) {
    throw new Error(`${name}: ${String(e.stdout || e.message).slice(0, 500)}`);
  }
};

export { J, cmd, rows, sleep };
export const PASSWORD = "a long vault password";
const fake = (...bits) => ["sample", ...bits, "not", "real"].join("_");

const KEYS = [
  ["STRIPE_LIVE_KEY", "api_key", "Stripe live"],
  ["STRIPE_TEST_KEY", "api_key", "Stripe test"],
  ["STRIPE_WEBHOOK_SECRET", "generic", "Stripe webhook signing"],
  ["OPENAI_API_KEY", "api_key", "OpenAI"],
  ["ANTHROPIC_API_KEY", "api_key", "Anthropic"],
  ["CLOUDFLARE_DNS_TOKEN", "api_key", "Cloudflare DNS"],
  ["RESEND_API_KEY", "api_key", "Resend"],
  ["SENTRY_RELEASES_TOKEN", "api_key", "Sentry releases"],
  ["LINEAR_API_KEY", "api_key", "Linear"],
  ["GITHUB_RELEASE_TOKEN", "api_key", "GitHub release bot"],
  ["NPM_PUBLISH_TOKEN", "api_key", "npm publish"],
  ["MAPBOX_TOKEN", "api_key", "Mapbox"],
  ["TELEGRAM_BOT_TOKEN", "api_key", "Telegram bot"],
  ["APP_STORE_CONNECT_KEY", "generic", "App Store Connect"],
  ["DEPLOY_SSH_KEY", "generic", "Deploy key, production"],
  ["POSTGRES_PRODUCTION_URL", "generic", "Postgres, production"],
  ["POSTGRES_STAGING_URL", "generic", "Postgres, staging"],
  ["STUDIO_WIFI", "generic", "Studio Wi-Fi"],
];
const card = (cardholder, number, exp_month, exp_year, cvv) => ({ cardholder, number, exp_month, exp_year, cvv });
const CARDS = [
  ["TRAVEL_CARD", "Travel card", card("A Member", "4242 4242 4242 4242", 12, 2030, "987")],
  ["SOFTWARE_CARD", "Software subscriptions", card("A Member", "5555 5555 5555 4444", 8, 2028, "321")],
  ["OPERATIONS_AMEX", "Operations", card("Studio Example", "3782 822463 10005", 3, 2029, "4321")],
  ["ADS_CARD", "Ads budget", card("Studio Example", "4000 0566 5566 5556", 1, 2027, "654")],
];
const SEED = "JBSWY3DPEHPK3PXPJBSWY3DP";
const CODES = [
  ["AWS_ROOT_CODE", "AWS root", { secret: SEED, issuer: "Amazon Web Services", account: "root@example.com" }],
  ["NPM_CODE", "npm", { secret: SEED, issuer: "npm", account: "studio-bot" }],
  ["GOOGLE_ADMIN_CODE", "Google Workspace admin", { secret: SEED, issuer: "Google", account: "admin@example.com" }],
];
const LOGINS = [
  ["SUPPLIER_PORTAL", "Supplier portal", "accounts@example.com", "https://portal.supplier.example"],
  ["MERCURY_LOGIN", "Mercury", "finance@example.com", "https://app.mercury.com"],
  ["PERMITS_LOGIN", "City permits and licensing portal", "studio.example.permits@example.com", "https://permits.city.example"],
];
/** What each manager holds: [title, username, address, a one-time code of its own]. */
const MANAGERS = {
  onepassword: {
    label: "1Password Work",
    items: [
      ["GitHub", "a-member", "https://github.com", true], ["GitHub release bot", "studio-release-bot", "https://github.com", true], ["AWS console", "deploys@example.com", "https://console.aws.amazon.com", true],
      ["Figma", "design@example.com", "https://figma.com"], ["Notion", "a.member@example.com", "https://notion.so"], ["Slack", "a.member@example.com", "https://studio-example.slack.com", true],
      ["Vercel", "deploys@example.com", "https://vercel.com"], ["Stripe dashboard", "finance@example.com", "https://dashboard.stripe.com", true], ["Linear", "a.member@example.com", "https://linear.app"],
      ["Google Workspace", "admin@example.com", "https://admin.google.com", true], ["Grafana", "oncall@example.com", "https://grafana.com"],
    ],
  },
  keepassxc: {
    label: "Personal.kdbx",
    items: [
      ["Uber", "+1 415 555 0142", "https://uber.com"], ["PayPal", "a.member@example.com", "https://paypal.com", true], ["DigitalOcean", "a.member@example.com", "https://cloud.digitalocean.com"],
      ["Fastmail", "a.member@example.com", "https://fastmail.com"], ["Harbour Air", "HA-5550142", "https://harbourair.example"], ["Riverside Clinic", "a.member@example.com", "https://my.riverside-clinic.example"], ["Todoist", "a.member@example.com", "https://todoist.com"],
    ],
  },
  bitwarden: {
    label: "Bitwarden Shared",
    items: [
      ["Cloudflare", "infra@example.com", "https://dash.cloudflare.com", true], ["Hetzner", "infra@example.com", "https://console.hetzner.com"], ["Xero", "books@example.com", "https://login.xero.com", true],
      ["Shopify", "store@example.com", "https://admin.shopify.com"], ["Webflow", "design@example.com", "https://webflow.com"], ["Hugging Face", "studio-example", "https://huggingface.co"], ["Intercom", "support@example.com", "https://app.intercom.com"],
    ],
  },
};
const login = (title) => title.toUpperCase().replace(/[^A-Z0-9]+/g, "_");

/** `many` more made-up logins, for how it holds at hundreds. */
const crowd = (many) => Array.from({ length: many }, (_, i) => [`Client ${String(i + 1).padStart(3, "0")} portal`, `account${i + 1}@example.com`, `https://client${i + 1}.example`]);

/** The app on a demo hub with a full vault to come. `sync`: password manager sync on, as `vault_sync_ui`; `lock`: a Vault password offered. */
export async function fullVaultApp({ sync = true, lock = false, many = 0, signal, ...opts } = {}) {
  const had = { PILL_DEMO_HUB_ENV: process.env.PILL_DEMO_HUB_ENV, PILL_STAND_IN_LOGINS: process.env.PILL_STAND_IN_LOGINS, PATH: process.env.PATH };
  const dir = mkdtempSync(join(tmpdir(), "vault-full-"));
  const file = join(dir, "logins.json");
  const day = 86_400_000;
  writeFileSync(file, J(Object.fromEntries(Object.entries(MANAGERS).map(([p, { items }]) => [p, [...items, ...(p === "onepassword" ? crowd(many) : [])].map(([label, username, url, code], i) => ({
    external_id: `${p}-${i}`, label, kind: "password", username, password: fake(p, String(i)), urls: [url], external_hash: `r${i}`, external_updated_at: Date.now() - (i + 2) * 9 * day,
    ...(code ? { totp_uri: `otpauth://totp/${encodeURIComponent(label)}?secret=${SEED}&issuer=${encodeURIComponent(label)}` } : {}),
  }))]))));
  // Bitwarden's own CLI as the hub's adapter runs it: it signs in, unlocks, and lists what is above.
  const items = MANAGERS.bitwarden.items.map(([name, username, uri, code], i) => ({
    id: `22222222-bbbb-4ccc-8ddd-0000000000${10 + i}`, type: 1, name, folderId: null, collectionIds: [], notes: null, revisionDate: new Date(Date.now() - (i + 2) * 9 * day).toISOString(),
    login: { username, password: fake("bw", String(i)), uris: [{ match: null, uri }], totp: code ? SEED : null },
  }));
  writeFileSync(join(dir, "bw"), `#!${process.execPath}\nconst a = process.argv.slice(2).join(" ");\nprocess.stdout.write(a.startsWith("unlock") ? "a-session" : a.startsWith("list items") ? ${J(J(items))} : a.startsWith("list") ? "[]" : a.startsWith("--version") ? "2026.11.0" : "ok");\n`);
  chmodSync(join(dir, "bw"), 0o755);
  process.env.PATH = `${dir}${delimiter}${process.env.PATH}`;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: [sync ? "vault_sync_ui" : "-vault_sync_ui", lock ? "vault_password" : "-vault_password"].join() });
  process.env.PILL_STAND_IN_LOGINS = file;
  try {
    return await openApp({ width: 1440, height: 900, realistic: true, quiet: true, webgl: true, ...opts, signal });
  } finally {
    for (const [k, v] of Object.entries(had)) v === undefined ? delete process.env[k] : (process.env[k] = v);
  }
}

const say = (out, what) => {
  if (out?.ok === false || out?.result?.ok === false) throw new Error(`${what}: ${J(out).slice(0, 400)}`);
  return out;
};

/** Fills the vault, sets who may use what, and raises the asks: each ask's id by what it shows. */
export async function fill(app, { sync = true } = {}) {
  const { hub } = app;
  const save = (name, kind, label, value) => say(cmd(hub, "secret.save", { name, kind, ...(label ? { label } : {}), value: typeof value === "string" ? value : J(value) }), name);
  for (const [name, kind, label] of KEYS) save(name, kind, label, fake(name.toLowerCase()));
  for (const [name, label, value] of CARDS) save(name, "card", label, value);
  for (const [name, label, value] of CODES) save(name, "totp", label, value);
  for (const [name, label, username, url] of LOGINS) save(name, "password", label, { username, password: fake(name), urls: [url] });
  // What the demo's own channels keep is no part of a person's vault.
  for (const s of JSON.parse(execFileSync(HUB, ["read", "secrets.list", "{}", "--data", hub]).toString())?.result?.secrets ?? []) if (/^(demo|stripe-test-key)/.test(s.name)) cmd(hub, "secret.delete", { name: s.name });
  const projects = rows(hub, "project").filter((p) => p.state !== "archived");
  const project = (projects.find((p) => /billing/i.test(p.name)) ?? projects[0]).id;
  const other = projects.find((p) => p.id !== project)?.id;
  const machine = rows(hub, "node").find((n) => n.name === "Studio server")?.id;
  if (sync && !machine) throw new Error(`no Studio server among ${rows(hub, "node").map((n) => n.name).join(", ")}`);
  if (sync) {
    for (const [provider, { label }] of Object.entries(MANAGERS)) {
      say(cmd(hub, "vault.source_add", { provider, label, mode: "mirror", direction: "pull_only", schedule: { every: "daily" }, ...(provider === "bitwarden" ? { locality: "hub", settings: { auth: "api_key", server_url: "https://vault.bitwarden.com" }, credential: J({ client_id: "user.sample", client_secret: fake("client"), master_password: fake("master") }) } : { locality: "machine_pool", machine_pool: [machine] }), default_policy: "ask_each_time" }), label);
    }
    for (const s of rows(hub, "workspace")[0].vault_sources) say(cmd(hub, "vault.source_sync", { id: s.id, mode: "pull" }), `sync ${s.label}`);
    const short = rows(hub, "workspace")[0].vault_sources.filter((s) => !s.status?.item_count);
    if (short.length) throw new Error(`nothing synced from ${J(short.map((s) => [s.label, s.status]))}`);
  } else {
    // Sync off, as the hubs people have today: the same logins, typed in by hand.
    for (const { items } of Object.values(MANAGERS)) for (const [label, username, url] of items) save(`${login(label)}_LOGIN`, "password", label, { username, password: fake(login(label)), urls: [url] });
  }
  const ask = { mode: "ask_each_time" };
  const always = (max_amount_minor, currency) => ({ mode: "blanket", ...(max_amount_minor ? { max_amount_minor, currency } : {}) });
  const policy = (secret, p) => say(cmd(hub, "secret.set_policy", { secret, assistant: ask, projects: {}, ...p }), `policy ${secret}`);
  policy("TRAVEL_CARD", { assistant: always(50_000, "USD"), channels_may_approve: true });
  policy("SOFTWARE_CARD", { assistant: always(20_000, "USD"), projects: { [project]: always(5_000, "USD"), ...(other ? { [other]: always(5_000, "USD") } : {}) } });
  policy("OPERATIONS_AMEX", { allow_projects_list: false });
  policy("SUPPLIER_PORTAL", { projects: { [project]: always() } });
  policy("PERMITS_LOGIN", { allow_projects_list: false });
  policy(sync ? "1p/github-release-bot" : "GITHUB_RELEASE_BOT_LOGIN", { assistant: always(), projects: { [project]: always() } });
  policy(sync ? "1p/vercel" : "VERCEL_LOGIN", { projects: { [project]: always() } });

  const thread = (title) => madeId(say(cmd(hub, "thread.create", { project, title, harness: "claude-code" }), title));
  const payouts = thread("Reconcile the November payouts");
  const raise = (title, context, parts, by = payouts) => {
    const out = askOf(say(cmd(hub, "ask.raise", { title, context, parts }, by), title));
    if (!out?.id) throw new Error(`"${title}" was not asked`);
    return out.id;
  };
  // Two an agent asked for and the member answered with a value: kept under their names alone, with no label.
  for (const name of ["S3_BACKUP_SECRET", "slack-signing-secret"]) {
    const id = raise(`Add ${name}`, "Needed for the nightly backup.", [{ id: "s", kind: "secret", name, what: `The ${name} value` }]);
    say(cmd(hub, "ask.answer", { ask: id, part: "s", value: { kind: "given", secret: fake(name) } }), `answer ${name}`);
  }
  const context = "The November payouts are $1,284 short of the bank deposits. Reading the payout list from Stripe shows which refunds were taken out, so the books can close on Friday.";
  const asks = {
    // Nothing is kept under the asked name: the member finds the right one among them all.
    find: raise("Which Stripe key should the payout check use?", context, [{ id: "s", kind: "secret", name: "STRIPE_SECRET_KEY", what: "A Stripe key that can read payouts", service: "Stripe", setup_url: "https://dashboard.stripe.com/apikeys", env: "STRIPE_API_KEY" }]),
    // The asked name is kept already.
    exact: raise("Use the release token again?", "The 2.4 tag is ready to push.", [{ id: "s", kind: "secret", name: "GITHUB_RELEASE_TOKEN", what: "The token that pushes release tags", service: "GitHub" }], thread("Cut the 2.4 release")),
    login: raise("Sign in to the supplier portal", "December invoices are posted there and the first is due on Friday.", [{ id: "s", kind: "secret", secret_kind: "password", name: "SUPPLIER_LOGIN", what: "The login for the supplier portal", service: "Supplier portal" }], thread("Download the supplier invoices")),
  };

  asks.spend = raise("Renew the hosting", "The hosting plan renews on the first unless it is paid before then.", [{ id: "s", kind: "spend", vendor: "Example Hosting", item: "Hosting, 12 months", amount: 14_900, currency: "USD", how_often: "once", card: "TRAVEL_CARD" }], thread("Pay the monthly bills"));

  /** Sets a Vault password, and raises an ask to unlock one item with it. */
  const lock = (password) => {
    say(cmd(hub, "vault.password_enable", { password }), "the Vault password");
    asks.unlock = raise("Download the supplier invoices", context, [{ id: "u", kind: "vault_unlock", secret: "SUPPLIER_PORTAL", action: "login_fill", reason: "Sign in to download the December invoices", target: "portal.supplier.example" }]);
  };
  return { project, thread: payouts, plain: thread("Quarterly summary"), asks, raise, lock };
}
