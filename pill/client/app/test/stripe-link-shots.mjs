// Pictures of First-Class Stripe Link UX (waves/active #21325) for the UI quality gate's Layer 2 (engineering/ui-quality-
// gate): the five surfaces of the Step 0 subpage inventory, at desktop (1440x900, a mouse), tablet (834x1194, a finger)
// and phone (390x844, a finger), in Dark (Ink) and Light (Paper). Not a test: it says what it could not reach and goes
// on, and writes manifest.json beside the pictures.
//
//   1. Settings → Integrations → Stripe Link: two Link accounts' wallets (cards, a bank account, the Link balance, a
//      nickname, the default method (a card on Personal, a bank account on Business)), Add another Link account and
//      Refresh wallet. No card routing: Settings gives access alone (ask_01MAEVZ66A72XBWT3GDZJCTFD4).
//   2. Settings → Integrations → Stripe Link → Personal: that account's wallet alone.
//   3. Stripe Link's Access sheet for a project: its accounts and levels alone.
//   4. The sign-in sheet for another Link account: the two scope switches (payments alone, then both on).
//   5. Inbox and the thread: a spend waiting for approval in Link, one that needs a browser step-up and one an
//      identity (SSN) step-up (`requires_action`), one Link approved in a currency that could not be read, held, and one
//      denied here that Link let through all the same, one Link approved for another amount, one of those Link is back at
//      the asked terms of, and one on its way (`submitted`) past its approval's time. The pending, held, changed and denied ones carry the hub's own title and Why. Then answered ones
//      (denied, cancelled, expired), two denied that Link has not said it cancelled (one that only waited, one it had
//      approved), and the notices of the denied one Link did not cancel, in the Inbox and open, and of the one not
//      confirmed. Last, those two in their thread, and an answered one there. The one on its way is pictured in the Inbox's
//      list too, with what a check of it says in passing, on a phone's card at 360px, and on a phone in each Chinese beside
//      the held one.
//      And what a cancel tried again from there says in passing (this hub's own answer: Link is not reached).
//   6. Those notices, in the list and open, each with its way to the ask; the one on a page of its own on a phone of 360 too.
//   7. Inbox History, where one denied and not confirmed as cancelled still says so.
//
//   CHROME=… node test/stripe-link-shots.mjs <folder>      (SHOTS_VIEWS=desktop,tablet,phone  SHOTS_MODES=ink,paper)
//   SHOTS_ONLY=1-detail-wallet-desktop-dark,…  takes those alone; SHOTS_WEBP=85 writes WebP at that quality, small
//   enough to carry off a build server in its output. Each picture is probed for content wider than the view (the
//   page, a wallet row or a sheet); any found is listed under `overflow` in manifest.json and the run exits 1.
//
// Needs what every real-hub picture needs (demo/run.mjs): `pill/target/release/pill-hub` and the stand-in node
// (`npm -C ../sync run stand-in`), and the built app (`npm run build`). What the record holds is seeded through the
// hub's own commands (the connection, two profiles, a project's access, and the spend asks raised as the
// hub raises them from an agent's request, and what became of those denied here: its seat, `--as-hub`, under
// PILL_HUB_DEMO_SEATS=1);
// the wallet, which a real hub reads from `link-cli` on the account's machine, is given to the page in the hub's
// `integration.wallet_list` answer by a stand-in on the sync worker's line (no Link account is ever reached), as
// integrations-wave-b-shots.mjs gives the member's own plugin. So is the answer to `integration.spend_check`, for the
// toast after it.

import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { HUB, cmd, rows } from "./deliverables-seed.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "stripe-link-shots");
mkdirSync(out, { recursive: true });
const taken = [];
const missed = [];
const overflow = [];
const seedLog = [];
const MODES = (process.env.SHOTS_MODES ?? "ink,paper").split(",");
const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));

const idIn = (v, prefix) => J(v).match(new RegExp(`"(${prefix}_[0-9A-HJKMNP-TV-Z]{26})"`))?.[1] ?? null;
/** A command as the hub itself (its demo seat): what only the hub raises, a Link spend's ask. */
const hubCmd = (hub, name, args) => {
  let out;
  try {
    out = execFileSync(HUB, ["cmd", name, J(args), "--as-hub", "--data", hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 20_000 }).toString();
  } catch (e) {
    throw new Error(`${name} refused: ${`${e.stdout ?? ""}${e.stderr ?? ""}`.slice(0, 1500)}`);
  }
  const v = JSON.parse(out);
  if (v && v.ok === false) throw new Error(`${name} refused: ${out.slice(0, 1500)}`);
  return v;
};
const tryCmd = (hub, what, name, args, thread, asHub = false) => {
  try {
    const v = asHub ? hubCmd(hub, name, args) : cmd(hub, name, args, thread);
    seedLog.push(`${what}: ok`);
    return v;
  } catch (e) {
    seedLog.push(`${what}: ${String(e.message ?? e).slice(0, 400)}`);
    return null;
  }
};

/** The wallet the page is given for `integration.wallet_list`, by the seeded profiles' ids. */
function walletOf(personal, business) {
  return {
    profiles: [
      {
        profile_id: personal,
        slug: "personal",
        name: "Personal",
        account_label: "sam@northfield.example",
        auth_state: "ok",
        provider: "payments_insights",
        status: "ok",
        wallet_url: "https://app.link.com",
        payment_methods: [
          { id: "csmrpd_visa4242", kind: "card", brand: "visa", last4: "4242", exp_month: 4, exp_year: 2029, nickname: "Travel", is_default: true },
          { id: "csmrpd_mc4444", kind: "card", brand: "mastercard", last4: "4444", exp_month: 11, exp_year: 2027, is_default: false },
          { id: "csmrpd_chase6789", kind: "bank_account", bank_name: "Chase", last4: "6789", account_type: "checking", nickname: "Household", is_default: false },
          { id: "csmrpd_balance", kind: "link_balance", balance_amount: 12840, balance_currency: "usd", is_default: false },
        ],
      },
      {
        profile_id: business,
        slug: "business",
        name: "Business",
        account_label: "ops@northfield.example",
        auth_state: "ok",
        provider: "payments",
        status: "ok",
        wallet_url: "https://app.link.com",
        payment_methods: [
          { id: "csmrpd_amex0005", kind: "card", brand: "amex", last4: "0005", exp_month: 2, exp_year: 2028, nickname: "Ops", is_default: false },
          // A bank account as the default: its chip says Default method, never Default card.
          { id: "csmrpd_svb1116", kind: "bank_account", bank_name: "First Harbor Bank", last4: "1116", account_type: "savings", is_default: true },
        ],
      },
    ],
  };
}

