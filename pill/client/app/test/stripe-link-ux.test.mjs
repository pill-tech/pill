// First-Class Stripe Link UX (waves/active #21325), the screens' pure rules and their wiring: the sign-in's two scope
// switches (never both off), the wallet read from `integration.wallet_list` (never a card number, `•••• 4242`, MM/YY,
// Checking or Savings, `$12.34 USD`), no card routing (Settings gives access alone, ask_01MAEVZ66A72XBWT3GDZJCTFD4), a
// spend approved in Link (its facts, https alone, its status, its step-up and its clock), and that no yes in Pill ever
// approves one: the A key, a row's tick and the bar all leave it to Link. No page.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { AS_MARKUP, asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const PLUGINS = resolve(dirname(fileURLToPath(import.meta.url)), "../../../plugins/integrations");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"), {}, AS_MARKUP);
/** A file's source without its comments. */
const code = (rel) => source(rel).replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`\\])\/\/[^\n]*/g, "$1");

const L = await load("settings/integrations/stripeLink");
const S = { ...(await load("asks/spendApproval")), ...(await load("asks/spendStep")) };
const Q = await load("asks/quick");
const R = await load("asks/rowAnswer");

// ── Pillar 1: the manifest and the scope switches ───────────────────────────────────────────────────────────────

test("each Link way in polls in its own run: --interval 2 --max-attempts 150, streamed as --format jsonl", () => {
  const m = JSON.parse(readFileSync(resolve(PLUGINS, "stripe-link/pill-plugin.json"), "utf8"));
  const by = Object.fromEntries(m.auth.providers.map((p) => [p.id, p.login_args]));
  assert.deepEqual(by.payments, ["auth", "login", "--client-name", "Pill", "--no-financial-insights", "--interval", "2", "--max-attempts", "150", "--format", "jsonl"]);
  assert.deepEqual(by.payments_insights, ["auth", "login", "--client-name", "Pill", "--interval", "2", "--max-attempts", "150", "--format", "jsonl"]);
  assert.deepEqual(by.insights, ["auth", "login", "--client-name", "Pill", "--no-agentic-payments", "--interval", "2", "--max-attempts", "150", "--format", "jsonl"]);
  assert.deepEqual(m.runtime.output_redaction.presets, ["payment_card"], "card numbers still scrubbed on the machine");
  assert.equal(m.profiles.file_envs.LINK_AUTH_FILE, "link-cli/session.json", "each account keeps its own session");
});

test("the two switches stand for the three ways in, one to one, and never both go off", () => {
  assert.ok(L.isLinkScoped([{ id: "payments" }, { id: "payments_insights" }, { id: "insights" }]));
  assert.ok(!L.isLinkScoped([{ id: "payments" }, { id: "insights" }]));
  assert.ok(!L.isLinkScoped([{ id: "local" }, { id: "remote" }, { id: "x" }]));
  assert.deepEqual(L.scopesOf("payments"), { payments: true, insights: false });
  assert.deepEqual(L.scopesOf("payments_insights"), { payments: true, insights: true });
  assert.deepEqual(L.scopesOf("insights"), { payments: false, insights: true });
  assert.equal(L.wayOf(true, true), "payments_insights");
  assert.equal(L.wayOf(true, false), "payments");
  assert.equal(L.wayOf(false, true), "insights");
  assert.equal(L.wayOf(false, false), null);
  assert.equal(L.flipScope("payments", "insights", true), "payments_insights");
  assert.equal(L.flipScope("payments_insights", "payments", false), "insights");
  assert.equal(L.flipScope("payments", "payments", false), "payments", "the last one on stays on");
  assert.equal(L.flipScope("insights", "insights", false), "insights");
  assert.equal(L.canTurnOff("payments", "payments"), false);
  assert.equal(L.canTurnOff("payments_insights", "payments"), true);
  assert.deepEqual(L.scopeChips("payments_insights"), ["Agentic payments", "Financial insights"]);
});

test("the sign-in sheet draws Link's ways as the two switches, a phrase and Open in Link", () => {
  const sheet = code("settings/integrations/SetupSheet.tsx");
  assert.match(sheet, /const linkScoped = isLinkScoped\(ways\);/);
  assert.match(sheet, /<LinkScopes value=\{provider\(\)\} fixed=\{!!again\} onPick=\{choose\} \/>/);
  const wallet = code("settings/integrations/StripeLinkWallet.tsx");
  assert.match(wallet, /label="Agentic payments"/);
  assert.match(wallet, /label="Financial insights"/);
  const kinds = code("settings/integrations/SetupKinds.tsx");
  for (const w of ['"Open in Link"', '"Copy phrase"', '"Phrase copied"', "`Open ${who}`", '"Copy code"']) assert.ok(kinds.includes(w), w);
});

test("Link's sign-in says phrase on every line it draws, never code: the guidance, the wait, the label and the steps", () => {
  const kinds = code("settings/integrations/SetupKinds.tsx");
  const start = kinds.indexOf("function DeviceKind(");
  const device = kinds.slice(start, kinds.indexOf("\nfunction ", start + 1));
  assert.ok(start >= 0 && device.length > 0, "DeviceKind found");
  // Each Link line, as the sheet draws it with `link` true.
  for (const w of [
    "`Pill asks ${who} for a verification phrase, which you approve on its sign-in page.`",
    'const word = () => (link ? "phrase" : page ? "sign-in link" : "code");',
    'const does = () => (link ? "approve" : page ? "open" : filled() ? "confirm" : "enter");',
    "has not handed the {word()} over yet",
    "{does()} it there",
    "aria-label={link ? `Phrase for ${x.entry.name}` : `Code for ${x.entry.name}`}",
    "${cap(does())} it on ${x.entry.name}'s sign-in page",
    'x.say(link ? "Phrase ready" : "Code ready")',
    '"This verification phrase expired."',
    'link ? "Get a new phrase" : linkOnly() ? "Get a new link" : "Get a new code"',
    'link ? "Get a phrase" : page ? "Get sign-in link" : "Get a code"',
    'const failSays = () => (link ? `${who} turned the request down.` : "The sign-in was not approved.");',
  ])
    assert.ok(device.includes(w), w);
  // No string DeviceKind draws says "code" unless it is the plain (non-Link) arm of a `link ?` choice.
  const literals = device.match(/"[^"\n]*"|`[^`]*`/g) ?? [];
  const coded = literals.filter((l) => /\bcodes?\b/i.test(l) && !l.includes("um-int-code"));
  for (const l of coded) {
    const at = device.indexOf(l);
    const before = device.slice(Math.max(0, at - 160), at);
    assert.ok(/link \?[^;]*:\s*$/.test(before) || /link \? \(again[^;]*:\s*$/.test(before), `"code" only on the plain arm of a link choice: ${l}`);
  }
});

