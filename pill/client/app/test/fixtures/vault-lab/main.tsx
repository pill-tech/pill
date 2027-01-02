// The vault lab's page (test/vault-lab.mjs): one surface in one state, as its address says, drawn by the real
// components inside the markup of the screen they live in.
//   ?surface=form    the `/secret` page: `kind=` card|password|totp|custom|api_key, `state=` form|filled|errors|done|
//                    confirm|fault|loading; `fields=optional` a custom secret's fields all optional. What it sends is
//                    kept in `__vault.formSent`, and not taken while `__vault.formDown` is true
//   ?surface=ask     a `secret` part asking for a typed secret: `kind=`, `at=` inbox|card, `fill=1`
//   ?surface=spend   a `spend` part naming a vault card: `at=` inbox|card
//   ?surface=vault   Settings > Vault: `path=` "" or a secret's name, `add=` card|password|api_key|totp (its sheet open),
//                    `fill=1`; `src=` a source's id (its page), `tab=` a tab of the list, `q=` a search, `source=` one
//                    source's entries, `menu=add` Add's menu; `wizard=1` Connect a password manager (`provider=`, `way=`,
//                    `step=` 1|2|3, `limit=1` its last fold open), `edit=1` Edit, `resolve=1` a conflict's sheet,
//                    `disconnect=1` Disconnect's confirm, `unset=1` Reset to source default, `cred=1` a new credential.
//                    Five sources, two machines, 530 entries; `empty=1` none of any, `nosources=1` entries and no source,
//                    `need=one` one source that needs its owner (three do otherwise), `need=none` none, `nomac=1` no Mac
//                    paired. `twoway=1` picks Two-way at the last step. The KeePassXC conflict: `gone=1` no longer in its
//                    source, `pull=1` its source pull only, `upstream=1` with the manager's own metadata (which the hub
//                    does not send yet), `upstream=same` with metadata that reads the same on both sides, `upstream=sub` the same with
//                    one address on a subdomain (accounts.google.com), `upstream=path` with one address on another path. `own=1` a login
//                    with a policy of its own. `offline=1` a page opened before its line is up (`__vaultLine()` opens one).
//                    `mis=<source id>` that source kept where its manager does not run (`move=1` its Move sheet open).
//                    `unread=<n>` the hub could not read n of Work 1Password's logins, `unread=0` what else it keeps; `unread=late&n=<n>` those n
//                    only from its next sync on; `beside=<code>` with them a change its manager refused with it, given up on, or (`tried=1`) tried again.
//                    `retake=1` a hub that takes one of those again (`__vault.outputs["vault.item_retake"]` for what else it may answer).
//                    `held=1` the hub holds a mass removal of Work 1Password's (`remove=1` its confirm open). `kept=1` two logins kept after their
//                    source was disconnected, and one of KeePassXC's on this machine's own address. `gate=off` a hub with password
//                    manager sync off, `gate=wait` one that has not said yet; `dashlane=1` one that syncs Dashlane too, as `provider=dashlane`
//                    is. `wait=1` the workspace's row not in yet. `__vaultIndex()` is what a search of Settings finds of the vault.
//                    `__vaultGo(path)` leaves the page drawn for another of the vault's, as an address moved does.
//                    `delay=` ms before each answer, `echo=` ms from an answer to its row, `line=offline` the line down.
//   ?surface=project a project's settings, Cards: `unlisted=1` both cards' "Available to projects" off (Travel card always
//                    allowed there), `asks=1` Travel card then set back to Ask each time. `__vaultProject(name)` turns the
//                    page to another project's, as an address moved does; `__vaultProject(null)` leaves it.
// On any: `__vaultSet({ lock: true })` a Vault password on, `__vaultUnlock()` this screen's unlock, `__vaultAgain()` the vault read
// again by the app's own doing, `__vaultAskAgain()` the ask's own list (`__vault.askSaid`) read again. `lock=1` a Vault
// password on from the start; `asked=wait` the ask's own list not answered until `__vaultAskIn()`.
// `mode=` ink|paper, `dir=rtl` right to left. `window.__vaultLab` says what it drew once it is drawn. Sample card numbers are the networks'
// published test numbers, put together when the page runs.

import { render } from "@solidjs/web";
import { For, Show, createSignal } from "solid-js";
import "virtual:vault-lab-css";
import sprite from "../../../src/design/sprite.svg?raw";
import { LabTrail } from "../labTrail";
import { SecretForm } from "../../../src/secret-form/SecretForm";
import type { SecretFormState } from "../../../src/secret-form/SecretForm";
import { SecretPart } from "../../../src/asks/SecretPart";
import { refreshPartSecrets } from "../../../src/asks/secretNames";
import { vaultLockedBy } from "../../../src/asks/vaultLocked";
import { unlockVault } from "../../../src/settings/vaultLock";
import { refreshVault } from "../../../src/settings/vaultParts";
import { AskItem } from "../../../src/settings/vaultItem";
import { ProjectCards, VaultArea, vaultArea, vaultTitle } from "../../../src/settings/VaultSection";
import { showSourceItems } from "../../../src/settings/vaultPlace";
import { Page } from "../../../src/kit/Page";
import { Ic } from "../../../src/ui";