/** The sync worker's answer to `integration.wallet_list`, stood in (a profile asked for alone: that one), and to a spend's check
 *  while `__checkSays` names where Link has it. */
const WALLET_STUB = (wallet) => `(() => {
  const wallet = ${J(wallet)};
  const reqs = new Map();
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    constructor(...a) {
      super(...a);
      this.addEventListener("message", (ev) => {
        try {
          const d = ev.data;
          if (!d || d.op !== "reply" || !reqs.has(d.req)) return;
          const args = reqs.get(d.req);
          reqs.delete(d.req);
          delete d.failed;
          const now = globalThis.__walletFault ? { profiles: wallet.profiles.map((p) => (p.slug === "business" ? { ...p, status: "expired", auth_state: "expired" } : p)) } : wallet;
          d.value = args && args.profile_id ? { profiles: now.profiles.filter((p) => p.profile_id === args.profile_id) } : now;
        } catch {}
      });
    }
    postMessage(m, ...rest) {
      try {
        if (m && m.op === "get" && m.ask && m.ask.what === "read" && m.ask.name === "integration.wallet_list") reqs.set(m.req, m.ask.args || {});
      } catch {}
      if (m?.op === "cmd" && m.name === "integration.spend_check" && globalThis.__checkSays) {
        const output = { kind: "integration_spend_checked", approval_status: globalThis.__checkSays, settled: false };
        return void setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data: { op: "answer", answer: { id: m.id, ok: true, rev: 0, output } } })), 50);
      }
      return super.postMessage(m, ...rest);
    }
  };
})();`;

/** The spends answered with a no: payee, what for, minor units, request, its picture's name, and how Link says it ended. */
const ENDED = [
  ["Meadow Florist", "Table flowers", 9500, "lsrq_7Ww9Example", "5-inbox-spend-answered-denied", "denied"],
  ["City Couriers", "Same-day delivery", 3200, "lsrq_8Xx1Example", "5-inbox-spend-answered-cancelled", "canceled"],
  ["Northside Audio", "Two microphones", 18000, "lsrq_9Yy2Example", "5-inbox-spend-answered-expired", "expired"],
];

/** Answered, in the thread it was asked in: its payee and its request. The hub raises a payment alone, and an ask with every
 *  part answered leaves its thread, so this one has a question beside the payment that is still open. */
const IN_THREAD = ["Riverside Florist", "lsrq_0Zz3Example"];

/** The held ask's title: seeded, opened and looked for in the list by it. */
const HELD_TITLE = "Pay 86.00 USD to Lakeside Print";

/** The title of one held for other terms, that Link is back at the asked ones of. */
const CHANGED_BACK_TITLE = "Pay 45.00 USD to Mill Road Bakery";

/** The title of one Link let through that is not paid yet, its approval's time past. */
const ON_ITS_WAY_TITLE = "Pay 72.00 USD to Kiln Street Ceramics";

/** What the hub says on a spend ask, in its own words (`stripe_link.rs`), so the pictures are of them: its Why, why a yes is
 *  held, and why one it denied is not over. */
const [WHY, HELD, NOT_CANCELLED, CHANGED, CHANGED_BACK, UNCONFIRMED, WHAT_TO_DO] = (() => {
  const rs = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../../../crates/hub/src/integrations/stripe_link.rs"), "utf8");
  const proto = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../../../crates/proto/src/ask.rs"), "utf8");
  const said = (name) => new RegExp(`const ${name}: &str = "([^"]+)";`).exec(name.startsWith("SPEND_") ? proto : rs)?.[1] ?? `no ${name}`;
  return [
    /"context": "([^"]+)",/.exec(rs)?.[1] ?? "no context",
    { kind: said("CURRENCY_UNREADABLE"), display_message: said("UNREADABLE_SAID"), resolution: said("UNREADABLE_RESOLUTION") },
    // Approved for another sum than was asked for, so its notice and its card say for what.
    { kind: said("SPEND_NOT_CANCELLED"), display_message: `${said("SPEND_APPROVED_SAID")}165.00 USD. ${said("NOT_CANCELLED_SAID")}` },
    { kind: said("TERMS_CHANGED"), display_message: `${said("SPEND_APPROVED_SAID")}270.00 USD. ${said("UNREADABLE_SAID")}`, resolution: said("UNREADABLE_RESOLUTION") },
    { kind: said("TERMS_CHANGED"), display_message: said("UNREADABLE_SAID"), resolution: said("UNREADABLE_RESOLUTION") },
    said("SPEND_CANCEL_UNCONFIRMED"),
    said("UNREADABLE_SAID"),
  ];
})();

/** Denied, and Link has not said it cancelled them: payee, what for, minor units, request, its picture's name, and the step
 *  its yes was held with before the no (none: it only waited). One is denied in words (`IN_WORDS`), as a reply on a
 *  channel is. */
const IN_WORDS = { lsrq_5Ef8Example: "Use the other card" };
const UNSURE = [
  ["Canal Street Coffee", "Coffee for the crew", 5200, "lsrq_5Ef8Example", "5-inbox-spend-unconfirmed-words", null],
  ["Fernhill Stationery", "Two hundred flyers", 6400, "lsrq_1Ab4Example", "5-inbox-spend-unconfirmed-waited", null],
  ["Orchard Lighting", "Stage lights, two days", 21000, "lsrq_2Bc5Example", "5-inbox-spend-unconfirmed-approved", CHANGED],
];