// ── Pillar 2: the wallet ────────────────────────────────────────────────────────────────────────────────────────

const ANSWER = {
  profiles: [
    {
      profile_id: "ipr_personal",
      slug: "personal",
      name: "Personal",
      account_label: "sam@example.com",
      auth_state: "ok",
      provider: "payments_insights",
      status: "ok",
      wallet_url: "https://app.link.com",
      payment_methods: [
        { id: "csmrpd_bank", kind: "bank_account", bank_name: "Chase", last4: "6789", account_type: "checking", is_default: false },
        { id: "csmrpd_visa", kind: "card", brand: "visa", last4: "4242", exp_month: 4, exp_year: 2029, nickname: "Travel", is_default: true },
        { id: "csmrpd_bal", kind: "link_balance", balance_amount: 1234, balance_currency: "usd", is_default: false },
        { id: "csmrpd_leak", kind: "card", brand: "mastercard", last4: "4242424242424242", nickname: "4242 4242 4242 4242", number: "4242424242424242", cvc: "123", is_default: false },
        { id: "--include", kind: "card", brand: "visa", last4: "1111", is_default: false },
      ],
    },
    { profile_id: "ipr_biz", slug: "business", name: "Business", status: "offline", wallet_url: "javascript:alert(1)", payment_methods: [] },
    { profile_id: "ipr_old", name: "Old", status: "weird" },
    { name: "no id" },
  ],
};

test("the wallet is read defensively: never a card number, a code, a flag-like id or a page that is not https", () => {
  const w = L.readWallet(ANSWER);
  assert.deepEqual(w.map((p) => [p.profile_id, p.status]), [["ipr_personal", "ok"], ["ipr_biz", "offline"], ["ipr_old", "error"]]);
  assert.equal(w[1].wallet_url, L.LINK_WALLET_URL, "only an https page is opened");
  const ms = w[0].payment_methods;
  assert.deepEqual(ms.map((m) => m.id), ["csmrpd_bank", "csmrpd_visa", "csmrpd_bal", "csmrpd_leak"], "an id that could pass for a flag is dropped");
  const leak = ms.find((m) => m.id === "csmrpd_leak");
  assert.equal(leak.last4, undefined, "sixteen digits are never a last four");
  assert.equal(leak.nickname, undefined, "a nickname that holds a card number is dropped");
  assert.ok(!JSON.stringify(w).includes("4242424242424242") && !JSON.stringify(w).includes("123\""), "no number, no code anywhere");
  assert.ok(!("number" in leak) && !("cvc" in leak));
  assert.equal(ms.find((m) => m.id === "csmrpd_bal").balance_currency, "USD");
});

test("a method reads as its row draws it: masked, MM/YY, Checking, the balance with its code, the default first", () => {
  const [p] = L.readWallet(ANSWER);
  const by = Object.fromEntries(p.payment_methods.map((m) => [m.id, m]));
  assert.equal(L.mask("4242"), "•••• 4242");
  assert.equal(L.mask("424"), "");
  assert.ok(!L.mask("4242").includes("·"), "bullets, never a mid-dot");
  assert.equal(L.expiry(4, 2029), "04/29");
  assert.equal(L.expiry(undefined, 2029), "");
  assert.equal(L.accountType("checking"), "Checking");
  assert.equal(L.accountType("SAVINGS"), "Savings");
  assert.equal(L.balance(1234, "usd"), "$12.34 USD");
  assert.equal(L.balance(undefined, "usd"), "");
  assert.equal(L.methodName(by.csmrpd_visa), "Visa");
  assert.equal(L.methodName(by.csmrpd_bank), "Chase");
  assert.equal(L.methodName(by.csmrpd_bal), "Link Balance");
  assert.equal(L.methodDetail(by.csmrpd_visa), "04/29");
  assert.equal(L.methodDetail(by.csmrpd_bank), "Checking");
  assert.equal(L.methodDetail(by.csmrpd_bal), "$12.34 USD");
  assert.equal(L.methodLabel(by.csmrpd_visa), "Visa •••• 4242");
  assert.equal(L.methodLabel(by.csmrpd_bal), "Link Balance");
  assert.deepEqual(L.sortMethods(p.payment_methods).map((m) => m.id), ["csmrpd_visa", "csmrpd_leak", "csmrpd_bank", "csmrpd_bal"]);
  assert.deepEqual(L.methodCounts(p.payment_methods), ["2 cards", "1 bank account", "1 balance"]);
  assert.deepEqual(L.walletStatusWord({ status: "offline" }), { word: "Machine offline", fault: true });
  assert.deepEqual(L.walletStatusWord({ status: "expired" }), { word: "Signed out", fault: true });
  assert.deepEqual(L.walletStatusWord({ status: "ok" }), { word: "Signed in", fault: false });
  // Every state the member can fix has its way back on the account's row, not expired alone.
  assert.equal(L.walletFix({ status: "expired" }), "Sign in again");
  assert.equal(L.walletFix({ status: "locked" }), "Sign in again");
  assert.equal(L.walletFix({ status: "permission_revoked" }), "Allow again");
  for (const status of ["ok", "offline", "error"]) assert.equal(L.walletFix({ status }), null, status);
  assert.match(code("settings/integrations/StripeLinkWallet.tsx"), /<Show when=\{walletFix\(props\.p\)\}>/);
});