const q = new URLSearchParams(location.search);
const surface = q.get("surface") ?? "form";
const kind = q.get("kind") ?? "card";
const state = q.get("state") ?? "form";
const at = q.get("at") ?? "inbox";
const path = q.get("path") ?? "";
const add = q.get("add") ?? "";
const fill = q.get("fill") === "1";
// `fault=1`: the vault's read refused, so Settings says so instead of an empty vault.
const readFails = q.get("fault") === "1";
const src = q.get("src") ?? "";
const search = q.get("q") ?? "";
const tab = q.get("tab") ?? "";
const oneSource = q.get("source") ?? "";
const need = q.get("need") ?? "";
const noSources = q.get("nosources") === "1";
const noMac = q.get("nomac") === "1";
const offline = q.get("offline") === "1";
const limit = q.get("limit") === "1";
const menu = q.get("menu") ?? "";
const wizard = q.get("wizard") === "1";
const provider = q.get("provider") ?? "";
const way = q.get("way") ?? "";
const step = Number(q.get("step") ?? "1");
const edit = q.get("edit") === "1";
const resolve = q.get("resolve") === "1";
const disconnect = q.get("disconnect") === "1";
const credSheet = q.get("cred") === "1";
const empty = q.get("empty") === "1";
const twoWay = q.get("twoway") === "1";
const unset = q.get("unset") === "1";
const goneUp = q.get("gone") === "1";
const pullOnly = q.get("pull") === "1";
const upstreamToo = q.get("upstream") ?? "";
const held = q.get("held") === "1";
/** What a pull that could not read all of it leaves (`store_failed`): how many logins, and whether only once synced again. */
const unreadLate = q.get("unread") === "late";
/** With `unread`: a change its manager refused in the same run has the one code, and what is not read is told beside it (`unread`). Given up on, or still tried again (`tried=1`). */
const beside = q.get("beside") ?? "";
const unreadMany = Number(unreadLate ? q.get("n") : q.get("unread")) || 0;
// `mis=<source id>`: kept where its manager does not run, as one from before the hub refused that is: held with its code.
const mis = q.get("mis") ?? "";
const keptToo = q.get("kept") === "1";
const gate = q.get("gate") ?? "on";
const dashlane = q.get("dashlane") === "1" || provider === "dashlane";
const ownPolicy = q.get("own") === "1";
const unlisted = q.get("unlisted") === "1";
const mode = q.get("mode") === "paper" ? "paper" : "ink";
const phone = innerWidth <= 600;
const j = (...b: string[]) => b.join("");

document.documentElement.dataset.mode = mode;
if (q.get("dir") === "rtl") document.documentElement.dir = "rtl";
Object.assign(document.documentElement.style, { height: "auto", overflow: "visible" });
Object.assign(document.body.style, { position: "static", inset: "auto", height: "auto", overflow: "visible" });
const rootEl = document.getElementById("root");
if (rootEl) Object.assign(rootEl.style, { height: "auto", overflow: "visible" });
if (phone) document.documentElement.dataset.uAt = "phone";