/** The same two, in the thread they were asked in: each beside a question still open, as `IN_THREAD` is. */
const UNSURE_IN_THREAD = [
  ["Harbor Couriers", "Two crates, same day", 3800, "lsrq_3Cd6Example", "5-thread-spend-unconfirmed-waited", null],
  ["Bayside Print", "Booth banner", 21000, "lsrq_4De7Example", "5-thread-spend-unconfirmed-approved", CHANGED],
];

/** What the hub says after the no of the step a yes was held with (`stripe_link.rs` `unconfirmed`): what Link approved, and
 *  nothing of what to do of a payment they still wanted. */
const unsureStep = (held) => {
  const { display_message, ...step } = held ?? { kind: UNCONFIRMED };
  const words = (display_message ?? "").replace(WHAT_TO_DO, "").trim();
  return { ...step, ...(words ? { display_message: words } : {}), resolution: UNCONFIRMED };
};

/** Seeds the record as a member makes it, and its spend asks as the hub raises them from an agent's call. */
function seed(app) {
  const hub = app.hub;
  const nodes = rows(hub, "node").filter((n) => !n.revoked && !n.sandbox);
  const studio = nodes.find((n) => /studio/i.test(String(n.name))) ?? nodes[0];
  const project = app.world.projects[0];
  tryCmd(hub, "connect stripe-link", "integration.connect", { integration_id: "stripe-link", default_node: studio?.id });
  tryCmd(hub, "profile Personal", "integration.profile_add", { integration_id: "stripe-link", name: "Personal", account_label: "sam@northfield.example", capability_tier: "standard", provider: "payments_insights" });
  tryCmd(hub, "profile Business", "integration.profile_add", { integration_id: "stripe-link", name: "Business", account_label: "ops@northfield.example", capability_tier: "standard", provider: "payments" });
  const signed = signInSeeded(HUB, hub);
  seedLog.push(`signed in: ${signed.refused.length ? J(signed.refused) : "ok"}`);
  const profiles = rows(hub, "integration_profile").filter((p) => p.integration_id === "stripe-link");
  const personal = profiles.find((p) => p.name === "Personal")?.id ?? "ipr_personal";
  const business = profiles.find((p) => p.name === "Business")?.id ?? "ipr_business";
  if (project) {
    tryCmd(hub, "project access", "integration.set_access", { place: { kind: "project", project }, integration_id: "stripe-link", all_profiles: false, max_capability_tier: "standard", profiles: [{ profile: business, max_capability_tier: "standard" }, { profile: personal, max_capability_tier: "standard" }] });
  }
  tryCmd(hub, "home access", "integration.set_access", { place: { kind: "home" }, integration_id: "stripe-link", all_profiles: true, max_capability_tier: "standard", profiles: [] });
  // A thread that pays, and the asks the hub raises from its spend requests.
  const thread = idIn(tryCmd(hub, "thread", "thread.create", { project: project ?? null, title: "Book Build Week tickets" }), "thr");
  const asks = {};
  if (thread) {
    const base = { kind: "spend", currency: "usd", how_often: "once", integration_id: "stripe-link", profile: "Personal", profile_id: personal, payment_method: "Visa •••• 4242" };
    // Denied here, and then what became of each at Link, as the hub writes it after the no. The hub takes a no to Link itself, and
    // Link is not on this machine: only once it has said so is the rest written, so its own word never comes last.
    const deny = (ask, request, approval_status, next_action) => {
      tryCmd(hub, `deny ${request}`, "ask.answer", { ask, part: "spend", value: IN_WORDS[request] ? { kind: "text", text: IN_WORDS[request] } : { kind: "no" }, through: "the app" });
      const until = Date.now() + 30_000;
      const heard = () => rows(hub, "ask").find((a) => a.id === ask)?.parts.some((p) => p.spec.next_action?.resolution === UNCONFIRMED);
      while (!heard()) {
        if (Date.now() > until) throw new Error(`${request}: the hub never said that Link did not confirm its cancel`);
        Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 200);
      }
      if (approval_status) tryCmd(hub, `${request} ${approval_status}`, "hub.ask_spend_status", { ask, spend_request_id: request, approval_status, ...(next_action ? { next_action } : {}) }, null, true);
    };
    // First, so the Inbox lists it last: only its card in the thread is pictured.
    tryCmd(hub, "ask answered in its thread", "ask.raise", {
      thread,
      title: `Pay 64.00 USD to ${IN_THREAD[0]}`,
      context: WHY,
      parts: [
        { ...base, id: "spend", vendor: IN_THREAD[0], item: "Flowers for the booth", amount: 6400, approval_url: `https://app.link.com/spend-requests/${IN_THREAD[1]}`, spend_request_id: IN_THREAD[1], approval_status: "pending_approval" },
        { id: "when", kind: "text", question: "Which morning should they arrive?" },
      ],
    }, thread, true);
    const inThread = rows(hub, "ask").find((a) => a.title.endsWith(` to ${IN_THREAD[0]}`))?.id;
    if (inThread) deny(inThread, IN_THREAD[1], "denied");
    for (const [vendor, item, amount, request, , held] of UNSURE_IN_THREAD) {
      tryCmd(hub, `ask ${vendor}`, "ask.raise", {
        thread,
        title: `Pay ${(amount / 100).toFixed(2)} USD to ${vendor}`,
        context: WHY,
        parts: [
          { ...base, id: "spend", vendor, item, amount, approval_url: `https://app.link.com/spend-requests/${request}`, spend_request_id: request, approval_status: held ? "requires_action" : "pending_approval", ...(held ? { next_action: held } : {}) },
          { id: "when", kind: "text", question: "Which morning should they arrive?" },
        ],
      }, thread, true);
    }
    // Next to last there too, so the list's own picture stays as it was.
    tryCmd(hub, "ask changed back", "ask.raise", {
      thread,
      title: CHANGED_BACK_TITLE,
      context: WHY,
      parts: [{ ...base, vendor: "Mill Road Bakery", item: "Breakfast for the crew", amount: 4500, approval_url: "https://app.link.com/spend-requests/lsrq_2Bb5Example", spend_request_id: "lsrq_2Bb5Example", expires_at: Date.now() + 16 * 60_000, approval_status: "requires_action", next_action: CHANGED_BACK }],
    }, thread, true);
    tryCmd(hub, "ask on its way", "ask.raise", {
      thread,
      title: ON_ITS_WAY_TITLE,
      context: WHY,
      parts: [{ ...base, vendor: "Kiln Street Ceramics", item: "Twelve cups", amount: 7200, approval_url: "https://app.link.com/spend-requests/lsrq_5Gh9Example", spend_request_id: "lsrq_5Gh9Example", expires_at: Date.now() - 60_000, approval_status: "submitted" }],
    }, thread, true);
    tryCmd(hub, "ask pending", "ask.raise", {
      thread,
      title: "Pay 480.00 USD to Example Events",
      context: WHY,
      parts: [{ ...base, vendor: "Example Events", item: "Two Build Week tickets", amount: 48000, approval_url: "https://app.link.com/spend-requests/lsrq_1NqP7Example", spend_request_id: "lsrq_1NqP7Example", expires_at: Date.now() + 14 * 60_000, approval_status: "pending_approval" }],
    }, thread, true);
    tryCmd(hub, "ask step-up", "ask.raise", {
      thread,
      title: "Pay 612.40 USD to Harbor Hotels",
      context: "Three nights near the venue, refundable until a week before.",
      parts: [
        {
          ...base,
          vendor: "Harbor Hotels",
          item: "Three nights, refundable",
          amount: 61240,
          approval_url: "https://app.link.com/spend-requests/lsrq_2Hh9Example",
          spend_request_id: "lsrq_2Hh9Example",
          expires_at: Date.now() + 9 * 60_000,
          approval_status: "requires_action",
          next_action: { kind: "redirect_to_url", resolution: "auto_resume_after_completion", display_message: "Harbor Hotels' bank asks you to confirm this payment.", action_url: "https://app.link.com/spend-requests/lsrq_2Hh9Example/verify" },
        },
      ],
    }, thread, true);
    tryCmd(hub, "ask identity step-up", "ask.raise", {
      thread,
      title: "Pay 1250.00 USD to Northwind Rentals",
      context: "A van for the booth, the week of Build Week.",
      parts: [
        {
          ...base,
          vendor: "Northwind Rentals",
          item: "Cargo van, one week",
          amount: 125000,
          approval_url: "https://app.link.com/spend-requests/lsrq_3Ss5Example",
          spend_request_id: "lsrq_3Ss5Example",
          expires_at: Date.now() + 22 * 60_000,
          approval_status: "requires_action",
          next_action: { kind: "ssn_verification", resolution: "create_new_spend_request_after_completion", display_message: "Link needs to confirm your identity before a payment this large.", action_url: "https://app.link.com/verify/identity" },
        },
      ],
    }, thread, true);
    tryCmd(hub, "ask held", "ask.raise", {
      thread,
      title: HELD_TITLE,
      context: WHY,
      parts: [{ ...base, vendor: "Lakeside Print", item: "Forty badges", amount: 8600, approval_url: "https://app.link.com/spend-requests/lsrq_4Tt6Example", spend_request_id: "lsrq_4Tt6Example", expires_at: Date.now() + 18 * 60_000, approval_status: "requires_action", next_action: HELD }],
    }, thread, true);
    tryCmd(hub, "ask denied", "ask.raise", {
      thread,
      title: "Pay 140.00 USD to Corner Catering",
      context: WHY,
      parts: [{ ...base, id: "spend", vendor: "Corner Catering", item: "Lunch for ten", amount: 14000, approval_url: "https://app.link.com/spend-requests/lsrq_5Uu7Example", spend_request_id: "lsrq_5Uu7Example", approval_status: "pending_approval" }],
    }, thread, true);
    // Answered, whichever way it went.
    for (const [vendor, item, amount, request, , held] of [...ENDED.map((e) => e.slice(0, 5)), ...UNSURE]) {
      tryCmd(hub, `ask ${vendor}`, "ask.raise", {
        thread,
        title: `Pay ${(amount / 100).toFixed(2)} USD to ${vendor}`,
        context: WHY,
        parts: [{ ...base, id: "spend", vendor, item, amount, approval_url: `https://app.link.com/spend-requests/${request}`, spend_request_id: request, approval_status: held ? "requires_action" : "pending_approval", ...(held ? { next_action: held } : {}) }],
      }, thread, true);
    }
    tryCmd(hub, "ask changed", "ask.raise", {
      thread,
      title: "Pay 210.00 USD to Quayside Signs",
      context: WHY,
      parts: [{ ...base, vendor: "Quayside Signs", item: "Two booth signs", amount: 21000, approval_url: "https://app.link.com/spend-requests/lsrq_6Vv8Example", spend_request_id: "lsrq_6Vv8Example", expires_at: Date.now() + 16 * 60_000, approval_status: "requires_action", next_action: CHANGED }],
    }, thread, true);
    for (const a of rows(hub, "ask")) {
      if (a.title === "Pay 210.00 USD to Quayside Signs") asks.changed = a.id;
      if (a.title === CHANGED_BACK_TITLE) asks.changedBack = a.id;
      if (a.title === ON_ITS_WAY_TITLE) asks.onItsWay = a.id;
      if (a.title === HELD_TITLE) asks.held = a.id;
      if (a.title === "Pay 480.00 USD to Example Events") asks.pending = a.id;
      if (a.title === "Pay 140.00 USD to Corner Catering") asks.denied = a.id;
      if (a.title === "Pay 612.40 USD to Harbor Hotels") asks.stepUp = a.id;
      if (a.title === "Pay 1250.00 USD to Northwind Rentals") asks.identity = a.id;
    }
    if (asks.denied) deny(asks.denied, "lsrq_5Uu7Example", "requires_action", NOT_CANCELLED);
    asks.ended = ENDED.map(([vendor, , , request, name, status]) => {
      const id = rows(hub, "ask").find((a) => a.title.endsWith(` to ${vendor}`))?.id;
      if (id) deny(id, request, status);
      return [name, id];
    });
    for (const [vendor, , , request, name, held] of [...UNSURE_IN_THREAD, ...UNSURE]) {
      const id = rows(hub, "ask").find((a) => a.title.endsWith(` to ${vendor}`))?.id;
      if (id) deny(id, request, held ? "requires_action" : "pending_approval", unsureStep(held));
      if (name.startsWith("5-thread")) continue;
      asks.ended.push([name, id]);
      if (held) asks.unsureNotice = rows(hub, "notice").find((n) => n.key === `spend-cancel-unconfirmed:${id}`)?.id;
    }
    asks.notice = rows(hub, "notice").find((n) => n.key === `spend-not-cancelled:${asks.denied}`)?.id;
  }
  return { studio, project, personal, business, thread, threadProject: project ?? null, asks };
}