test("a nickname is one line of at most 80 characters and never a card number", () => {
  assert.deepEqual(L.nicknameCheck("  Travel "), { ok: true, value: "Travel" });
  assert.deepEqual(L.nicknameCheck(""), { ok: true, value: "" }, "empty clears it");
  assert.equal(L.nicknameCheck("a\nb").ok, false);
  assert.equal(L.nicknameCheck("x".repeat(81)).ok, false);
  assert.equal(L.nicknameCheck("4242 4242 4242 4242").ok, false);
  assert.ok(L.methodIdOk("csmrpd_123"));
  assert.ok(!L.methodIdOk("-x") && !L.methodIdOk("--include") && !L.methodIdOk("a b") && !L.methodIdOk(""));
});

// ── Pillar 3: no card routing ───────────────────────────────────────────────────────────────────────────────────

test("card routing is gone: no route helpers, no Card routing section, no Access sheet fields", () => {
  for (const gone of ["readRoutes", "routeKey", "sortRoutes", "effectiveRoute", "scopeChip", "routesTo", "routingArgs", "ROUTE_RANK"]) assert.equal(L[gone], undefined, gone);
  const wallet = code("settings/integrations/StripeLinkWallet.tsx");
  assert.doesNotMatch(wallet, /Card routing|RoutingSection|RouteSheet|LinkRoutingFields|RouteChip|slink-pm-routes|slink-rt/);
  assert.doesNotMatch(code("settings/integrations/AccessSheet.tsx"), /LinkRoutingFields|Pays with/);
  assert.doesNotMatch(code("design/stripe-link.css"), /slink-rt|slink-route|slink-pm-routes|"routes/);
});

test("the wallet goes through api.ts alone, by the owner's calls, never an agent's tool", () => {
  const api = source("settings/integrations/api.ts");
  for (const c of ['"integration.wallet_list"', '"integration.wallet_update"', '"integration.spend_check"']) assert.ok(api.includes(c), c);
  assert.ok(!api.includes('"integration.set_routing"'), "no routing command");
  const wallet = code("settings/integrations/StripeLinkWallet.tsx");
  assert.doesNotMatch(wallet, /"integration\.[a-z_]+"/, "no command named outside api.ts");
  assert.doesNotMatch(wallet, /integration_exec/);
  assert.ok(wallet.includes("Add another Link account") && wallet.includes("Refresh wallet") && wallet.includes("Open Link Wallet"));
  assert.ok(wallet.includes(">Default method<"), "the default is a chip of two words, a card's and a bank account's alike (the copy floor has no bare Default)");
  assert.doesNotMatch(wallet, />\s*Default\s*</);
  assert.doesNotMatch(wallet, /Default card"|>Default card</, "never Default card for a bank account or a balance");
  assert.ok(wallet.includes('"Default set"'));
  assert.ok(code("settings/integrations/Detail.tsx").includes("<StripeLinkWallet k={props.k} profiles={profiles()} />"));
  assert.ok(code("settings/integrations/Profile.tsx").includes("<StripeLinkProfileWallet k={k()} p={p()} />"));
  for (const f of ["settings/integrations/StripeLinkWallet.tsx", "settings/integrations/stripeLink.ts", "asks/SpendApprovalPart.tsx", "asks/spendApproval.ts", "asks/spendStep.ts", "design/stripe-link.css"]) {
    assert.ok(!code(f).includes("·"), `${f} draws no mid-dot`);
  }
  const disk = asEnglish(readFileSync(resolve(SRC, "../../sync/src/disk.ts"), "utf8"), {}, AS_MARKUP);
  assert.ok(disk.includes('"integration.wallet_update"') && disk.includes('"integration.spend_check"'), "never kept in the outbox");
});

// ── Pillar 4: a spend approved in Link ──────────────────────────────────────────────────────────────────────────

const SPEND = {
  kind: "spend",
  vendor: "Example Shop",
  item: "Two conference tickets",
  amount: 2500,
  currency: "usd",
  how_often: "once",
  approval_url: "https://app.link.com/approve/lsrq_123",
  spend_request_id: "lsrq_123",
  integration_id: "stripe-link",
  profile: "Personal",
  payment_method: "Visa •••• 4242",
  expires_at: 1_000_000 + 125_000,
  approval_status: "pending_approval",
};

test("a Link spend is told apart from a plain one, and read with https alone", () => {
  assert.ok(S.isLinkSpendSpec(SPEND));
  assert.ok(S.isLinkSpendSpec({ kind: "spend", spend_request_id: "lsrq_9" }));
  assert.ok(!S.isLinkSpendSpec({ kind: "spend", vendor: "Print shop", amount: 12000 }));
  assert.ok(!S.isLinkSpendSpec({ kind: "approve", integration_id: "stripe-link" }));
  assert.ok(S.isLinkSpendPart({ spec: SPEND }));
  assert.equal(S.httpsOnly("https://app.link.com/x"), "https://app.link.com/x");
  for (const bad of ["http://app.link.com", "javascript:alert(1)", "data:text/html,x", "https://user:pw@app.link.com", "", null, 42]) assert.equal(S.httpsOnly(bad), null, String(bad));
  const x = S.readLinkSpend({ ...SPEND, approval_url: "http://evil.example", payment_method: "4242 4242 4242 4242", spend_request_id: "--include" });
  assert.equal(x.approvalUrl, null);
  assert.equal(x.method, "", "a card number is never drawn");
  assert.equal(x.requestId, "");
  const y = S.readLinkSpend(SPEND);
  assert.deepEqual([y.vendor, y.amount, y.currency, y.requestId, y.profile, y.method, y.status], ["Example Shop", 2500, "USD", "lsrq_123", "Personal", "Visa •••• 4242", "pending_approval"]);
  assert.equal(S.amountWords(2500, "USD").replace(/\s/g, ""), new Intl.NumberFormat(undefined, { style: "currency", currency: "USD" }).format(25).replace(/\s/g, ""));
});

test("a yes the hub holds is told apart, by the hub's own word for it", () => {
  const rs = readFileSync(new URL("../../../crates/hub/src/integrations/stripe_link.rs", import.meta.url), "utf8");
  const proto = readFileSync(new URL("../../../crates/proto/src/ask.rs", import.meta.url), "utf8");
  const word = (name) => new RegExp(`const ${name}: &str = "([^"]+)";`).exec(name.startsWith("SPEND_") ? proto : rs)[1];
  const kinds = ["CURRENCY_UNREADABLE", "AMOUNT_UNREADABLE", "SPEND_NOT_CANCELLED", "TERMS_CHANGED"].map(word);
  assert.deepEqual([...S.HELD_KINDS], kinds);
  const spec = (status, k) => ({ ...SPEND, approval_status: status, next_action: { kind: k, display_message: "x" } });
  const held = (status, k) => S.heldYes(S.readLinkSpend(spec(status, k)));
  for (const kind of kinds) assert.ok(held("requires_action", kind) && !held("denied", kind), kind);
  assert.ok(!held("requires_action", "ssn_verification"));
  assert.ok(!S.heldYes(S.readLinkSpend(SPEND)));
  assert.deepEqual(kinds.map(S.actionWord), ["Currency unreadable", "Amount unreadable", "Not cancelled", "Amount or currency changed"]);
  assert.equal(S.HELD_WORD(), "Not confirmed");
  // Its heading and its row in the Inbox send the member to look, never to approve again; a no leaves them so.
  const part = { id: "p1", required: true, spec: spec("requires_action", kinds[0]) };
  assert.deepEqual([S.spendHeading({ spec: SPEND }), S.spendHeading(part), S.spendHeading({ ...part, answer: { value: { kind: "no" } } })], ["Approve this spend in Link", "Check this spend in Link", "Check this spend in Link"]);
  assert.equal(S.spendHeading({ spec: spec("requires_action", "ssn_verification") }), "Approve this spend in Link");
  // Answered, whichever way it went, there is nothing left to approve.
  for (const [kind, status] of [["no", "canceled"], ["no", "pending_approval"], ["no", "expired"], ["yes", "approved"]]) {
    assert.equal(S.spendHeading({ spec: { ...SPEND, approval_status: status }, answer: { value: { kind } } }), "Spend in Link", `${kind}, ${status}`);
  }
  // Dismissed or withdrawn with no answer: nor then. One Link approved is still to be looked at there.
  assert.deepEqual([S.spendHeading({ spec: SPEND }, "withdrawn"), S.spendHeading({ spec: SPEND }, "open"), S.spendHeading(part, "withdrawn")], ["Spend in Link", "Approve this spend in Link", "Check this spend in Link"]);
  assert.match(code("asks/AskView.tsx"), /<span class="akv-q">\{spendHeading\(p\(\), ask\(\)\?\.state\)\}<\/span>/, "the ask's page says how it stands");
  assert.deepEqual(R.rowAnswer({ parts: [part] }, () => ({})), { ok: false, why: R.LINK_HELD_ROW() });
  assert.equal(R.LINK_HELD_ROW(), "Check in Link");
  const view = code("asks/SpendApprovalPart.tsx");
  assert.ok(view.includes('held() || paying() ? "Open in Link" : "Approve in Link"') && view.includes("word: HELD_WORD()"), "never asks to approve again what Link approved");
  assert.match(view, /ticking = createMemo\(\(\) => [^\n]*&& !held\(\) &&/, "no clock runs hidden on it");
  assert.match(view, /held = \(\) => !answer\(\) && heldYes\(\{ status: status\(\), next: x\(\)\.next \}\)/, "by what a check just said, before the row itself moves on");
  assert.match(view, /answer\(\) \? uncancelled\(x\(\)\) : !settled\(status\(\)\)/, "why it is held stays after a no");
});

test("a denied spend Link has not said it cancelled is told apart, whether Link had approved it or not", () => {
  const word = /const SPEND_CANCEL_UNCONFIRMED: &str = "([^"]+)";/.exec(readFileSync(new URL("../../../crates/proto/src/ask.rs", import.meta.url), "utf8"))[1];
  const read = (approval_status, kind, resolution = word) => S.readLinkSpend({ ...SPEND, approval_status, next_action: { kind, resolution } });
  for (const [status, kind] of [["pending_approval", word], ["requires_action", word], ["requires_action", "terms_changed"], ["requires_action", "amount_unreadable"]]) {
    const x = read(status, kind);
    assert.ok(S.uncancelled(x) && x.next.unconfirmed, `${status}, ${kind}`);
    assert.equal(S.heldWord(x.next), "Cancellation not confirmed", "said before why its yes was held");
    assert.equal(S.spendHeading({ spec: { ...SPEND, approval_status: status, next_action: { kind, resolution: word } }, answer: { value: { kind: "no" } } }), status === "requires_action" ? "Check this spend in Link" : "Spend in Link", "sent to Link only where it was let through");
  }
  for (const ended of ["denied", "canceled", "expired"]) assert.ok(!S.uncancelled(read(ended, word)), ended);
  assert.ok(!S.uncancelled(S.readLinkSpend(SPEND)), "denied, and Link still being asked: nothing to say yet");
  assert.ok(!S.uncancelled(read("requires_action", "ssn_verification", "auto_resume")));
  const known = read("requires_action", "not_cancelled", "");
  assert.ok(S.uncancelled(known) && !known.next.unconfirmed);
  assert.equal(S.heldWord(known.next), "Not cancelled");
  // Said of one they denied alone, whatever its request says.
  for (const answer of [undefined, { value: { kind: "yes" }, through: "payment_provider" }]) {
    const part = (kind, resolution = word) => ({ spec: { ...SPEND, approval_status: "requires_action", next_action: { kind, resolution } }, answer });
    assert.equal(S.readSpendPart(part(word)).next, null);
    const step = S.readSpendPart(part("ssn_verification"));
    assert.ok(!step.next.unconfirmed && !S.uncancelled(step));
    assert.equal(S.heldWord(step.next), "Identity verification");
    for (const kind of [word, "ssn_verification"]) assert.equal(S.spendHeading(part(kind)), answer ? "Spend in Link" : "Approve this spend in Link");
  }
  // Their no in words is a no too (a reply on a channel, that their assistant recorded).
  for (const value of [{ kind: "no" }, { kind: "text", text: "Use the other card" }]) {
    const no = (status, kind) => ({ spec: { ...SPEND, approval_status: status, next_action: { kind, resolution: word } }, answer: { value, through: "imessage" } });
    for (const [status, kind] of [["pending_approval", word], ["requires_action", "terms_changed"]]) {
      const x = S.readSpendPart(no(status, kind));
      assert.ok(x.next.unconfirmed && S.uncancelled(x), `${value.kind}, ${status}`);
      assert.equal(S.heldWord(x.next), "Cancellation not confirmed");
    }
  }
  // Kept by a hub of before one Link let through was told apart: this status and these words were said of any, so it is
  // never said to be approved, nor sent to Link.
  const before = { spec: { ...SPEND, approval_status: "requires_action", next_action: { kind: word, display_message: "Check the payment in Link." } }, answer: { value: { kind: "no" }, through: "the app" } };
  const old = S.readSpendPart(before);
  assert.ok(S.uncancelled(old) && old.next.unconfirmed && !S.approvedInLink(old) && !old.next.message);
  assert.deepEqual([S.heldWord(old.next), S.spendHeading(before)], ["Cancellation not confirmed", "Spend in Link"]);
  const view = code("asks/SpendApprovalPart.tsx");
  assert.match(view, /x = createMemo\(\(\) => readSpendPart\(props\.part\)\)/);
  assert.match(view, /unsettled = \(\) => !!answer\(\) && !!props\.checks && uncancelled\(x\(\)\)/, "checked again by the member alone");
  assert.match(view, /<Show when=\{approvedInLink\(x\(\)\) && x\(\)\.approvalUrl\}>/, "never opened where it could still be approved");
});

test("a title that still says how much and to whom is told from one the request moved on from, as the hub writes it", () => {
  const spec = (more) => ({ ...SPEND, ...more });
  assert.ok(S.linkSpendTitled(SPEND, "Pay 25.00 USD to Example Shop") && S.linkSpendTitled(SPEND, " Pay 25.00 USD  to Example Shop "));
  for (const title of ["Pay 250.00 USD to Example Shop", "Pay 25.00 EUR to Example Shop", "Pay 25.00 USD to Another Shop", "Pay Example Shop $25.00", "Approve 25.00 USD to Example Shop", ""]) assert.ok(!S.linkSpendTitled(SPEND, title), title);
  // The hub's own title: its words and its cut (`raise_ask`), and its decimals, currency for currency.
  const rs = readFileSync(new URL("../../../crates/hub/src/integrations/stripe_link.rs", import.meta.url), "utf8");
  assert.ok(rs.includes('format!("Pay {} to {merchant}", request.amount_said())') && rs.includes("title.chars().take(120)"));
  for (const { currency, minor, said } of JSON.parse(readFileSync(new URL("../../../crates/proto/fixtures/link-spend-amounts.json", import.meta.url), "utf8"))) {
    assert.ok(S.linkSpendTitled(spec({ currency, amount: minor }), `Pay ${said} ${currency} to Example Shop`), `${said} ${currency}`);
  }
  assert.ok(S.linkSpendTitled(spec({ amount: 7 }), "Pay 0.07 USD to Example Shop"));
  const long = `Ünïcödé ${"x".repeat(112)}`;
  assert.ok(S.linkSpendTitled(spec({ vendor: long }), [...`Pay 25.00 USD to ${long}`].slice(0, 120).join("")), "a long payee's title is cut");
  // Nothing to tell by: never taken as the same.
  for (const more of [{ amount: undefined }, { amount: 0 }, { currency: "" }, { vendor: "" }]) assert.ok(!S.linkSpendTitled(spec(more), "Pay 25.00 USD to Example Shop"), JSON.stringify(more));
});

test("an answered card says its state once, and one not cancelled has one red word and no instruction twice", () => {
  const view = code("asks/SpendApprovalPart.tsx");
  assert.ok(!view.includes("spa-done") && !source("design/stripe-link.css").includes("spa-done"));
  assert.equal(view.match(/\{word\(\)\.word\}/g).length, 1);
  assert.match(view, /<Chip class=\{word\(\)\.fault && !step\(\) \? "slink-fault" : undefined\}>\{word\(\)\.word\}<\/Chip>/);
  assert.match(view, /<Show when=\{stepMessage\(n\(\)\)\}>\{\(said\) => <p class="spa-step-m">\{said\(\)\}<\/p>\}<\/Show>/);
  const message = (kind, said) => S.stepMessage({ kind, message: said });
  assert.equal(message("terms_changed", "Check the payment in Link before making a new request."), "Check the payment in Link before making a new request.", "the other held kinds keep their words");
  // Not cancelled: what Link approved, where the hub says it (it is another sum than was asked for), and never what to do.
  for (const sum of ["30.00 USD", "5000 JPY", "12.5 usdc", "1.000 KWD"]) assert.equal(message("not_cancelled", `Link approved ${sum}. Check the payment in Link.`), `Link approved ${sum}.`);
  for (const none of ["Check the payment in Link.", "", "Link approved a payment. Check it.", "Link approved 30.00 US. Check it.", "Link approved 30.00 DOLLARS. Check it.", "Link approved 3.0.0 USD. Check it.", "Link approved 30.00 USD.Call us", "So Link approved 30.00 USD."]) assert.equal(message("not_cancelled", none), "", none);
  assert.match(view, /<Show when=\{approvedInLink\(x\(\)\)\}>\s*<Chip>Approved in Link<\/Chip>/, "one that only waited is never said to be approved there");
});

test("a check says what it found, and never an ending the ask did not take", () => {
  assert.equal(S.checkedWord("approved", true), "Approved");
  assert.equal(S.checkedWord("pending_approval", false), "Waiting for approval");
  // A held yes and a step-up come back alike: the card says which.
  assert.equal(S.checkedWord("requires_action", false), "Checked");
  assert.equal(S.checkedWord("approved", false), "Checked", "approved for another amount: the ask waits on");
  assert.equal(S.checkedWord("", true), "Checked");
  const view = code("asks/SpendApprovalPart.tsx");
  // After a no, never an ending as though it were the answer; nor that it was checked where Link gave no word still.
  assert.ok(S.stillUnconfirmed(false, { unconfirmed: true }));
  assert.ok(!S.stillUnconfirmed(false, { unconfirmed: false }), "known not to be cancelled: the card says so");
  assert.ok(!S.stillUnconfirmed(true, { unconfirmed: true }), "over now, before the card moves on");
  assert.ok(!S.stillUnconfirmed(false, null));
  assert.equal(S.cancelledWord("requires_action", false, { unconfirmed: true }), "Not confirmed yet");
  assert.equal(S.cancelledWord("requires_action", false, { unconfirmed: false }), "Not cancelled");
  for (const st of ["canceled", "cancelled"]) assert.equal(S.cancelledWord(st, true, { unconfirmed: true }), "Cancelled");
  // Over before the cancel came: in the word the card is about to show.
  for (const [st, says] of [["denied", "Denied"], ["declined", "Declined"], ["rejected", "Rejected"], ["expired", "Expired"], ["failed", "Failed"]]) assert.equal(S.cancelledWord(st, true, { unconfirmed: true }), says, st);
  for (const st of ["approved", "completed", "succeeded", "settled", ""]) assert.equal(S.cancelledWord(st, true, null), "Checked", `never a yes after a no: ${st}`);
  for (const st of ["requires_action", "denied"]) assert.equal(S.cancelledWord(st, false, null), "Checked", "nothing left of it by then: never that it still stands");
  assert.match(view, /const failed = answer\(\) \? "Not sent" : "Not checked";\s*return void setWhy\(plainWords\(a\.reason, failed\) \|\| failed\);/, "a cancel that did not go out is not sent, as a Deny");
  // Which of the two it is comes from the ask read again after the check, never from what the card showed before it.
  assert.match(view, /const done = a\.output\.settled !== false;\s*if \(said\) setChecked\(\{ said, of, done \}\);\s*const heard = answer\(\) \? askMoved\(ask\) : null;\s*const next = heard && !done \? await nextHeard\(heard, part\) : null;\s*setBusy\(""\);\s*const word = !heard \? checkedWord\(said, done\) : cancelledWord\(said, done, next\);/);
  assert.match(view, /return now \? readSpendPart\(now\)\.next : x\(\)\.next;/, "not read: as the card shows it by then");
  const rows = code("asks/askRow.ts");
  assert.match(rows, /function askMoved\(ask: string\)[^]*?fetchAsk\(ask, "fresh"\)/, "read afresh");
  assert.match(rows, /const reread = \(\) => \{[^]*?load\(k, "again", true\)/, "one read, the page's and the check's");
  assert.match(view, /toast\(\{ text: word, icon: next \? "i-warn" : undefined \}\)/, "no tick beside a cancel not known to have worked");
  // After a no the same button cancels it at Link again, and says that it does.
  assert.match(view, /\{answer\(\) \? "Cancel again" : "Check status"\}/);
  assert.match(view, /<Spin label=\{answer\(\) \? "Cancelling" : "Checking"\} \/>/);
  assert.equal(view.match(/checkedWord\(/g).length, 1, "Link's word is said by a check of an ask still open alone");
});

test("a payment on its way is neither to approve nor expired, and is still checked", () => {
  for (const [status, word] of [["submitted", "Payment submitted"], ["settled", "Settled"]]) {
    const spec = { ...SPEND, approval_status: status, expires_at: 1 };
    assert.deepEqual(S.statusWord(status), { word, fault: false });
    assert.ok(S.onItsWay(status) && !S.settled(status), `${status}: the ask waits on`);
    assert.equal(S.spendHeading({ spec }), "Spend in Link");
    assert.deepEqual(R.rowAnswer({ parts: [{ id: "p1", required: true, spec }] }, () => ({})), { ok: false, why: word }, "its row says where it stands, and asks nothing");
    assert.equal(S.checkedWord(status, false), word);
  }
  for (const status of ["pending_approval", "requires_action", "approved", "succeeded", "expired", ""]) assert.ok(!S.onItsWay(status), status);
  const view = code("asks/SpendApprovalPart.tsx");
  assert.match(view, /<Show when=\{\(!paying\(\) && !ended\(\)\) \|\| busy\(\) === "deny"\}>\s*<Btn [^\n]*deny\(e\)\}>\s*Deny/, "Link cancels none that is on its way");
  assert.match(view, /paying = \(\) => !answer\(\) && onItsWay\(status\(\)\)/, "by what a check just said, too");
  assert.match(view, /ticking = createMemo\(\(\) => [^\n]*&& !paying\(\) &&/);
  assert.match(view, /left = \(\) => \([^\n]*\|\| paying\(\) \? "" : countdown/);
});

test("a status ends a request here where the hub's own settles its ask, and nowhere else", () => {
  const rs = readFileSync(new URL("../../../crates/proto/src/ask.rs", import.meta.url), "utf8");
  const settles = /pub fn spend_settles[^]*?\n\}/.exec(rs)[0];
  const arm = (yes) => [...new RegExp(`((?:"[a-z]+"(?: \\| )?)+) => Some\\(${yes}\\)`).exec(settles)[1].matchAll(/"([a-z]+)"/g)].map((m) => m[1]);
  const [paid, not] = [arm(true), arm(false)];
  assert.deepEqual([...S.SETTLED].sort(), [...paid, ...not].sort());
  const answered = (kind, status) => S.answeredStatus({ answer: { value: { kind } } }, S.readLinkSpend({ ...SPEND, approval_status: status }));
  for (const status of paid) assert.deepEqual([S.statusWord(status).fault, answered("yes", status), answered("no", status)], [false, status, "denied"], status);
  for (const status of not) assert.deepEqual([answered("yes", status), answered("no", status)], ["approved", status], status);
  assert.deepEqual(not.filter((status) => !S.statusWord(status).fault).sort(), ["canceled", "cancelled"], "a cancel is what somebody asked for");
  assert.deepEqual(["succeeded", "declined", "rejected"].map((status) => S.statusWord(status).word), ["Completed", "Declined", "Rejected"]);
  assert.deepEqual([S.checkedWord("succeeded", true), S.checkedWord("declined", true), S.checkedWord("declined", false)], ["Completed", "Declined", "Checked"], "never an ending the ask did not take");
});

test("why a yes is held, and where a spend stands, is said in each language", async () => {
  const [Current, Approval, Step, Simplified, Traditional] = await loadMany(["i18n/current", "asks/spendApproval", "asks/spendStep", "i18n/catalogs/zh-CN/index", "i18n/catalogs/zh-TW/index"], {
    "./catalogs": "const wordsOf = (locale, namespace) => globalThis.__words[locale]?.[namespace];",
  });
  const Spend = { ...Approval, ...Step };
  globalThis.__words = { "zh-CN": Simplified.words, "zh-TW": Traditional.words };
  let locale = "en";
  Current.localeReadBy(() => locale);
  const each = (say) => ["en", "zh-CN", "zh-TW"].map((l) => ((locale = l), say()));
  assert.deepEqual(each(() => Spend.actionWord("not_cancelled")), ["Not cancelled", "未取消", "未取消"]);
  assert.deepEqual(each(() => Spend.actionWord("currency_unreadable")), ["Currency unreadable", "无法读取货币", "無法讀取幣別"]);
  assert.deepEqual(each(() => Spend.actionWord("amount_unreadable")), ["Amount unreadable", "无法读取金额", "無法讀取金額"]);
  assert.deepEqual(each(() => Spend.statusWord("submitted").word), ["Payment submitted", "付款已提交", "付款已送出"]);
  assert.deepEqual(each(() => Spend.statusWord("succeeded").word), ["Completed", "已完成", "已完成"]);
  assert.deepEqual(each(() => Spend.statusWord("declined").word), ["Declined", "已拒绝", "已拒絕"]);
  assert.deepEqual(each(() => Spend.statusWord("rejected").word), ["Rejected", "已驳回", "已駁回"]);
  for (const status of [...Spend.SETTLED, "submitted", "settled"]) for (const said of each(() => Spend.statusWord(status).word).slice(1)) assert.match(said, /^\p{Script=Han}+$/u, status);
  // Every reason the hub holds one for has words of its own, so none is ever said in English there.
  for (const kind of [...Spend.HELD_KINDS, "cancel_unconfirmed"]) for (const said of each(() => Spend.actionWord(kind)).slice(1)) assert.match(said, /^\p{Script=Han}+$/u, kind);
  locale = "en";
});

test("status chips, the clock and the step-up", () => {
  assert.deepEqual(S.statusWord("pending_approval"), { word: "Waiting for approval", fault: false });
  assert.deepEqual(S.statusWord("requires_action"), { word: "Verification needed", fault: false });
  assert.deepEqual(S.statusWord("denied"), { word: "Denied", fault: true });
  assert.deepEqual(S.statusWord("expired"), { word: "Expired", fault: true });
  assert.ok(S.settled("approved") && S.settled("cancelled") && !S.settled("pending_approval") && !S.settled("requires_action"));
  assert.equal(S.countdown(1_000_000 + 125_000, 1_000_000), "2:05");
  assert.equal(S.countdown(1_000_000 + 3_725_000, 1_000_000), "1:02:05");
  assert.equal(S.countdown(1_000_000, 1_000_000), "Expired");
  assert.equal(S.countdown(null, 1), "");
  const auto = S.readNext({ kind: "redirect_to_url", display_message: "Confirm with your bank", action_url: "https://bank.example/3ds" });
  assert.deepEqual([auto.kind, auto.message, auto.url, S.resumesChip(auto)], ["redirect_to_url", "Confirm with your bank", "https://bank.example/3ds", "Auto-resumes"]);
  const anew = S.readNext({ kind: "new_request", resolution: "create_new", action_url: "http://x" });
  assert.deepEqual([anew.url, S.resumesChip(anew)], [null, "New request required"]);
  assert.equal(S.readNext({}), null);
  assert.equal(S.actionWord("redirect_to_url"), "Browser verification");
  assert.equal(S.actionWord("ssn_verification"), "Identity verification");
  assert.equal(S.actionWord("verify_with_microdeposits"), "Bank verification");
  assert.equal(S.actionWord("use_stripe_sdk"), "Card verification");
  assert.equal(S.actionWord("three_d_secure"), "Card verification");
  assert.equal(S.actionWord("confirm_3ds_url"), "Confirm 3DS URL", "acronyms kept");
  assert.equal(S.actionWord("ssn_id_check"), "SSN ID check");
  assert.equal(S.actionWord(""), "Verification");
  for (const [r, yes] of [["", true], ["auto", true], ["resume", true], ["auto_resume", true], ["resume_after_completion", true], ["auto_resume_after_completion", true], ["create_new_spend_request_after_completion", false], ["create_new", false], ["manual", false]]) {
    assert.equal(S.resumesAfter(r), yes, r);
  }
  assert.equal(S.answeredStatus({ answer: { value: { kind: "yes" } } }, S.readLinkSpend({ ...SPEND, approval_status: "pending_approval" })), "approved");
  assert.equal(S.answeredStatus({ answer: { value: { kind: "no" } } }, S.readLinkSpend({ ...SPEND, approval_status: "expired" })), "expired");
  // What Link said last never speaks over the answer: a no is never "Approved", nor a yes "Expired".
  const said = (kind, status) => S.answeredStatus({ answer: { value: { kind } } }, S.readLinkSpend({ ...SPEND, approval_status: status }));
  for (const yes of ["approved", "completed", "settled"]) assert.deepEqual([said("no", yes), said("yes", yes)], ["denied", yes], yes);
  for (const no of ["denied", "expired", "cancelled", "canceled", "failed"]) assert.deepEqual([said("no", no), said("yes", no)], [no, "approved"], no);
  assert.deepEqual([said("no", "requires_action"), said("yes", "requires_action")], ["denied", "approved"]);
  // A no in words is a no: never where Link has it, beside "Cancellation not confirmed", unless that is how it ended.
  for (const [status, reads] of [["pending_approval", "denied"], ["requires_action", "denied"], ["approved", "denied"], ["canceled", "canceled"], ["expired", "expired"]]) {
    const spec = S.readLinkSpend({ ...SPEND, approval_status: status });
    assert.equal(S.answeredStatus({ answer: { value: { kind: "text", text: "Use the other card" }, through: "imessage" } }, spec), reads, status);
  }
});

test("no yes in Pill approves a Link spend: the A key, a row's tick and the page's bar leave it to Link", () => {
  const link = { id: "p1", required: true, spec: SPEND };
  const plain = { id: "p2", required: true, spec: { kind: "spend", vendor: "Print shop", item: "Leaflets", amount: 12000, currency: "EUR", how_often: "once" } };
  assert.equal(Q.approvablePart({ parts: [link] }), null);
  assert.equal(Q.quickPlan({ parts: [link] }), null);
  assert.equal(Q.approvablePart({ parts: [plain] })?.id, "p2", "a plain spend is still approved here");
  assert.deepEqual(R.rowAnswer({ parts: [link] }, () => ({})), { ok: false, why: R.LINK_SPEND_ROW() });
  const view = code("asks/AskView.tsx");
  assert.match(view, /openParts\(\)\.filter\(\(p\) => !isOwnPart\(p\) && !drawsCardApproval\(p\)\)\.map\(/);
  assert.match(code("asks/ownParts.ts"), /OWN\.has\(kind\)\) \|\| isLinkSpendPart\(part\)/);
  assert.match(view, /<SpendApprovalPart ask=\{ask\(\)!\} part=\{p\(\)\} heading=\{false\} live=\{partLive\(p\(\)\)\} checks=\{member\(\)\} beforeSend=\{\(e, value\) => ownSend\(p\(\), e, value\)\} ensureActive=\{\(value\) => ensureActive\(str\(p\(\)\.id\), value\)\} onSent=\{\(value, going\) => ownSent\(p\(\), value, going\)\} \/>/);
  assert.match(code("asks/AskCard.tsx"), /<SpendApprovalPart ask=\{props\.askRow \?\? \{ id: props\.ask \}\} part=\{props\.part\} inline heading=\{false\} live=\{props\.live\}/);
  const part = code("asks/SpendApprovalPart.tsx");
  for (const w of ["Approve in Link", "Check status", "Deny", "Complete verification in Link", '"Merchant"', '"Account"', '"Card"', '"Frequency"']) assert.ok(part.includes(w), w);
  assert.ok(!part.includes('"Request ID"'), "Link's own request id is never a row a person reads");
  assert.match(part, /data-request-id=\{x\(\)\.requestId \|\| undefined\}/, "kept on the section for tests and inspection");
  assert.match(part, /kind=\{verifying\(\) \? "pri" : undefined\}/, "verification is the primary action while Link waits on it");
  assert.match(part, /kind=\{verifying\(\) \|\| paying\(\) \? undefined : "pri"\}/, "Approve in Link steps down then, and for one on its way");
  assert.match(part, /createEffect\(ticking, \(on\) => \{\s*if \(!on\) return;/, "the clock ticks only while open, unsettled and with an end");
  assert.match(part, /answerFelt\(ask, part, \{ kind: "no" \}, expectRev\(ask, part\)\)/, "Deny answers no");
  assert.doesNotMatch(part, /value: \{ kind: "yes" \}/, "nothing here answers yes");
});