const PRJ_A = "prj_01M97EWDP5QCEZDEZM20FGYDE0";
const PRJ_B = "prj_01M9DJMRBTCGBKPR6WBKPK28RV";
// VS-3: five password manager sources in every state, two of the owner's machines, and 524 synced logins.
const MIN = 60_000;
const NOW = Date.now();
const MAC = "nod_01M90GF409V5KE71TTKBFF69GW";
const LNX = "nod_01M9LAB0STUD10L1NUX0000001";
const SOURCES = [
  { id: "vs_1p01", provider: "onepassword", label: "Work 1Password", mode: "mirror", direction: "two_way", schedule: { every: "6h" }, locality: "hub", default_policy: "ask_each_time", has_credential: true, settings: { mode: "service_account" }, scope: { vaults: ["Engineering", "Shared"] }, status: { item_count: 318, last_pull_at: NOW - 40 * MIN, next_pull_at: NOW + 320 * MIN, last_push_at: NOW - 90 * MIN, pending_writebacks: 3, conflict_count: 1, supports_writeback: true, ...(q.get("held") === "1" ? { conflict_count: 0, halted: false, consecutive_failures: 0, last_error_code: "mass_tombstone_guard", last_error_at: NOW - 40 * MIN } : {}), ...(q.has("unread") && !unreadLate ? { halted: false, consecutive_failures: 0, last_error_code: beside || "store_failed", last_error_at: NOW - 40 * MIN, ...(beside ? { unread: true, conflict_count: 0, failed_writebacks: q.get("tried") === "1" ? 0 : 1 } : {}) } : {}) } },
  // Kept from before Apple Passwords was no longer offered.
  { id: "vs_apw01", provider: "apple_passwords", label: "Apple Passwords", direction: "pull_only", schedule: { every: "daily" }, locality: "machine_pool", machine_pool: [MAC], default_policy: "blanket", settings: { mode: "bridge", unattended_unlock: "on", export_path: "/Users/alex/Passwords.csv" }, status: { item_count: 142, last_pull_at: NOW - 12 * MIN, next_pull_at: NOW + 20 * 60 * MIN, active_node: MAC, supports_writeback: false } },
  { id: "vs_bw01", provider: "bitwarden", label: "Family Vaultwarden", locality: "hub", schedule: { every: "daily" }, has_credential: true, settings: { server_url: "https://vault.example.org", auth: "api_key" }, scope: { allow_domains: ["example.org"] }, status: { item_count: 41, last_pull_at: NOW - 3 * 24 * 60 * MIN, halted: true, consecutive_failures: 4, last_error_code: "bad_credential", last_error_at: NOW - 6 * 60 * MIN } },
  { id: "vs_kpx01", provider: "keepassxc", label: "Archive.kdbx", direction: pullOnly ? "pull_only" : "two_way", locality: "machine_pool", machine_pool: [LNX, MAC], schedule: { every: "daily" }, has_credential: true, node_settings: { [LNX]: { database_path: "/home/alex/Archive.kdbx" }, [MAC]: { database_path: "/Users/alex/Archive.kdbx" } }, status: { item_count: 17, last_pull_at: NOW - 2 * 24 * 60 * MIN, pull_behind_since: NOW - 2 * 24 * 60 * MIN + 30 * MIN, missed_pulls: 2, due_when_online: true, failed_writebacks: 1, conflict_count: 1, supports_writeback: true } },
  { id: "vs_pp01", provider: "proton_pass", label: "Proton Pass", locality: "hub", mode: "jit_metadata", paused: true, has_credential: true, status: { item_count: 6, last_pull_at: NOW - 5 * 24 * 60 * MIN } },
];
// Proton Pass, a vault or two of it opened no more: found by a pull of them all (`1`), or named by its filter with another (`scope`), with
// another and one more lost (`two`) or alone (`only`); one with no login here (`empty`), one only renamed (`renamed`), one with no id (`bare`).
const lost = q.get("lost") ?? "";
if (lost) {
  const home = { id: "vHome", name: "Home", items: 2 };
  const vaults = { scope: ["Work", "home"], only: ["Home"], two: ["Work", "Home", "Club"], empty: ["Work", "Old"], renamed: ["Work", "Home"] }[lost] ?? [];
  const named = { ...home, in_scope: true };
  const lost_vaults =
    { two: [named, { id: "vClub", name: "Club", items: 1, in_scope: true }], empty: [{ id: "", name: "Old", items: 0, in_scope: true }], renamed: [{ ...named, renamed_to: "House" }], bare: [{ id: "", name: "Home", items: 2 }] }[lost] ??
    (vaults.length ? [named] : [home, { id: "vClub", name: "", items: 1 }]);
  Object.assign(SOURCES.find((s) => s.id === "vs_pp01")!, { paused: false, mode: "mirror", direction: "two_way", scope: { vaults }, status: { item_count: 6, last_pull_at: NOW - 40 * MIN, halted: true, last_error_code: "share_not_found", last_error_at: NOW - 40 * MIN, lost_vaults } });
}
const misplaced = SOURCES.find((s) => s.id === mis);
if (misplaced) {
  const toMachines = misplaced.provider === "apple_passwords" || misplaced.provider === "keepassxc";
  Object.assign(misplaced, toMachines ? { locality: "hub", machine_pool: [], node_settings: {} } : { locality: "machine_pool", machine_pool: [MAC] });
  misplaced.status = { item_count: 0, halted: true, consecutive_failures: 1, last_error_code: "locality_mismatch", last_error_at: NOW - 9 * MIN } as never;
}
const SITES = ["github.com", "gitlab.com", "aws.amazon.com", "accounts.google.com", "figma.com", "notion.so", "linear.app", "slack.com", "dashboard.stripe.com", "vercel.com", "dash.cloudflare.com", "app.hubspot.com", "zoom.us", "dropbox.com", "atlassian.net", "heroku.com", "digitalocean.com", "netlify.com", "grafana.com", "pagerduty.com", "twilio.com", "sendgrid.com", "mailchimp.com", "shopify.com", "paypal.com", "wise.com", "revolut.com", "airbnb.com", "booking.com", "linkedin.com", "x.com", "medium.com", "openai.com", "anthropic.com", "docker.com", "npmjs.com", "pypi.org", "apple.com", "microsoft.com", "adobe.com", "canva.com", "miro.com", "asana.com", "trello.com", "zendesk.com", "intercom.com", "calendly.com", "loom.com", "1password.com", "proton.me"];
const WHO = ["alex", "ops", "billing", "admin", "dev", "design", "finance", "support", "alex.member", "team"];
const PREFIX: Record<string, string> = { onepassword: "1p", apple_passwords: "apw", bitwarden: "bw", keepassxc: "kpx", proton_pass: "pp" };
const PLAN = [
  ["vs_1p01", "onepassword", 318],
  ["vs_apw01", "apple_passwords", 142],
  ["vs_bw01", "bitwarden", 41],
  ["vs_kpx01", "keepassxc", 17],
  ["vs_pp01", "proton_pass", 6],
] as const;
const titled = (host: string) => {
  const base = host.replace(/^(www|app|dash|dashboard|accounts)\./, "").split(".")[0]!;
  return base === "github" ? "GitHub" : base === "aws" ? "AWS console" : base.charAt(0).toUpperCase() + base.slice(1);
};
/** As the hub writes `domains`: registrable, said once, in order (`vault-sync/src/domain.rs`); the lab's hosts all end in one label. */
const domainsOf = (urls: string[]) => [...new Set(urls.map((u) => new URL(u).hostname.split(".").slice(-2).join(".")))].sort();
const SYNCED: Array<Record<string, unknown>> = [];
for (const [sid, prov, n] of PLAN) {
  for (let i = 0; i < n; i++) {
    const host = SITES[(i * 7 + sid.length) % SITES.length]!;
    const who = WHO[(i * 3 + n) % WHO.length]!;
    const round = Math.floor(i / SITES.length);
    const label = round ? `${titled(host)} (${who})` : titled(host);
    const slug = `${host.split(".").slice(-2, -1)[0]}${round ? `-${who}` : ""}-${i}`;
    const source = SOURCES.find((x) => x.id === sid)!;
    SYNCED.push({
      name: `${PREFIX[prov]}/${slug}`,
      kind: "password",
      label,
      meta: { username: `${who}@example.com`, urls: [`https://${host}/login`], domains: domainsOf([`https://${host}/login`]), has_totp: i % 5 === 0 },
      source_id: sid,
      provider: prov,
      sync_state: "synced",
      read_only: source.direction !== "two_way",
      synced_at: NOW - (12 + i) * MIN,
    });
  }
}
// The few that are not synced and well: one in conflict, write-backs pending and failed, one gone upstream.
const mark = (name: string, change: Record<string, unknown>) => Object.assign(SYNCED.find((e) => e.name === name) ?? {}, change);
SYNCED.unshift({
  name: "1p/github",
  kind: "password",
  label: "GitHub",
  meta: { username: "ops-admin@example.com", urls: ["https://github.com/login", "https://gist.github.com"], domains: ["github.com"], has_totp: true },
  source_id: "vs_1p01",
  provider: "onepassword",
  sync_state: "conflict",
  synced_at: NOW - 40 * MIN,
  external_updated_at: NOW - 25 * MIN,
});
// The KeePassXC conflict's addresses here and, by `upstream=`, in its manager.
const BANK = ["https://online.bank.example/login", "https://app.bank.example"];
const HERE = upstreamToo === "sub" ? ["https://accounts.google.com/"] : BANK;
const THERE: Record<string, { username: string; urls: string[] }> = {
  same: { username: "alex.member", urls: BANK },
  sub: { username: "alex.member", urls: ["https://accounts.google.com/"] },
  path: { username: "alex.member", urls: ["https://online.bank.example/signin", "https://app.bank.example"] },
  "1": { username: "alex.member@example.com", urls: ["https://online.bank.example/login"] },
};
// A conflict its manager takes a change for, told as the hub tells one: the manager's side by its time alone.
SYNCED.unshift({
  name: "kpx/bank-portal",
  kind: "password",
  label: "Bank portal",
  meta: {
    username: "alex.member",
    urls: HERE,
    domains: domainsOf(HERE),
    ...(THERE[upstreamToo] ? { upstream: { label: "Bank portal", ...THERE[upstreamToo] } } : {}),
  },
  source_id: "vs_kpx01",
  provider: "keepassxc",
  sync_state: "conflict",
  read_only: pullOnly,
  synced_at: NOW - 2 * 24 * 60 * MIN,
  ...(goneUp ? { upstream_deleted: true } : { external_updated_at: NOW - 3 * 60 * MIN }),
});
for (const [i, name] of (SYNCED.filter((e) => e.source_id === "vs_1p01").slice(3, 6).map((e) => e.name as string)).entries()) mark(name, { sync_state: "pending", synced_at: NOW - (90 + i) * MIN });
mark(SYNCED.filter((e) => e.source_id === "vs_kpx01")[2]!.name as string, { sync_state: "failed" });
mark(SYNCED.filter((e) => e.source_id === "vs_apw01")[4]!.name as string, { sync_state: "tombstoned", upstream_deleted: true });