const go = (app, screen, project = null) => app.run(`__pill.go({ project: ${J(project)}, screen: ${J(screen)} })`);
const settings = (app, ...path) => go(app, { kind: "settings-page", area: "integrations", ...(path.length ? { path } : {}) });
const PAGE = `!!document.querySelector('.us-page #us-t')?.textContent`;
const SHEET = `!!document.querySelector('.u-sheet')`;
const press = (app, scope, words) =>
  app.run(`(() => { const b = [...document.querySelectorAll(${J(`${scope} button`)})].filter((b) => b.getClientRects().length && !b.disabled).find((b) => b.textContent.trim() === ${J(words)} || b.getAttribute('aria-label') === ${J(words)}); if (!b) return false; b.scrollIntoView({ block: 'center' }); b.click(); return true; })()`);
const into = (app, selector) => app.run(`(() => { const e = document.querySelector(${J(selector)}); e?.scrollIntoView({ block: 'start' }); return !!e; })()`);
const closeSheets = async (app) => {
  await app.run(`(() => { for (const b of document.querySelectorAll('.u-sheet .u-sheet-x')) b.click(); return true; })()`);
  await app.until(`!document.querySelector('.u-sheet')`, 5000).catch(() => {});
};

/** What is wider than the view, or than its wallet row or sheet: the page itself, a row's part, a sheet's content. */
const OVERFLOW = `(() => {
  const out = [];
  const de = document.documentElement;
  if (de.scrollWidth > innerWidth + 1) out.push('page ' + de.scrollWidth + '>' + innerWidth);
  for (const r of document.querySelectorAll('.slink-pm-r, .slink-acct, .u-sheet')) {
    if (!r.getClientRects().length) continue;
    const b = r.getBoundingClientRect();
    if (b.right > innerWidth + 1 || b.left < -1) out.push((r.className.split(' ')[0] || r.tagName) + ' off-view');
    if (r.matches('.slink-pm-r')) for (const c of r.children) {
      if (!c.getClientRects().length) continue;
      const cb = c.getBoundingClientRect();
      if (cb.right > b.right + 1 || cb.left < b.left - 1) out.push((c.className.split(' ')[0] || c.tagName) + ' past its row');
    }
  }
  return out;
})()`;