const ENTRIES = [
  { name: "TRAVEL_CARD", kind: "card", label: "Travel card", meta: { brand: "visa", last4: "4242", exp_month: 12, exp_year: 2028, cardholder: "Alex Member" } },
  { name: "OPS_AMEX", kind: "card", label: "Ops card", meta: { brand: "amex", last4: "0005", exp_month: 3, exp_year: 2029, cardholder: "Alex Member" } },
  { name: "GITHUB_LOGIN", kind: "password", label: "GitHub", meta: { username: "ops@example.com", url: "https://github.com/login" } },
  { name: "AWS_ROOT_TOTP", kind: "totp", label: "AWS root", meta: { issuer: "AWS", account: "root", digits: 6, period: 30 } },
  { name: "STRIPE_SECRET_KEY", kind: "api_key", label: null, meta: null },
  { name: "BANK_PORTAL", kind: "custom", label: "Bank portal", meta: { field_keys: ["customer_id", "pin", "memo"] } },
  ...(keptToo
    ? [
        { name: "bw/old-forum", kind: "password", label: "Old forum", meta: { username: "alex", urls: ["https://forum.example"], domains: ["forum.example"], has_totp: true } },
        { name: "bw/wiki", kind: "password", label: "Wiki", meta: { username: "alex", urls: ["https://wiki.example"], domains: ["wiki.example"] } },
        { name: "kpx/print-server", kind: "password", label: "Print server", meta: { username: "admin", urls: ["http://localhost:631/admin", "http://printer/"], domains: ["localhost", "printer"], has_totp: true }, source_id: "vs_kpx01", provider: "keepassxc", sync_state: "synced", synced_at: NOW - 12 * MIN },
        { name: "DEPLOY_NOTE", kind: "generic", label: null, meta: null },
        { name: "LINEAR_API_KEY", kind: "api_key", label: "Linear", meta: null },
      ]
    : []),
  ...SYNCED,
];
const ASK = (k: string) => ({
  id: "ask_01LAB0000000000000000000001",
  thread: "thr_01LAB0000000000000000000001",
  project: PRJ_A,
  title: k === "card" ? "Add the travel card" : k === "password" ? "Add the GitHub login" : k === "totp" ? "Add the AWS one-time code key" : "Add the bank portal login",
  state: "open",
  parts: [
    {
      id: "s",
      spec: {
        kind: "secret",
        name: k === "card" ? "TRAVEL_CARD" : k === "password" ? "GITHUB_LOGIN" : k === "totp" ? "AWS_ROOT_TOTP" : "BANK_PORTAL",
        what: "",
        secret_kind: k,
        label: k === "card" ? "Travel card" : k === "password" ? "GitHub" : k === "totp" ? "AWS root" : "Bank portal",
        scope: "workspace",
        fields: k === "custom" ? CUSTOM : [],
      },
    },
  ],
});
const CUSTOM = [
  { key: "customer_id", label: "Customer ID", input: "text", required: true },
  { key: "pin", label: "PIN", input: "secret", required: true },
  { key: "memo", label: "Memo", input: "multiline", required: false },
];

/** What the hub answers for the lab's ask, over nothing kept: `__vault.askSaid`, read again by `__vaultAskAgain()`. */
const askSaid = (): object => (globalThis as { __vault?: { askSaid?: object } }).__vault?.askSaid ?? {};
const askIn = q.get("asked") === "wait" ? new Promise<void>((r) => Object.assign(globalThis, { __vaultAskIn: () => r() })) : Promise.resolve();
// A Vault password on (`__vaultSet({ lock: true })`), and this screen's unlock of it (`__vaultUnlock()`).
vaultLockedBy(() => ((globalThis as { __vaultTick?: () => number }).__vaultTick?.(), (globalThis as { __vault?: { lock?: boolean } }).__vault?.lock === true));
Object.assign(globalThis, {
  __vaultUnlock: () => unlockVault({ password: "lab" }),
  __vaultAgain: () => refreshVault(true, { passive: true }).then(() => {}),
  __vaultAskAgain: () => refreshPartSecrets("ask_01LAB0000000000000000000001", "s", { force: true }).then(() => {}),
});
/** The logins of `unread=`, as the hub lists one whose sync it cannot read. */
const UNREAD = new Set(SYNCED.filter((e) => e.source_id === "vs_1p01" && e.sync_state === "synced").slice(0, unreadMany).map((e) => e.name));
const asRead = <E extends { name?: unknown }>(all: E[]): E[] => {
  const sent = (globalThis as { __vault?: { sent?: unknown[][] } }).__vault?.sent ?? [];
  const again = (globalThis as { __vault?: { retaken?: unknown[] } }).__vault?.retaken ?? [];
  if (!UNREAD.size || (unreadLate && !sent.some(([c]) => c === "vault.source_sync"))) return all;
  return all.map((e) => (UNREAD.has(e.name as string) && !again.includes(e.name) ? { ...e, sync_state: undefined, synced_at: undefined, provenance_unread: true, read_only: true } : e));
};
/** What is still kept, as the hub lists it after a delete. */
const left = <E extends { name?: unknown }>(all: E[]): E[] => {
  const gone = (globalThis as { __vault?: { deleted?: unknown[] } }).__vault?.deleted ?? [];
  return gone.length ? all.filter((e) => !gone.includes(e.name)) : all;
};

(globalThis as { __vault?: unknown }).__vault = {
  rows: { thread: { thr_01LAB0000000000000000000001: { id: "thr_01LAB0000000000000000000001", title: "Book the Lisbon offsite", project: PRJ_A } } },
  list: {
    project: [{ id: PRJ_A, name: "pill" }, { id: PRJ_B, name: "Accounting" }],
    compartment: [],
    node: [
      ...(noMac ? [] : [{ id: MAC, name: "MacBook Pro", os: "macos" }]),
      { id: LNX, name: "Studio Linux", os: "linux" },
    ],
  },
  health: { places: [{ kind: "node", id: MAC, up: true }, { kind: "node", id: LNX, up: false }] },
  outputs: {
    "vault.source_probe": {
      kind: "vault_sources_probed",
      found: [
        // The hub's own: five it reaches 24/7, Keeper's CLI not there yet; then the Mac's.
        { provider: "onepassword", state: "ready", supports_writeback: true },
        { provider: "bitwarden", state: "ready", supports_writeback: true },
        { provider: "proton_pass", state: "ready", supports_writeback: true },
        { provider: "keeper", state: "missing", supports_writeback: false },
        { provider: "dashlane", state: "ready", supports_writeback: false },
        // As a machine not updated yet still says it.
        { provider: "apple_passwords", state: "ready", node: MAC, supports_writeback: false },
        { provider: "keepassxc", state: "ready", node: MAC, supports_writeback: true },
        { provider: "onepassword", state: "locked", node: MAC, supports_writeback: true },
        { provider: "dashlane", state: "missing", node: MAC, supports_writeback: false },
      ],
    },
    "vault.source_add": { kind: "vault_source_kept", id: "vs_new01" },
    "vault.item_retake": ({ name }: { name: string }) => (((globalThis as { __vault?: { retaken?: unknown[] } }).__vault!.retaken ??= []).push(name), { kind: "vault_item_retaken", name, outcome: "taken" }),
    "vault.settings_unlock": { settings_token: "vsu_lab" },
    "vault.source_sync": { kind: "vault_synced", pulled: held ? 6 : lost === "two" ? 0 : 12, changed: 0, conflicts: 0, tombstoned: held ? 312 : lost ? 2 : 0, pushed: 0, failed: 0, ...(lost === "1" || lost === "two" ? { error: "share_not_found" } : {}), ...(q.has("unread") ? { error: "store_failed" } : {}) },
  },
  reads: { "secrets.list": (args: { ask?: string }) => (args?.ask ? askIn.then(() => ({ secrets: [], ...askSaid() })) : readFails ? Promise.reject(new Error("not the owner")) : { secrets: asRead(left(empty ? [] : noSources ? ENTRIES.filter((e) => !("source_id" in e)) : ENTRIES)) }) },
  refuse: {},
  workspace: {
    id: "workspace",
    vault_sources: empty || noSources ? [] : need === "none" ? SOURCES.filter((s) => s.id === "vs_apw01" || s.id === "vs_pp01") : need === "one" ? SOURCES.filter((s) => s.id !== "vs_1p01" && s.id !== "vs_kpx01") : need === "1p" ? SOURCES.filter((s) => s.id === "vs_1p01") : SOURCES,
    vault_policies: [
      { secret: "TRAVEL_CARD", assistant: { mode: "blanket", max_amount_minor: 50000, currency: "EUR", note: "" }, channels_may_approve: true, projects: { [PRJ_A]: { mode: "blanket", max_amount_minor: 20000, currency: "EUR" } }, allow_projects_list: !unlisted },
      { secret: "OPS_AMEX", assistant: { mode: "ask_each_time" }, channels_may_approve: false, projects: {}, allow_projects_list: !unlisted },
      ...(ownPolicy ? [{ secret: "apw/stripe-0", assistant: { mode: "ask_each_time" }, channels_may_approve: false, projects: {}, allow_projects_list: true, allow_domains: ["dashboard.stripe.com"] }] : []),
    ],
  },
  projects: [
    { id: PRJ_A, name: "pill", state: "active" },
    { id: PRJ_B, name: "Accounting", state: "active" },
  ],
  sent: [],
  went: [],
  lock: q.get("lock") === "1",
  offline,
  rev: 0,
  wait: q.get("wait") === "1",
  line: q.get("line") ?? "open",
  delay: Number(q.get("delay") ?? 0),
  echo: Number(q.get("echo") ?? 0),
  features: gate === "off" ? ["terminal_pty"] : gate === "wait" ? null : ["feat:vault_sync_ui", ...(dashlane ? ["feat:vault_sync_dashlane"] : []), ...(q.get("retake") === "1" ? ["feat:vault_item_retake"] : [])],
};