const ONLY = process.env.SHOTS_ONLY ? new Set(process.env.SHOTS_ONLY.split(",").map((n) => n.trim()).filter(Boolean)) : null;
const WEBP = Number(process.env.SHOTS_WEBP) || 0;

async function shot(app, name, ready, tag) {
  if (ONLY && !ONLY.has(`${name}-${tag}`)) return;
  try {
    if (ready) await app.until(ready, 15_000);
    await wait(500);
    const over = await app.run(OVERFLOW).catch(() => []);
    if (Array.isArray(over) && over.length) overflow.push(`${name}-${tag}: ${over.join(", ")}`);
    const file = join(out, `${name}-${tag}.${WEBP ? "webp" : "png"}`);
    if (WEBP) {
      const g = await app.send("Page.captureScreenshot", { format: "webp", quality: Math.min(100, Math.max(1, WEBP)) });
      writeFileSync(file, Buffer.from(g.data, "base64"));
    } else await app.shot(file);
    taken.push(file);
  } catch (e) {
    missed.push(`${name}-${tag}: ${String(e.message ?? e).slice(0, 200)}`);
  }
}

async function walk(app, tag, w) {
  const W = `section[data-sec-name="Wallet"]`;
  const wallet = `!!document.querySelector('${W} .slink-pm-r')`;
  // 1. The integration's page: the wallets (no Card routing section).
  await settings(app, "stripe-link");
  await shot(app, "1-detail-wallet", `${PAGE} && ${wallet}`, tag);
  // Business: a bank account its default method. Its row (First Harbor Bank) scrolled to the middle of the view, at
  // every width, and the picture taken only once that row and its Default method chip are both on screen.
  const bank = `[...document.querySelectorAll('${W} .slink-pm-r[data-kind="bank_account"]')].find((r) => r.textContent.includes('First Harbor Bank'))`;
  const bankShown = `(() => { const r = ${bank}; const c = r?.querySelector('.slink-default'); if (!r || !c || !c.getClientRects().length) return false; const a = r.getBoundingClientRect(), b = c.getBoundingClientRect(); return a.top >= 0 && a.bottom <= innerHeight && b.top >= 0 && b.bottom <= innerHeight; })()`;
  await app.run(`(() => { const r = ${bank}; r?.scrollIntoView({ block: 'center' }); return !!r; })()`);
  await wait(400);
  await app.run(`(() => { const r = ${bank}; r?.scrollIntoView({ block: 'center' }); return !!r; })()`);
  await shot(app, "1-detail-wallet-bank-default", bankShown, tag);
  if (await app.run(`!!document.querySelector('section[data-sec-name="Card routing"], .slink-rt, .slink-pm-routes')`)) missed.push(`1-detail-${tag}: card routing is still drawn`);
  // Business signed out: its chip is a fault's.
  await app.run(`(globalThis.__walletFault = true)`);
  if (await press(app, W, "Refresh wallet")) {
    // Scrolled to: a phone's wallet is taller than its view.
    const fault = `document.querySelector('${W} .slink-fault')`;
    await app.until(`!!${fault}`, 15_000).catch(() => {});
    await app.run(`(() => { const c = ${fault}; c?.scrollIntoView({ block: 'center' }); return !!c; })()`);
    await shot(app, "1-detail-wallet-fault", `(() => { const r = ${fault}?.getBoundingClientRect(); return !!r && r.height > 0 && r.top >= 0 && r.bottom <= innerHeight; })()`, tag);
  }
  else missed.push(`1-detail-wallet-fault-${tag}: no Refresh wallet`);
  await app.run(`(globalThis.__walletFault = false, true)`);
  await press(app, W, "Refresh wallet");
  await app.until(`!document.querySelector('${W} .slink-fault') && ${wallet}`, 10_000).catch(() => {});
  // Rename open on the first card.
  await into(app, W);
  if (await press(app, W, "Rename Visa •••• 4242")) await shot(app, "1-detail-rename", `!!document.querySelector('.slink-nick-in')`, tag);
  else missed.push(`1-detail-rename-${tag}: no Rename`);

  // 2. A Link account's own page.
  await settings(app, "stripe-link", "personal");
  await shot(app, "2-profile-wallet", `${PAGE} && ${wallet}`, tag);

  // 3. A project's Access sheet: its accounts and their levels, and no default account or card.
  await settings(app, "stripe-link");
  await app.until(PAGE, 10_000).catch(() => {});
  const opened = await app.run(`(() => { const s = document.querySelector('section[data-sec-name="Access"]'); const b = s?.querySelector('button.us-row, .us-row-go'); if (!b) return false; b.scrollIntoView({ block: 'center' }); b.click(); return true; })()`);
  if (opened) {
    await app.until(SHEET, 10_000).catch(() => {});
    await shot(app, "3-access-sheet", `${SHEET} && document.querySelector('.u-sheet').textContent.includes('Personal')`, tag);
    if (await app.run(`!!document.querySelector('.u-sheet') && /Default Link account|Default card|Pays with/.test(document.querySelector('.u-sheet').textContent)`)) missed.push(`3-access-sheet-${tag}: a default account or card is still drawn`);
    await closeSheets(app);
  } else missed.push(`3-access-sheet-${tag}: no Access row to press`);

  // 4. The sign-in sheet for another Link account: the scope switches.
  await settings(app, "stripe-link");
  await app.until(wallet, 10_000).catch(() => {});
  if (await press(app, W, "Add another Link account")) {
    await shot(app, "4-setup-scope-payments", `${SHEET} && document.querySelector('.u-sheet').textContent.includes('Financial insights')`, tag);
    await app.run(`(() => { const t = [...document.querySelectorAll('.u-sheet .u-toggle')].find((l) => l.textContent.includes('Financial insights')); t?.click(); return !!t; })()`);
    await shot(app, "4-setup-scope-both", SHEET, tag);
    await closeSheets(app);
  } else missed.push(`4-setup-scope-${tag}: no Add another Link account`);

  // 5. Inbox: the spend asks on their own pages, then the thread's cards.
  for (const [name, id] of [["5-inbox-spend-pending", w.asks.pending], ["5-inbox-spend-step-up", w.asks.stepUp], ["5-inbox-spend-identity", w.asks.identity], ["5-inbox-spend-held", w.asks.held], ["5-inbox-spend-denied", w.asks.denied], ["5-inbox-spend-changed", w.asks.changed], ["5-inbox-spend-changed-back", w.asks.changedBack], ["5-inbox-spend-submitted", w.asks.onItsWay], ...(w.asks.ended ?? [])]) {
    if (!id) {
      missed.push(`${name}-${tag}: the ask was not raised`);
      continue;
    }
    await app.run(`(location.hash = ${J(`#/inbox/${id}`)}, true)`);
    await shot(app, name, `!!document.querySelector('.main.akv .spa')`, tag);
  }
  // One of those not confirmed, cancelled again.
  const waited = w.asks.ended?.find(([name]) => name === "5-inbox-spend-unconfirmed-waited")?.[1];
  await app.run(`(location.hash = ${J(`#/inbox/${waited}`)}, true)`);
  await app.until(`document.querySelector('.main.akv .spa')?.dataset.requestId === 'lsrq_1Ab4Example'`, 15_000).catch(() => {});
  if (await press(app, ".main.akv .spa", "Cancel again")) await shot(app, "5-inbox-cancel-again-toast", `[...document.querySelectorAll('.u-toast-card')].some((t) => t.getClientRects().length && t.textContent.includes('Not confirmed yet'))`, tag);
  else missed.push(`5-inbox-cancel-again-toast-${tag}: no Cancel again to press`);
  await app.until(`!document.querySelector('.u-toast-card')`, 15_000).catch(() => {});
  // What a check of the one on its way says in passing.
  if (w.asks.onItsWay) {
    await app.run(`(location.hash = ${J(`#/inbox/${w.asks.onItsWay}`)}, globalThis.__checkSays = "submitted", true)`);
    await app.until(`!!document.querySelector('.main.akv .spa[data-status="submitted"]')`, 15_000).catch(() => {});
    if (await press(app, ".main.akv .spa", "Check status")) await shot(app, "5-inbox-spend-check-toast", `[...document.querySelectorAll('.u-toast-card')].some((t) => t.textContent.includes('Payment submitted'))`, tag);
    else missed.push(`5-inbox-spend-check-toast-${tag}: no Check status`);
    await app.run(`(globalThis.__checkSays = null, true)`);
    await app.until(`!document.querySelector('.u-toast-card')`, 20_000).catch(() => {});
  }
  // In Chinese, on a phone: the one on its way, and the one held in a currency that could not be read.
  if (tag.startsWith("phone")) {
    for (const [locale, lang] of [["zh-CN", "zh-Hans"], ["zh-TW", "zh-Hant"], ["en", "en"]]) {
      // Changed as a member changes it, on another page: an ask already open keeps its "Why" in the language it opened in.
      await app.run(`(location.hash = "#/", true)`);
      await app.until(`!document.querySelector('.main.akv')`, 10_000).catch(() => {});
      cmd(app.hub, "member.set_ui_prefs", { locale });
      try {
        await app.until(`document.documentElement.lang === ${J(lang)}`, 15_000);
      } catch {
        missed.push(`5-inbox-spend-${locale}-${tag}: the page is not in it`);
        continue;
      }
      if (locale === "en") break;
      for (const [name, id] of [["submitted", w.asks.onItsWay], ["held", w.asks.held]]) {
        await app.run(`(location.hash = ${J(`#/inbox/${id}`)}, true)`);
        await shot(app, `5-inbox-spend-${name}-${locale}`, `!!document.querySelector('.main.akv .spa[data-status="${name === "held" ? "requires_action" : "submitted"}"]')`, tag);
      }
    }
  }
  await go(app, { kind: "needs" });
  // The held ask's row is what this picture is for: its group is opened where it starts folded (a tablet), and the picture
  // is taken only once the row's title, and its "Check in Link" where a row draws its answer, are on screen.
  const list = `document.querySelector('.main.akn')`;
  await app.until(`!!${list}`, 15_000).catch(() => {});
  await app.run(`(() => { const b = [...(${list}?.querySelectorAll('button[aria-expanded="false"]') ?? [])].find((b) => b.textContent.trim().startsWith('Non-blocking')); b?.click(); return !!b; })()`);
  const onScreen = (words) => `[...(${list}?.querySelectorAll('*') ?? [])].some((e) => { if (e.children.length || e.textContent.trim() !== ${J(words)}) return false; const r = e.getBoundingClientRect(); return r.height > 0 && r.top >= 0 && r.bottom <= innerHeight; })`;
  await shot(app, "5-inbox-list", [HELD_TITLE, ...(tag.startsWith("desktop") ? [] : ["Check in Link"])].map(onScreen).join(" && "), tag);
  // And the row of the one on its way, further down: past the first five a group shows, so the group is shown whole.
  await app.run(`(() => { const e = [...(${list}?.querySelectorAll('button.lk.sa.num') ?? [])].find((e) => /^Show \\d+/.test(e.textContent.trim())); e?.click(); return !!e; })()`);
  await app.until(`[...(${list}?.querySelectorAll('*') ?? [])].some((e) => !e.children.length && e.textContent.trim() === ${J(ON_ITS_WAY_TITLE)})`, 10_000).catch(() => {});
  await app.run(`(() => { const e = [...(${list}?.querySelectorAll('*') ?? [])].find((e) => !e.children.length && e.textContent.trim() === ${J(ON_ITS_WAY_TITLE)}); e?.scrollIntoView({ block: 'center' }); return !!e; })()`);
  await shot(app, "5-inbox-list-submitted", [ON_ITS_WAY_TITLE, ...(tag.startsWith("desktop") ? [] : ["Payment submitted"])].map(onScreen).join(" && "), tag);
  // The notice of the denied one, in the list (a phone's Notices tab) and open.
  if (w.asks.notice) {
    const row = `document.querySelector('.main.akn [data-notice-id="${w.asks.notice}"]')`;
    if (tag.startsWith("phone")) await app.run(`(() => { const t = [...document.querySelectorAll('.main.akn [role="tab"]')].find((b) => b.textContent.includes('Notices')); t?.click(); return !!t; })()`);
    await app.until(`!!${row}`, 15_000).catch(() => {});
    await app.run(`(() => { const r = ${row}; r?.scrollIntoView({ block: 'center' }); return !!r; })()`);
    await shot(app, "6-inbox-notice", `(() => { const r = ${row}?.getBoundingClientRect(); return !!r && r.height > 0 && r.top >= 0 && r.bottom <= innerHeight; })()`, tag);
    // Its face, never its Dismiss: a phone's row has that one first.
    await app.run(`(${row}?.querySelector('button[data-notice]')?.click(), true)`);
    await shot(app, "6-notice-open", `[...document.querySelectorAll('.akn-actions a.btn.pri, .mbi-sheet a.u-btn.pri')].some((a) => a.getClientRects().length && a.textContent.includes('Open in Link'))`, tag);
    // A hub that offers the reply line (`asks_notices_ux_v2`): while one is written, Send is the one filled button.
    const line = `document.querySelector('.akn-bar .nc-line textarea, .mbi-sheet .nc-line textarea')`;
    if (await app.run(`!!${line}`)) {
      // A narrower phone's too: its actions share a row there, or go to two.
      if (tag.startsWith("phone")) {
        for (const width of [360, 320, 390]) {
          await app.send("Emulation.setDeviceMetricsOverride", { width, height: 844, deviceScaleFactor: 0, mobile: true });
          await app.until(`innerWidth === ${width}`, 5_000);
          if (width !== 390) await shot(app, `6-notice-open-${width}`, null, tag);
        }
      }
      await app.run(`(${line}.focus(), true)`);
      await app.send("Input.insertText", { text: "Ask the caterer for a refund." });
      await shot(app, "6-notice-reply", `!!document.querySelector('.nc-line .nc-go') && !document.querySelector('.akn-actions .pri, .mbi-sheet .u-sheet-f > .pri')`, tag);
      await app.run(`(() => { const f = ${line}; f.value = ''; f.dispatchEvent(new InputEvent('input', { bubbles: true })); f.blur(); return true; })()`);
    }
    await closeSheets(app);
  } else missed.push(`6-inbox-notice-${tag}: no notice was posted`);
  // The notice of the one Link had approved and has not said it cancelled, on its own page.
  if (w.asks.unsureNotice) {
    // Its row in the list first (a phone's Notices tab).
    await go(app, { kind: "needs" });
    const row = `document.querySelector('.main.akn [data-notice-id="${w.asks.unsureNotice}"]')`;
    if (tag.startsWith("phone")) {
      await app.until(`!!document.querySelector('.main.akn [role="tab"]')`, 15_000).catch(() => {});
      await app.run(`(() => { const t = [...document.querySelectorAll('.main.akn [role="tab"]')].find((b) => b.textContent.includes('Notices')); t?.click(); return !!t; })()`);
    }
    await app.until(`!!${row}`, 15_000).catch(() => {});
    await app.run(`(() => { const r = ${row}; r?.scrollIntoView({ block: 'center' }); return !!r; })()`);
    await shot(app, "6-inbox-notice-unconfirmed", `(() => { const r = ${row}?.getBoundingClientRect(); return !!r && r.height > 0 && r.top >= 0 && r.bottom <= innerHeight; })()`, tag);
    await app.run(`(location.hash = ${J(`#/inbox/notice/${w.asks.unsureNotice}`)}, true)`);
    await shot(app, "6-notice-unconfirmed", `[...document.querySelectorAll('.akn-focus, .mbi-sheet')].some((e) => e.getClientRects().length && e.textContent.includes('Cancellation not confirmed in Link'))`, tag);
    if (tag.startsWith("phone")) {
      for (const width of [360, 390]) {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height: 844, deviceScaleFactor: 0, mobile: true });
        await app.until(`innerWidth === ${width}`, 5_000);
        if (width !== 390) await shot(app, `6-notice-unconfirmed-${width}`, null, tag);
      }
    }
    await closeSheets(app);
  } else missed.push(`6-notice-unconfirmed-${tag}: no notice was posted`);
  // What is left of those denied, in Inbox History: once answered they are listed nowhere else.
  await app.run(`(location.hash = '#/inbox/history', true)`);
  const past = `[...document.querySelectorAll('.ih-row')].find((r) => r.textContent.includes('Fernhill Stationery'))`;
  await app.until(`!!${past}`, 15_000).catch(() => {});
  await app.run(`(() => { const r = ${past}; r?.scrollIntoView({ block: 'center' }); return !!r; })()`);
  await shot(app, "7-history-unconfirmed", `(() => { const e = ${past}, r = e?.getBoundingClientRect(); return !!r && r.height > 0 && r.top >= 0 && r.bottom <= innerHeight && e.textContent.includes('Cancellation not confirmed'); })()`, tag);
  if (w.thread) {
    await go(app, { kind: "thread", id: w.thread }, w.threadProject);
    // Each picture waits for its card to be there and still: across the middle of the view, or whole in the thread's own
    // where that shows so much of it that a card near an end cannot come to the middle (a tablet). A wheel first: a thread
    // lets go of its end for the reader's own input alone (follow.ts), and puts any other scroll back while it opens.
    const card = async (name, selector) => {
      await app.until(`!!document.querySelector(${J(selector)})`, 15_000).catch(() => {});
      for (let i = 0; i < 3; i++) {
        await app.run(`(() => { const c = document.querySelector(${J(selector)}); c?.closest('.msgs')?.dispatchEvent(new WheelEvent('wheel', { deltaY: -300, bubbles: true })); c?.scrollIntoView({ block: 'center' }); return !!c; })()`);
        await wait(300);
      }
      await shot(app, name, `(() => { const e = document.querySelector(${J(selector)}); const r = e?.getBoundingClientRect(); if (!r?.height) return false; if (r.top < innerHeight / 2 && r.bottom > innerHeight / 2) return true; const c = e.closest('.spa').getBoundingClientRect(), v = e.closest('.msgs')?.getBoundingClientRect(); return !!v && c.top >= v.top && c.bottom <= v.bottom; })()`, tag);
    };
    await card("5-thread-spend-pending", '.spa[data-request-id="lsrq_1NqP7Example"]');
    await card("5-thread-spend-submitted", '.spa[data-request-id="lsrq_5Gh9Example"]');
    if (tag.startsWith("phone")) {
      for (const width of [360, 390]) {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height: 844, deviceScaleFactor: 0, mobile: true });
        await app.until(`innerWidth === ${width}`, 5_000);
        if (width !== 390) await card(`5-thread-spend-submitted-${width}`, '.spa[data-request-id="lsrq_5Gh9Example"]');
      }
    }
    await card("5-thread-spend-held", '.spa[data-request-id="lsrq_4Tt6Example"]');
    for (const [, , , request, name] of UNSURE_IN_THREAD) await card(name, `.spa[data-request-id="${request}"] .spa-step`);
    await card("5-thread-spend-answered", `.spa[data-request-id="${IN_THREAD[1]}"][data-status="denied"]`);
  }
}

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, plugins: true, ...(process.env.SHOTS_DIST ? { dist: process.env.SHOTS_DIST } : {}) });
  try {
    const seeded = seed(app);
    console.log(`seed (${view}):\n  ${seedLog.splice(0).join("\n  ")}`);
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: WALLET_STUB(walletOf(seeded.personal, seeded.business)) });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES) {
      await app.send("Page.navigate", { url: "about:blank" });
      await wait(300);
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      await wait(400);
      await walk(app, `${view}-${mode === "ink" ? "dark" : "light"}`, seeded);
    }
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "manifest.json"), J({ taken: taken.map((f) => f.slice(out.length + 1)), missed, overflow }, null, 1));
console.log(`shots: ${taken.length} taken in ${out}`);
if (missed.length) console.log(`shots: not taken:\n  ${missed.join("\n  ")}`);
console.log(`shots: overflow: ${overflow.length}`);
if (overflow.length) {
  console.log(`  ${overflow.join("\n  ")}`);
  process.exitCode = 1;
}