const holder = document.createElement("div");
holder.style.display = "none";
holder.innerHTML = sprite;
document.body.prepend(holder);

const Shell = (p: { children: unknown }) => (
  <div class="bd" style={{ height: "auto", overflow: "visible" }}>
    <div class={phone ? "scr pd app r27 phn" : "scr pd app r27"} data-mode={mode} style={{ display: "block", height: "auto", "min-height": "100dvh", overflow: "visible" }}>
      {p.children as never}
    </div>
  </div>
);

/** An ask's page in Inbox: its trail, title, context, then the part as its own section. */
const InboxPage = (p: { title: string; context: string; q: string; children: unknown }) => (
  <div class="main nar akv" data-ask="lab" style={{ "grid-area": "auto", height: "auto", overflow: "visible" }}>
    <Show when={phone}>
      <header class="pgh u-trail-h" data-trail="stacked">
        <LabTrail />
        <h1 class="tt who one akv-t u-trail-who">{p.title}</h1>
      </header>
    </Show>
    <Show when={!phone}>
      <div class="akv-nav" data-trail="stacked">
        <LabTrail />
      </div>
    </Show>
    <article class="akv-a" aria-labelledby="lab-h">
      <header class="akv-h">
        <Show when={!phone}>
          <h1 class="tt akv-t" id="lab-h">
            {p.title}
          </h1>
        </Show>
        <p class="akv-ctx">{p.context}</p>
      </header>
      <div class="akv-parts">
        <section class="akv-pt akq" data-part="s" aria-labelledby="lab-q-h">
          <h2 class="akq-h" id="lab-q-h" tabindex="-1">
            <span class="akv-q">{p.q}</span>
          </h2>
          <div class="akq-b">{p.children as never}</div>
        </section>
      </div>
    </article>
  </div>
);

const ThreadFlow = (p: { ask: string; children: unknown }) => (
  <section class="th pane" style={{ "min-height": "100dvh", height: "auto", overflow: "visible" }}>
    <div class="msgs" style={{ height: "auto", overflow: "visible" }}>
      <div class="tl" style={{ "max-width": "768px", "margin-inline": "auto", padding: phone ? "12px 16px" : "16px 24px", display: "grid", gap: "16px" }}>
        <div class="me">
          <p class="bub">Book the flights and hotel for the Lisbon offsite</p>
        </div>
        <div class="ag">
          <p>{p.ask}</p>
        </div>
        {p.children as never}
      </div>
    </div>
  </section>
);

const trail = () => (
  <span class="ask-trail">
    <button type="button" class="lk ask-src">
      <Ic i="i-open" class="ic s" />
      Open thread
    </button>
    <button type="button" class="lk ask-dms">
      Dismiss
    </button>
  </span>
);

function AskSurface() {
  const ask = ASK(kind);
  const part = ask.parts[0]!;
  if (at === "card")
    return (
      <ThreadFlow ask="I need the card details to book these. They go straight to the vault, never into this chat.">
        <article class="ask" aria-label={ask.title}>
          <h3>
            <span>{ask.title}</span>
          </h3>
          <p class="q wh">Assistant in this thread</p>
          <div class="pt">
            <SecretPart ask={ask} part={part} inline heading="h4" live trail={trail()} />
          </div>
        </article>
      </ThreadFlow>
    );
  return (
    <InboxPage title={ask.title} context="The Assistant is booking the Lisbon offsite and needs this to pay the airline and hotel." q={ask.title}>
      <SecretPart ask={ask} part={part} heading={false} live words />
    </InboxPage>
  );
}

function SpendSurface() {
  const rows: Array<[string, string]> = [
    ["Vendor", "TAP Air Portugal"],
    ["For", "4 return flights LIS"],
    ["Amount", "€1,284.00"],
    ["How often", "Once"],
  ];
  const facts = (
    <dl class="kv akv-kv">
      <For each={rows}>
        {([t, v]) => (
          <div>
            <dt>{t}</dt>
            <dd class="num">{v}</dd>
          </div>
        )}
      </For>
      <div class="vt-spend-r">
        <dt>Card</dt>
        <dd>
          <AskItem name="TRAVEL_CARD" kind="card" />
        </dd>
      </div>
    </dl>
  );
  if (at === "card")
    return (
      <ThreadFlow ask="The flights come to €1,284. I'll pay with the travel card once you approve.">
        <article class="ask" aria-label="Approve this spend?">
          <h3>
            <span>Approve this spend?</span>
          </h3>
          <p class="q wh">Assistant in this thread</p>
          <div class="pt">
            <p class="vt-spend-l">
              <AskItem name="TRAVEL_CARD" kind="card" />
            </p>
            <p class="akm">TAP Air Portugal 4 return flights LIS</p>
            <div class="acts">
              <button type="button" class="btn pri">
                Approve
              </button>
              <button type="button" class="btn">
                Not now
              </button>
              {trail()}
            </div>
          </div>
        </article>
      </ThreadFlow>
    );
  return (
    <InboxPage title="Pay for the Lisbon flights" context="The Assistant found return flights for the offsite and asks to pay with the travel card." q="Approve this spend?">
      {facts}
      <div class="akb" style={{ "margin-top": "16px" }}>
        <button type="button" class="btn pri">
          Approve
        </button>
        <button type="button" class="btn">
          Not now
        </button>
      </div>
    </InboxPage>
  );
}

function VaultSurface() {
  const [parts, setParts] = createSignal<string[]>(src ? ["sources", src] : path ? [path] : []);
  (globalThis as { __vaultGo?: (to: string[]) => void }).__vaultGo = (to) => {
    setParts(to);
    // As the app's: whatever floats over the page is closed by the address moving under it.
    (globalThis as { __vaultMoved?: () => void }).__vaultMoved?.();
  };
  // As Settings has it (SettingsAt): no Back from what is shown within the list's own page.
  const up = () => parts().length > 0 && !vaultArea.within?.(parts());
  (globalThis as { __vaultIndex?: () => unknown }).__vaultIndex = () => vaultArea.index?.() ?? [];
  return (
    <div class={{ main: true, "us-main": true, mm: phone }} style={{ "grid-area": "auto", height: "auto", overflow: "visible" }}>
      <Page title={vaultTitle(parts())} layout="wide" class="us-page" titleId="us-t" trail={<Show when={up()}><LabTrail label="Vault" /></Show>}>
        <VaultArea path={parts()} go={(a, p) => (globalThis as { __vault: { went: unknown[] } }).__vault.went.push([a, p])} />
      </Page>
    </div>
  );
}

function ProjectSurface() {
  const [project, setProject] = createSignal<string | null>("pill");
  (globalThis as { __vaultProject?: (name: string | null) => void }).__vaultProject = (name) => void setProject(name);
  return (
    <div class={{ main: true, "us-main": true, mm: phone }} style={{ "grid-area": "auto", height: "auto", overflow: "visible" }}>
      <Page title={project() ?? "Projects"} layout="reading" class="pjp">
        <div class="pjc">
          {/* One page, whichever project it is turned to, as the app's own is. */}
          <Show when={project() !== null}>
            <ProjectCards project={{ id: project() === "pill" ? PRJ_A : PRJ_B, name: project() ?? "" }} />
          </Show>
        </div>
      </Page>
    </div>
  );
}

const FORM_SPEC = (k: string) => ({
  title: k === "card" ? "Add a card" : k === "password" ? "Add a password" : k === "totp" ? "Add a one-time code key" : k === "custom" ? "Add the bank portal login" : "Add an API key",
  what: k === "card" ? "The card for the Lisbon offsite bookings" : "",
  requester: "Personal Assistant",
  name: k === "card" ? "TRAVEL_CARD" : k === "password" ? "GITHUB_LOGIN" : k === "totp" ? "AWS_ROOT_TOTP" : k === "custom" ? "BANK_PORTAL" : "STRIPE_SECRET_KEY",
  secret_kind: k,
  label: k === "card" ? "Travel card" : k === "password" ? "GitHub" : k === "totp" ? "AWS root" : k === "custom" ? "Bank portal" : "",
  fields: k === "custom" ? (q.get("fields") === "optional" ? CUSTOM.map((f) => ({ ...f, required: false })) : CUSTOM) : [],
  scope: "workspace",
  expires_at: Date.now() + 14 * 60_000 + 30_000,
});

function FormSurface() {
  const start: SecretFormState =
    state === "done"
      ? { at: "done", kept: { name: "TRAVEL_CARD", kind: "card", label: "Travel card", meta: { brand: "visa", last4: "4242", exp_month: 12, exp_year: 2028, cardholder: "Alex Member" } } }
      : state === "confirm"
        ? { at: "confirm", relay: "https://relay.example.org" }
        : state === "fault"
          ? { at: "fault", over: "expired", retry: false }
          : state === "loading"
            ? { at: "loading" }
            : { at: "form", spec: FORM_SPEC(kind) as never };
  const intake = {
    spec: async () => FORM_SPEC(kind) as never,
    submit: async (_link: unknown, body: unknown) => {
      const w = (globalThis as unknown as { __vault: { formSent?: unknown[]; formDown?: boolean } }).__vault;
      (w.formSent ??= []).push(body);
      if (w.formDown) throw new Error("the line is down");
      return { name: "TRAVEL_CARD", kind: "card", label: "Travel card", meta: { brand: "visa", last4: "4242", exp_month: 12, exp_year: 2028 } };
    },
  };
  return <SecretForm parts={null} mode={mode} phone={phone} intake={intake} start={start} />;
}

/** Values typed into the fields as a member would, so each formats and checks itself. */
function typeInto(values: Record<string, string>, scope: ParentNode = document) {
  for (const [key, value] of Object.entries(values)) {
    const el = scope.querySelector<HTMLInputElement | HTMLTextAreaElement>(`.vf-f[data-key="${key}"] .vf-in`);
    if (!el) continue;
    const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), "value")!.set!;
    set.call(el, value);
    el.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "insertFromPaste" }));
    el.dispatchEvent(new Event("blur"));
  }
}
const SAMPLE: Record<string, Record<string, string>> = {
  card: { cardholder: "Alex Member", number: j("4242", "4242", "4242", "4242"), expiry: "1228", cvv: "123" },
  password: { username: "ops@example.com", password: j("correct", "-horse-", "battery"), url: "github.com/login" },
  totp: { secret: j("otpauth://totp/AWS:root?secret=", "JBSWY3DPEHPK3PXP", "&issuer=AWS") },
  custom: { customer_id: "88120931", pin: "0000" },
  api_key: { value: j("sk_", "live_", "SAMPLE") },
};
const BAD: Record<string, string> = { cardholder: "", number: j("4242", "4242", "4242", "4241"), expiry: "0124", cvv: "12" };

const root = document.getElementById("root")!;
render(() => <Shell>{surface === "ask" ? <AskSurface /> : surface === "spend" ? <SpendSurface /> : surface === "vault" ? <VaultSurface /> : surface === "project" ? <ProjectSurface /> : <FormSurface />}</Shell>, root);

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
/** A value put in a field as a member would type or paste it, so the field formats, counts and checks itself. */
function put(el: HTMLInputElement | HTMLTextAreaElement | null | undefined, value: string) {
  if (!el) return;
  Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), "value")!.set!.call(el, value);
  el.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "insertFromPaste" }));
}
const press = (sel: string, scope: ParentNode = document) => scope.querySelector<HTMLElement>(sel)?.click();

/** Add's menu opened, and one of its lines pressed. */
async function addMenu(line?: string) {
  const at = document.querySelector<HTMLElement>(".vt-add-b");
  at?.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0, pointerType: "mouse" }));
  at?.click();
  await wait(200);
  if (!line) return;
  [...document.querySelectorAll<HTMLElement>(".u-menu-i")].find((x) => x.textContent?.trim() === line)?.click();
  await wait(400);
}

/** The vault's states: a tab, a search, one source's entries, the sheet that connects a manager at a step, a sheet open. */
async function vaultSettle() {
  if (tab) {
    press(`.vt-tab[data-tab="${tab}"]`);
    await wait(120);
  }
  if (oneSource) {
    showSourceItems(oneSource);
    await wait(120);
  }
  if (search) {
    put(document.querySelector<HTMLInputElement>("#vt-q"), search);
    await wait(120);
  }
  if (menu === "add") await addMenu();
  if (wizard) {
    await addMenu("Password manager");
    if (provider) {
      press(`.vt-pv-b[data-provider="${provider}"]`);
      await wait(80);
    }
    // A manager pressed goes on by itself; `step=1` with one is what Back shows.
    if (provider && step < 2) {
      await wait(200);
      press(".vt-wz-back");
      await wait(200);
    }
    if (step >= 2 && way) {
      await wait(200);
      press(`.vt-ways [data-way="${way}"]`);
      await wait(120);
    }
    if (step >= 2 && q.get("fill") === "1") {
      await wait(200);
      const scope = document.querySelector(".vt-wz-connect") ?? document;
      for (const ta of scope.querySelectorAll<HTMLTextAreaElement>(".vt-wz-sealed textarea")) put(ta, j("sample-", "token-", "value"));
      put(scope.querySelector<HTMLInputElement>("#vt-wz-cid"), "user.5f1c2e0a-lab");
      for (const p of scope.querySelectorAll<HTMLInputElement>('input[id^="vt-wz-p-"]')) put(p, "/Users/alex/Passwords.kdbx");
      await wait(120);
    }
    if (step >= 3) {
      press(".vt-wz-next");
      await wait(200);
      put(document.querySelector<HTMLInputElement>("#vt-wz-label"), provider === "onepassword" ? "Work 1Password" : "");
      if (twoWay) [...document.querySelectorAll<HTMLButtonElement>('[data-seg="direction"] button')].find((b) => b.textContent?.trim() === "Two-way")?.click();
      if (limit) press('.vt-fold[data-fold="limit"] > summary');
      await wait(120);
    }
  }
  if (edit) {
    press(".vt-edit-b");
    await wait(400);
  }
  if (resolve) {
    press(".vt-resolve");
    await wait(400);
  }
  if (credSheet) {
    if (document.querySelector(".vt-cred-b")) press(".vt-cred-b");
    else press(".vt-cred-r button");
    await wait(400);
  }
  if (q.get("move") === "1") {
    press(src ? ".vt-move-b" : ".vt-strip-b");
    await wait(400);
  }
  if (unset) {
    press(phone ? 'section[data-vault="access"] button.us-add' : 'section[data-vault="access"] button.us-sec-a');
    await wait(400);
  }
  if (q.get("remove") === "1") {
    press(".vt-sync-b");
    await wait(400);
  }
  // A source's own page ends in Disconnect; an entry's Delete is behind its More.
  if (disconnect && document.querySelector(".us-danger button")) press(".us-danger button");
  else if (disconnect) {
    press(".vt-more-b");
    await wait(200);
    press(".u-menu-i.danger");
  }
  if (disconnect) await wait(400);
}

async function settle() {
  if (!offline) await refreshVault(true).catch(() => {});
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  if (surface === "form" && state === "filled") typeInto(SAMPLE[kind] ?? {});
  if (surface === "form" && state === "errors") {
    typeInto(BAD);
    document.querySelector<HTMLButtonElement>(".vf-send button")?.click();
  }
  if (surface === "ask" && fill) typeInto(SAMPLE[kind] ?? {});
  if (surface === "vault" && add) {
    await addMenu({ card: "Card", password: "Password", api_key: "API key", totp: "One-time code" }[add]);
    if (fill) {
      typeInto(SAMPLE[add] ?? {}, document.querySelector(".vt-add") ?? document);
      put(document.querySelector<HTMLInputElement>("#vt-label"), add === "card" ? "Travel card" : add === "totp" ? "AWS root" : "GitHub");
    }
  }
  if (surface === "vault") await vaultSettle();
  // Locked from the start: this screen's unlock, or the project's page has no card to draw.
  if (surface === "project" && q.get("lock") === "1") {
    await unlockVault({ password: "lab" });
    await refreshVault(true).catch(() => {});
  }
  if (surface === "project" && q.get("asks") === "1") {
    [...document.querySelectorAll<HTMLButtonElement>('.vt-pj [data-secret="TRAVEL_CARD"] button')].find((b) => b.textContent?.trim() === "Ask each time")?.click();
    await wait(200);
  }
  // `save=1`: Save pressed with a name kept already (TRAVEL_CARD), so Replace is asked before anything is sent.
  if (surface === "vault" && add && q.get("save") === "1") {
    await new Promise((r) => setTimeout(r, 100));
    [...document.querySelectorAll<HTMLButtonElement>(".vt-add .u-sheet-f button")].pop()?.click();
    await new Promise((r) => setTimeout(r, 300));
  }
  await new Promise((r) => setTimeout(r, 150));
  (window as { __vaultLab?: unknown }).__vaultLab = { surface, kind, state, at, path, add, mode, phone };
}
void settle();
