// The vault's typed secrets (VC-3): a card's number by Luhn and brand, its grouping, expiry and CVV; a TOTP seed as
// Base32 or an `otpauth://` address; each kind's payload as the hub seals it (wiki 2.1) and the safe metadata it lists;
// the policies as the workspace row holds them, read with the safe default. Sample numbers are the networks' published
// test numbers, put together when the test runs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

import { keptOffDevice } from "../src/disk.js";
import {
  capGrant, capText, currencyDigits, majorText, minorFromInput,
  buildPayload, cardBrand, cardLabel, cardMetaOf, cardNumberProblem, cvvProblem, expiryProblem, expiryText, fieldSpecsOf,
  formatCardNumber, formatExpiry, luhnOk, nameFromLabel, parseExpiry, parseOtpauth, payloadText, policyFor, totpProblem,
  CONNECT_WAYS, CREDENTIAL_FIELDS, PROVIDER_INFO, VAULT_PROVIDERS, SCOPE_FIELDS, buildCredential, conflictPushes, directionLocked, loginDeletes, loginEdits, fromManager, machineTakes, policyCleared, policyKept, scopeNameProblem, wayWritesBack, keepItemsAllowed, probesOf, pruneNodeSettings, readinessChips, scheduleWith,
  sourceWritesBack, syncErrorQuiet, wayHasCredential, wayOfSource,
  buildLoginEdit, buildSourceAdd, domainFromInput, domainOk, entryAddresses, entryHosts, entryInFilter, entrySearchText, loginPolicyFor, providerOfName, scheduleWords,
  sourceHealth, sourceTokens, sourcesOf, syncErrorWords,
  HEALTH_WORDS, KEEP_LOGINS_UNREAD, addressFromInput, faultBesideUnread, loginDirection, massHeld, syncedWords, unreadBySource, unreadMayBeOf,
  loginsWords, lostVaults, withoutVault,
  ACCESS_WORDS, byTitle, credentialFixes, misplacedTo, moveSource, sourceErrorWords, entryFacts, entryInTab, entryLine, entryTitle, lastSyncWords, nextSyncWords, probeOn, readyWords, sourceNeed, sourceNeeds, websiteFilterWords,
  SECRET_HISTORY_READ, authorshipOf, historyOf, ownerOf, ownerProject, policyOf, readSecretHistory, restoreSecretVersion, setSecretOwner, versionDiffers, versionRemoves,
} from "../src/vault.js";
import type { ConnectWay, SourceDraft, VaultEntry, VaultFilter } from "../src/vault.js";

const j = (...bits: string[]) => bits.join("");
const VISA = j("4242", "4242", "4242", "4242");
const AMEX = j("3782", "822463", "10005");
const MC = j("5555", "5555", "5555", "4444");
const MC2 = j("2223", "0031", "2200", "3222");
const DISC = j("6011", "1111", "1111", "1117");
const JAN_2027 = Date.UTC(2027, 0, 15);

test("a card's number: Luhn, brand, grouping and problems", () => {
  assert.ok(luhnOk(VISA));
  assert.ok(luhnOk(AMEX));
  assert.ok(!luhnOk(VISA.slice(0, 15) + "3"));
  assert.equal(cardBrand(VISA), "visa");
  assert.equal(cardBrand(AMEX), "amex");
  assert.equal(cardBrand(MC), "mastercard");
  assert.equal(cardBrand(MC2), "mastercard");
  assert.equal(cardBrand(DISC), "discover");
  assert.equal(cardBrand("3530111333300000"), "jcb");
  assert.equal(cardBrand("36"), "diners");
  assert.equal(cardBrand("9"), "card");
  assert.equal(formatCardNumber(VISA), "4242 4242 4242 4242");
  assert.equal(formatCardNumber(AMEX), "3782 822463 10005");
  assert.equal(formatCardNumber(`${AMEX}999`), "3782 822463 10005", "never more digits than the brand has");
  assert.equal(formatCardNumber("42 42-4"), "4242 4");
  assert.equal(cardNumberProblem(VISA), "");
  assert.equal(cardNumberProblem(VISA.slice(0, 15) + "3"), "Check the number");
  assert.equal(cardNumberProblem("4242"), "Too short");
  assert.equal(cardNumberProblem("4242", false), "", "nothing said while it is still being typed");
  assert.equal(cardNumberProblem(""), "Required");
});

test("an expiry: read, formatted while typed, refused when past", () => {
  assert.deepEqual(parseExpiry("12/28"), { month: 12, year: 2028 });
  assert.deepEqual(parseExpiry("1228"), { month: 12, year: 2028 });
  assert.deepEqual(parseExpiry("3/2029"), { month: 3, year: 2029 });
  assert.equal(parseExpiry("13/28"), null);
  assert.equal(formatExpiry("4"), "04/");
  assert.equal(formatExpiry("12"), "12/");
  assert.equal(formatExpiry("12", true), "12");
  assert.equal(formatExpiry("1228"), "12/28");
  assert.equal(expiryProblem("12/26", JAN_2027), "Expired");
  assert.equal(expiryProblem("01/27", JAN_2027), "", "this month is still good");
  assert.equal(expiryProblem("1/2", JAN_2027, false), "");
  assert.equal(expiryProblem("99/99", JAN_2027), "Use MM/YY");
});

test("a CVV by brand", () => {
  assert.equal(cvvProblem("123", "visa"), "");
  assert.equal(cvvProblem("1234", "visa"), "3 digits");
  assert.equal(cvvProblem("1234", "amex"), "");
  assert.equal(cvvProblem("123", "amex"), "4 digits");
  assert.equal(cvvProblem("12a", "visa"), "Digits only");
  assert.equal(cvvProblem("1234", "card"), "");
});

test("a one-time code's seed: Base32 or an otpauth address", () => {
  const seed = j("JBSW", "Y3DP", "EHPK", "3PXP");
  assert.equal(totpProblem(seed), "");
  assert.equal(totpProblem(seed.toLowerCase().replace(/(.{4})/g, "$1 ")), "");
  assert.equal(totpProblem("not base32!"), "Use a Base32 key");
  const auth = parseOtpauth(`otpauth://totp/Example%20Co:member@example.com?secret=${seed}&issuer=Example%20Co&digits=8&period=60&algorithm=sha256`);
  assert.deepEqual(auth, { secret: seed, issuer: "Example Co", account: "member@example.com", digits: 8, period: 60, algorithm: "SHA256" });
  assert.equal(parseOtpauth("otpauth://hotp/x?secret=" + seed), null, "only time-based codes");
  assert.equal(totpProblem("otpauth://totp/x?secret=bad"), "Check the otpauth link");
});

test("each kind's payload and the metadata the hub lists, never more of the value", () => {
  const card = buildPayload("card", { cardholder: " A Member ", number: formatCardNumber(VISA), expiry: "12/28", cvv: "123" }, [], JAN_2027);
  assert.ok(card.ok);
  assert.deepEqual(card.payload, { v: 1, kind: "card", cardholder: "A Member", number: VISA, exp_month: 12, exp_year: 2028, cvv: "123" });
  assert.deepEqual(card.meta, { brand: "visa", last4: "4242", exp_month: 12, exp_year: 2028, cardholder: "A Member" });
  assert.ok(!JSON.stringify(card.meta).includes(VISA.slice(0, 12)), "the metadata holds the last four alone");
  assert.equal(cardLabel(card.meta as never), "Visa 4242");
  assert.equal(expiryText(card.meta as never), "12/28");

  const bad = buildPayload("card", { cardholder: "", number: "4242", expiry: "12/26", cvv: "1" }, [], JAN_2027);
  assert.ok(!bad.ok);
  assert.deepEqual(bad.problems, { number: "Too short", expiry: "Expired", cvv: "3 digits", cardholder: "Required" });

  const pw = buildPayload("password", { username: "member", password: " pass word ", url: "https://example.com/login" });
  assert.ok(pw.ok);
  assert.deepEqual(pw.payload, { v: 1, kind: "password", username: "member", password: " pass word ", url: "https://example.com/login" }, "a password is kept as typed");
  assert.deepEqual(pw.meta, { username: "member", url: "https://example.com/login" });

  const seed = j("JBSW", "Y3DP", "EHPK", "3PXP");
  const totp = buildPayload("totp", { secret: `otpauth://totp/Acme:me?secret=${seed}&issuer=Acme`, issuer: "", account: "" });
  assert.ok(totp.ok);
  assert.deepEqual(totp.payload, { v: 1, kind: "totp", secret: seed, issuer: "Acme", account: "me", digits: 6, period: 30, algorithm: "SHA1" });
  assert.deepEqual(totp.meta, { issuer: "Acme", account: "me", digits: 6, period: 30 });

  const key = buildPayload("api_key", { value: "sk_live_x" });
  assert.ok(key.ok);
  assert.equal(key.payload, "sk_live_x", "an API key is the plain string it always was");
  assert.equal(payloadText(key.payload), "sk_live_x");
  assert.equal(payloadText(card.payload), JSON.stringify(card.payload));

  const fields = fieldSpecsOf([
    { key: "account_id", label: "Account ID", input: "text" },
    { key: "pin", label: "PIN", input: "secret" },
    { key: "memo", label: "Memo", input: "multiline", required: false },
    { key: "pin", label: "Twice", input: "text" },
    { key: "Bad Key", label: "x", input: "text" },
    { key: "ctl", label: "a\u200Bb", input: "text" },
  ]);
  assert.deepEqual(fields.map((f) => f.key), ["account_id", "pin", "memo"], "malformed, repeated and hidden-character fields are left out");
  const custom = buildPayload("custom", { account_id: " 991 ", pin: "0000" }, fields);
  assert.ok(custom.ok);
  assert.deepEqual(custom.payload, { v: 1, kind: "custom", fields: { account_id: "991", pin: "0000" } });
  assert.deepEqual(custom.meta, { field_keys: ["account_id", "pin", "memo"] });
  const missing = buildPayload("custom", { account_id: "1" }, fields);
  assert.ok(!missing.ok);
  assert.deepEqual(missing.problems, { pin: "Required" });
});

test("a card's metadata from the hub, read; the policy's safe default", () => {
  assert.deepEqual(cardMetaOf({ brand: "amex", last4: "0005", exp_month: 3, exp_year: 2030 }), { brand: "amex", last4: "0005", exp_month: 3, exp_year: 2030 });
  assert.equal(cardMetaOf({ brand: "visa", last4: "42" }), null);
  assert.equal(cardMetaOf({ brand: "nope", last4: "1111" })?.brand, "card");
  const none = policyFor([], "TRAVEL_CARD");
  assert.deepEqual(none, { secret: "TRAVEL_CARD", assistant: { mode: "ask_each_time", max_amount_minor: null, currency: null, note: "" }, channels_may_approve: false, projects: {}, allow_projects_list: true, allow_domains: [] }, "fail closed: channels never approve unless turned on");
  const kept = policyFor(
    [{ secret: "TRAVEL_CARD", assistant: { mode: "blanket", max_amount_minor: 50000, currency: "EUR" }, channels_may_approve: false, projects: { prj_01M97EWDP5QCEZDEZM20FGYDE0: { mode: "blanket" }, bad: { mode: "blanket" } } }],
    "TRAVEL_CARD",
  );
  assert.equal(kept.assistant.mode, "blanket");
  assert.equal(kept.assistant.max_amount_minor, 50000);
  assert.equal(kept.assistant.currency, "EUR");
  assert.equal(kept.channels_may_approve, false);
  assert.equal(policyFor([{ secret: "X", channels_may_approve: true }], "X").channels_may_approve, true);
  assert.equal(policyFor([{ secret: "X", channels_may_approve: "yes" }], "X").channels_may_approve, false, "only a real true turns it on");
  assert.deepEqual(Object.keys(kept.projects), ["prj_01M97EWDP5QCEZDEZM20FGYDE0"]);
  assert.equal(nameFromLabel("Travel card (work)"), "TRAVEL_CARD_WORK");
});

test("an absent policy, edited elsewhere, never turns channel approval on (Review 1 P1-2)", () => {
  // As Settings does: the policy read, one other field changed, the whole policy sent.
  const now = policyFor([], "TRAVEL_CARD");
  const sent = [
    { ...now, assistant: { ...now.assistant, mode: "blanket" as const, max_amount_minor: 50000, currency: "EUR" } },
    { ...now, projects: { ...now.projects, prj_01M97EWDP5QCEZDEZM20FGYDE0: { mode: "blanket" as const } } },
    { ...now, allow_projects_list: false },
  ];
  for (const s of sent) assert.equal(s.channels_may_approve, false);
  // Read back as the hub keeps it (a policy granting nothing is removed): still off.
  assert.equal(policyFor([{ secret: "TRAVEL_CARD", assistant: { mode: "blanket" } }], "TRAVEL_CARD").channels_may_approve, false);
});

test("secret.save is never kept on the device, whatever it saves (Review 1 P1-1)", () => {
  const card = buildPayload("card", { cardholder: "A Member", number: VISA, expiry: "12/28", cvv: "123" }, [], JAN_2027);
  const pw = buildPayload("password", { username: "m", password: "p", url: "" });
  const seed = j("JBSW", "Y3DP", "EHPK", "3PXP");
  const totp = buildPayload("totp", { secret: seed, issuer: "", account: "" });
  const custom = buildPayload("custom", { pin: "0000" }, fieldSpecsOf([{ key: "pin", label: "PIN", input: "secret" }]));
  assert.ok(card.ok && pw.ok && totp.ok && custom.ok);
  const values = [payloadText(card.payload), payloadText(pw.payload), payloadText(totp.payload), payloadText(custom.payload), "sk_live_x"];
  for (const [i, kind] of (["card", "password", "totp", "custom", "api_key"] as const).entries()) {
    assert.ok(keptOffDevice("secret.save", { name: "N", kind, value: values[i] }), kind);
    assert.ok(keptOffDevice("secret.save", { name: "N", kind, label: "L", value: values[i], owner: "workspace", replace: true }), `${kind}, replacing`);
  }
  // Even with no value at all: the command itself is never written down.
  assert.ok(keptOffDevice("secret.save", {}));
  assert.ok(keptOffDevice("secret.set_policy", { secret: "TRAVEL_CARD" }), "a policy names its secret by `secret`");
});

test("a spend cap in minor units, by the currency's own exponent (Review 1 P2-3)", () => {
  assert.equal(currencyDigits("JPY"), 0);
  assert.equal(currencyDigits("USD"), 2);
  assert.equal(currencyDigits("EUR"), 2);
  const cases: Array<[string, string, number | null | "bad"]> = [
    ["5,000", "JPY", 5000], ["¥5,000", "JPY", 5000], ["5000", "JPY", 5000], ["12.5", "JPY", "bad"],
    ["50.50", "USD", 5050], ["50,50", "USD", 5050], ["50,5", "EUR", 5050], ["500", "EUR", 50000],
    ["1,250", "USD", 125000], ["1,250.75", "USD", 125075], ["1.250,75", "EUR", 125075], ["1.234.567,89", "EUR", 123456789],
    ["", "USD", null], ["abc", "USD", "bad"], ["1,2,3", "USD", "bad"], ["50.555", "USD", "bad"], ["0", "USD", "bad"],
    ["1,000.000", "USD", "bad"], ["1.000,000", "EUR", "bad"], ["1,000.00", "USD", 100000], ["1.000,00", "EUR", 100000],
  ];
  for (const [typed, cur, want] of cases) assert.equal(minorFromInput(typed, cur), want, `${typed} ${cur}`);
  assert.equal(majorText(5050, "USD"), "50.5");
  assert.equal(majorText(5000, "JPY"), "5000");
  assert.match(capText(5000, "JPY"), /5,000/);
  assert.ok(!capText(5000, "JPY").includes("50"), "¥5,000 is never said as ¥50");
  assert.match(capText(5050, "USD"), /50\.50/);
});

test("a currency picked before the amount is the cap's currency (Review 2 R2-P2-1)", () => {
  const none = { mode: "blanket" as const, max_amount_minor: null, currency: null, note: "" };
  // JPY picked, nothing typed yet: nothing written, never a null currency.
  assert.equal(capGrant(none, "", "JPY"), null);
  // Then 5000 typed: five thousand yen, never 500000 (USD's exponent).
  assert.deepEqual(capGrant(none, "5000", "JPY"), { ...none, max_amount_minor: 5000, currency: "JPY" });
  // A cap kept, the currency switched: the amount as it reads, in the new currency's units.
  const usd = { ...none, max_amount_minor: 5000, currency: "USD" };
  assert.deepEqual(capGrant(usd, "50", "JPY"), { ...usd, max_amount_minor: 50, currency: "JPY" });
  assert.equal(capGrant(usd, "50", "USD"), null, "the same cap again writes nothing");
  assert.deepEqual(capGrant(usd, "", "USD"), { ...usd, max_amount_minor: null, currency: null }, "emptied: no cap");
  assert.equal(capGrant(usd, "fifty", "USD"), "bad");
});


// ---- VS-3: password manager sources ----

const MIN = 60_000;
const NOW = Date.UTC(2026, 11, 22, 12, 0, 0);
const NODE_A = "nod_01M90GF409V5KE71TTKBFF69GW";

test("a source's command is never kept on the device, its credential given or not (VS-3 security mandate)", () => {
  const token = j("ops_", "eyJzaWduSW4iOiJ", "sample");
  assert.ok(keptOffDevice("vault.source_add", { provider: "onepassword", label: "1P", credential: token }));
  assert.ok(keptOffDevice("vault.source_add", { provider: "keepassxc", label: "KeePassXC", machine_pool: [NODE_A] }), "even with no credential");
  assert.ok(keptOffDevice("vault.source_update", { id: "vs_a1", credential: token }));
  for (const name of ["secret.store", "secret.restore_version", "secret.set_owner"]) assert.ok(keptOffDevice(name, { name: "acme" }), name);
  assert.ok(keptOffDevice("vault.source_update", { id: "vs_a1", paused: true }), "every update, whatever it changes");
  assert.ok(keptOffDevice("vault.source_add", {}));
});

test("the workspace row's sources, read with safe defaults; one of a newer side's left out", () => {
  const got = sourcesOf([
    { id: "vs_b2", provider: "bitwarden", label: "Work Bitwarden", locality: "hub", status: { item_count: 40, last_pull_at: NOW - 12 * MIN } },
    { id: "vs_a1", provider: "apple_passwords", label: "Apple Passwords", machine_pool: [NODE_A], schedule: { every: "6h" }, direction: "two_way", default_policy: "blanket", status: { halted: true, last_error_code: "needs_permission" } },
    { id: "vs_zz", provider: "lastpass", label: "Newer" },
    { id: "BAD", provider: "keeper", label: "x" },
    null,
  ]);
  assert.deepEqual(got.map((s) => s.id), ["vs_a1", "vs_b2"], "sorted by label; unknown managers and bad ids left out");
  const [apw, bw] = got;
  assert.equal(apw!.direction, "two_way");
  assert.equal(apw!.default_policy, "blanket");
  assert.deepEqual(apw!.schedule, { every: "6h" });
  assert.equal(bw!.mode, "mirror");
  assert.equal(bw!.direction, "pull_only", "pull only unless two-way is said");
  assert.deepEqual(bw!.schedule, { every: "daily" }, "daily when no schedule is said");
  assert.equal(bw!.default_policy, "ask_each_time", "fail closed: ask each time");
  assert.equal(sourceHealth(apw!), "halted");
  assert.equal(sourceHealth(bw!), "synced");
  assert.equal(syncErrorWords(apw!.status.last_error_code), "Permission needed");
  assert.equal(syncErrorWords("some_new_code"), "Sync error", "never a raw code");
  assert.equal(scheduleWords({ every: "daily", hour_utc: 3 }), "Daily 03:00 UTC");
});

test("a source's status is separate tokens: no sentence, no mid-dot, one fact each", () => {
  const [s] = sourcesOf([{ id: "vs_a1", provider: "onepassword", label: "1P", locality: "hub", status: { item_count: 142, last_pull_at: NOW - 12 * MIN, pull_behind_since: NOW - 2 * 24 * 60 * MIN, pending_writebacks: 3, failed_writebacks: 1, conflict_count: 1 } }]);
  const tokens = sourceTokens(s!, NOW);
  assert.deepEqual(tokens.map((t) => t.words), ["142 logins", "Behind 2d", "12m ago", "3 pending", "1 failed", "1 conflict"]);
  for (const t of tokens) {
    assert.ok(!t.words.includes("\u00b7"), `no mid-dot: ${t.words}`);
    assert.ok(t.words.split(" ").length <= 3 && !/[.!]$/.test(t.words), `a token, not a sentence: ${t.words}`);
  }
  const [p] = sourcesOf([{ id: "vs_p", provider: "keeper", label: "K", paused: true, status: { item_count: 1 } }]);
  assert.deepEqual(sourceTokens(p!, NOW).map((t) => t.words), ["1 login", "Paused", "Not synced yet"]);
});

test("a synced item's manager by its name's namespace", () => {
  assert.equal(providerOfName("1p/github"), "onepassword");
  assert.equal(providerOfName("apw/github.com"), "apple_passwords");
  assert.equal(providerOfName("kpx/bank"), "keepassxc");
  assert.equal(providerOfName("GITHUB_LOGIN"), null);
  assert.equal(providerOfName("1p/"), null);
});

const entry = (n: number): VaultEntry => {
  const kind = n % 10 === 0 ? "card" : n % 10 === 1 ? "totp" : n % 10 === 2 ? "api_key" : "password";
  return {
    name: kind === "password" ? `1p/site-${n}` : `SECRET_${n}`,
    kind,
    label: `Site ${n}`,
    meta: kind === "password" ? { username: `user${n}@example.com`, urls: [`https://login.site${n}.example.com/in`], has_totp: n % 7 === 0 } : kind === "card" ? { brand: "visa", last4: "4242", exp_month: 1, exp_year: 2030 } : null,
    ...(kind === "password" ? { source_id: n % 2 ? "vs_a1" : "vs_b2", sync_state: n === 33 ? ("conflict" as const) : ("synced" as const) } : {}),
  };
};

test("the vault list's search and filter: every word found, by label, username, host or name; 600 entries at once", () => {
  const all = Array.from({ length: 600 }, (_, n) => entry(n));
  const t0 = performance.now();
  // As the app's lists do (`vaultFind.ts`): each entry's words once, then every word typed looked for in them.
  const index = all.map((e) => ({ e, text: entrySearchText(e) }));
  const find = (q: string, f: VaultFilter) => index.filter((x) => entryInFilter(x.e, f) && q.toLowerCase().split(/\s+/).every((w) => x.text.includes(w))).map((x) => x.e);
  for (const q of ["s", "si", "sit", "site", "site 4", "site 42", "user42"]) find(q, "all");
  const took = performance.now() - t0;
  assert.ok(took < 250, `600 entries indexed and searched seven times in ${took.toFixed(1)} ms`);
  assert.deepEqual(find("user43@", "all").map((e) => e.name), ["1p/site-43"]);
  assert.deepEqual(find("site43.example", "passwords").map((e) => e.name), ["1p/site-43"], "by host");
  assert.deepEqual(find("USER43@ LOGIN.SITE43.", "all").map((e) => e.name), ["1p/site-43"], "any order, any case");
  assert.deepEqual(find("", "conflicts").map((e) => e.name), ["1p/site-33"]);
  assert.equal(find("", "cards").length, 60);
  assert.ok(find("", "codes").every((e) => e.kind === "totp" || (e.meta as { has_totp?: boolean }).has_totp));
  assert.ok(find("", "codes").some((e) => e.kind === "password"), "a login carrying a code is a code too");
  assert.ok(find("", "source:vs_a1").every((e) => e.source_id === "vs_a1"));
  assert.ok(entryInFilter({ name: "K", kind: "generic" }, "api_keys"), "an older plain secret reads as an API key");
  assert.deepEqual(entryHosts({ name: "x", kind: "password", meta: { url: "https://www.github.com/login" } }), ["github.com"]);
});

test("a synced login's first policy carries its source's Blanket for the Assistant (VS-1 Review 2 UI contract)", () => {
  const none = loginPolicyFor([], "1p/github", "blanket");
  assert.equal(none.assistant.mode, "blanket", "no policy kept yet: the source's default stands in it");
  const narrowed = { ...none, allow_domains: ["github.com"] };
  assert.equal(narrowed.assistant.mode, "blanket", "adding a domain keeps the Assistant's grant");
  assert.equal(loginPolicyFor([], "1p/github", "ask_each_time").assistant.mode, "ask_each_time");
  assert.equal(loginPolicyFor([], "1p/github", null).assistant.mode, "ask_each_time");
  const kept = loginPolicyFor([{ secret: "1p/github", assistant: { mode: "ask_each_time" }, allow_domains: ["github.com", "not a domain"] }], "1p/github", "blanket");
  assert.equal(kept.assistant.mode, "ask_each_time", "a policy kept is the owner's word, never overridden by the source");
  assert.deepEqual(kept.allow_domains, ["github.com"], "only well formed domains are read");
  assert.equal(domainFromInput(" https://WWW.GitHub.com/login "), "www.github.com");
  assert.equal(domainFromInput("localhost"), "");
  assert.ok(domainOk("example.co.uk") && !domainOk("-bad.com") && !domainOk("nodot"));
});

const draft = (over: Partial<SourceDraft>): SourceDraft => ({
  provider: "onepassword",
  way: "op_service",
  label: "",
  direction: "pull_only",
  schedule: "daily",
  mode: "mirror",
  default_policy: "ask_each_time",
  machine_pool: [],
  vaults: [],
  allow_domains: [],
  fields: {},
  secrets: {},
  ...over,
});

test("the guided setup's command: credential sealed as one string, settings never a secret, the hub's rules kept", () => {
  const token = j("ops_", "sample", "token");
  const op = buildSourceAdd(draft({ secrets: { token: ` ${token} ` } }));
  assert.ok(op.ok);
  assert.deepEqual(op.args, { provider: "onepassword", label: "1Password", mode: "mirror", direction: "pull_only", schedule: { every: "daily" }, locality: "hub", scope: {}, default_policy: "ask_each_time", settings: { mode: "service_account" }, credential: token });
  assert.deepEqual(buildSourceAdd(draft({})), { ok: false, problems: { token: "Required" } });

  const bw = buildSourceAdd(draft({ provider: "bitwarden", way: "bw_api_key", fields: { server: "eu" }, secrets: { client_id: "user.abc", client_secret: "s3", master_password: "pw pw" }, mode: "jit_metadata", direction: "two_way" }));
  assert.ok(bw.ok);
  assert.deepEqual(JSON.parse(bw.args.credential as string), { client_id: "user.abc", client_secret: "s3", master_password: "pw pw" });
  assert.deepEqual(bw.args.settings, { server_url: "https://vault.bitwarden.eu", auth: "api_key" });
  assert.equal(bw.args.mode, "jit_metadata", "live fetch where the hub syncs");
  assert.equal(bw.args.direction, "two_way");
  const self = buildSourceAdd(draft({ provider: "bitwarden", way: "bw_secrets", fields: { server: "self", server_url: "http://vault.local" }, secrets: { token: "t" } }));
  assert.ok(!self.ok && self.problems.server_url === "Use an https:// address");

  const kp = buildSourceAdd(draft({ provider: "keepassxc", way: "keepass_file", machine_pool: [NODE_A], node_paths: { [NODE_A]: "/Users/me/Vault.kdbx" }, secrets: { password: "pw" }, mode: "jit_metadata" }));
  assert.ok(kp.ok);
  assert.equal(kp.args.locality, "machine_pool");
  assert.deepEqual(kp.args.machine_pool, [NODE_A]);
  assert.deepEqual(kp.args.node_settings, { [NODE_A]: { database_path: "/Users/me/Vault.kdbx" } }, "each machine's own file");
  assert.equal(kp.args.mode, "mirror", "live fetch is the hub's alone");
  assert.deepEqual(JSON.parse(kp.args.credential as string), { password: "pw" });
  const kpBad = buildSourceAdd(draft({ provider: "keepassxc", way: "keepass_file", machine_pool: [NODE_A], node_paths: { [NODE_A]: "/x/notes.txt" } }));
  assert.ok(!kpBad.ok && kpBad.problems[`path:${NODE_A}`] === "A .kdbx file" && kpBad.problems.password);
  assert.deepEqual((buildSourceAdd(draft({ way: "op_desktop" })) as { problems: unknown }).problems, { machine_pool: "Pick a machine" }, "a machine source names a machine");
  const desk = buildSourceAdd(draft({ way: "op_desktop", machine_pool: [NODE_A] }));
  assert.ok(desk.ok);
  assert.equal(desk.args.credential, undefined, "it unlocks on its machine: nothing to seal");
  // No setting's key names a secret (the hub refuses one), and no setting holds a value typed as a secret.
  for (const built of [op, bw, kp, desk]) {
    if (!built.ok) continue;
    const settings = { ...(built.args.settings as Record<string, string> | undefined) };
    for (const k of Object.keys(settings)) assert.ok(!/password|passphrase|secret|token|credential|api_key|apikey|private_key|otp/.test(k), k);
    for (const v of Object.values(settings)) assert.ok(![token, "s3", "pw pw", "pw"].includes(v), "no secret in a setting");
  }
  assert.ok(!buildSourceAdd(draft({ allow_domains: ["github.com", "nope"], secrets: { token } })).ok);
});

test("a login edited here is sealed whole as v2, its one-time code key asked again when it has one", () => {
  const pw = j("correct", "-horse-", "battery");
  const ok = buildLoginEdit({ username: " ops@example.com ", password: pw, urls: "github.com/login\nhttps://gist.github.com, github.com/login" });
  assert.ok(ok.ok);
  assert.deepEqual(JSON.parse(ok.value), { v: 2, kind: "password", username: "ops@example.com", password: pw, urls: ["https://github.com/login", "https://gist.github.com"] });
  assert.deepEqual(buildLoginEdit({ username: "x", password: "" }), { ok: false, problems: { password: "Required" } });
  // A login that keeps a code key: left blank, the key is left out (the hub carries the kept one over, VS-1R2).
  const keepCode = buildLoginEdit({ password: pw });
  assert.ok(keepCode.ok);
  assert.ok(!("totp_uri" in JSON.parse(keepCode.value)), "a blank code key is never sent as an empty one");
  const seed = j("JBSW", "Y3DP", "EHPK", "3PXP");
  const withCode = buildLoginEdit({ username: "me", password: pw, totp: seed });
  assert.ok(withCode.ok);
  assert.match(JSON.parse(withCode.value).totp_uri, /^otpauth:\/\/totp\/me\?secret=JBSWY3DPEHPK3PXP$/);
  assert.ok(!buildLoginEdit({ password: pw, urls: "not a host" }).ok);
});

// ---- VS-3 Step 4 (Review 1 #49936, Audit #49943) ----

test("P1-1: an explicit Ask each time on a Blanket source's login is the owner's word, read back as kept", () => {
  // No policy kept: the source's Blanket stands for the Assistant (VS-1 Review 2).
  assert.equal(loginPolicyFor([], "1p/github", "blanket").assistant.mode, "blanket");
  // The owner turns it to Ask each time: once the hub keeps that policy, it is read so, whatever the source says.
  const kept = [{ secret: "1p/github", assistant: { mode: "ask_each_time" }, projects: {}, allow_projects_list: true }];
  assert.equal(loginPolicyFor(kept, "1p/github", "blanket").assistant.mode, "ask_each_time");
  // With a domain narrowing beside it, the same.
  assert.equal(loginPolicyFor([{ ...kept[0], allow_domains: ["github.com"] }], "1p/github", "blanket").assistant.mode, "ask_each_time");
  // Another login's policy never stands in for this one's.
  assert.equal(loginPolicyFor([{ ...kept[0], secret: "1p/other" }], "1p/github", "blanket").assistant.mode, "blanket");
});

test("P1-2: each way's credential, from the fields it asks for; the way read back from a kept source", () => {
  const tok = j("tok", "-en");
  const dls = j("dls_", "0123abcd", "_payload");
  const cases: Array<[ConnectWay, Record<string, string>, string | undefined]> = [
    ["op_service", { token: ` ${tok} ` }, tok],
    ["proton_pat", { token: tok }, tok],
    ["keeper_ksm", { token: tok }, tok],
    ["dashlane_service", { token: ` ${dls} ` }, dls],
    ["bw_secrets", { token: tok }, JSON.stringify({ access_token: tok })],
    ["bw_api_key", { client_id: "user.a", client_secret: "s", master_password: "m p" }, JSON.stringify({ client_id: "user.a", client_secret: "s", master_password: "m p" })],
    ["keepass_file", { password: "pw" }, JSON.stringify({ password: "pw" })],
    ["op_desktop", {}, undefined],
    ["dashlane_touch", {}, undefined],
  ];
  for (const [way, secrets, want] of cases) {
    const got = buildCredential(way, secrets);
    assert.deepEqual(got.problems, {}, way);
    assert.equal(got.credential, want, way);
    assert.equal(wayHasCredential(way), want !== undefined, `${way} keeps a credential`);
  }
  assert.deepEqual(buildCredential("bw_api_key", { client_id: "user.a" }).problems, { client_secret: "Required", master_password: "Required" });
  assert.deepEqual(buildCredential("keepass_file", {}).problems, { password: "A password or a key file" });
  assert.deepEqual(buildCredential("keepass_file", {}, true), { problems: {} }, "a key file alone opens it: nothing to seal");
  assert.ok(CREDENTIAL_FIELDS.bw_api_key.find((f) => f.key === "client_id")?.plain, "the client id is no secret field of its own");
  const of = (provider: string, settings: Record<string, string>, locality = "hub") => wayOfSource({ provider, settings, locality } as never);
  assert.equal(of("bitwarden", { auth: "secrets_manager" }), "bw_secrets");
  assert.equal(of("bitwarden", { auth: "api_key" }), "bw_api_key");
  assert.equal(of("onepassword", { mode: "desktop" }, "machine_pool"), "op_desktop");
  assert.equal(of("onepassword", { mode: "service_account" }), "op_service");
  assert.equal(of("dashlane", { mode: "touch_id" }, "machine_pool"), "dashlane_touch");
  assert.equal(of("dashlane", {}), "dashlane_service");
  assert.equal(of("keepassxc", {}, "machine_pool"), "keepass_file");
  // Every way the wizard sets up is read back as itself from what it sent.
  for (const [provider, ways] of Object.entries({ onepassword: ["op_service", "op_desktop"], bitwarden: ["bw_api_key", "bw_secrets"], dashlane: ["dashlane_service", "dashlane_touch"] }))
    for (const way of ways) {
      const built = buildSourceAdd(draft({ provider: provider as never, way: way as ConnectWay, machine_pool: [NODE_A], secrets: { token: way === "dashlane_service" ? dls : "t", client_id: "c", client_secret: "s", master_password: "m" } }));
      assert.ok(built.ok, way);
      assert.equal(wayOfSource({ provider, settings: built.args.settings ?? {}, locality: built.args.locality } as never), way, `${way} round-trips`);
    }
});

test("P2-1: a machine let go takes its own settings with it; none left empty", () => {
  const B = "nod_01M9LAB0STUD10L1NUX0000001";
  const kept = { [NODE_A]: { database_path: "/Users/a/V.kdbx" }, [B]: { database_path: "/home/a/V.kdbx" } };
  assert.deepEqual(pruneNodeSettings(kept, [NODE_A]), { [NODE_A]: { database_path: "/Users/a/V.kdbx" } });
  assert.deepEqual(pruneNodeSettings({ [NODE_A]: { database_path: "" } }, [NODE_A]), {}, "an emptied machine keeps no map");
  assert.deepEqual(pruneNodeSettings(kept, []), {});
});

test("P2-2: Direction is locked read only for Apple Passwords, or once a manager said it writes nothing back", () => {
  const src = (over: Record<string, unknown>) => sourcesOf([{ id: "vs_k1", provider: "keepassxc", label: "K", machine_pool: [NODE_A], direction: "two_way", ...over }])[0]!;
  const apple = (over: Record<string, unknown>) => src({ id: "vs_a1", provider: "apple_passwords", ...over });
  for (const mode of ["bridge", "export"]) {
    assert.ok(directionLocked(apple({ settings: { mode } })), `${mode}: never written back`);
    assert.ok(directionLocked(apple({ settings: { mode }, status: { last_pull_at: NOW, supports_writeback: true } })), `${mode}: nor on the word of a machine not updated yet`);
    assert.ok(!sourceWritesBack(apple({ settings: { mode } })), `${mode}: a source kept two-way from before is pull only`);
  }
  assert.ok(!directionLocked(src({})));
  assert.ok(!directionLocked(src({ status: { supports_writeback: false } })), "never locked before a pull has said so");
  assert.ok(directionLocked(src({ status: { last_pull_at: NOW, supports_writeback: false } })), "a pull that said read only locks it");
  assert.ok(!directionLocked(src({ status: { last_pull_at: NOW, supports_writeback: true } })));
  assert.ok(sourceWritesBack(src({})));
  assert.ok(!sourceWritesBack(src({ direction: "pull_only" })));
  assert.ok(!sourceWritesBack(null));
});

test("P2-3: a manager's readiness reads the hub's own probe; never a green Cloud 24/7 on an adapter not there yet", () => {
  const name = (id: string | undefined) => (id === NODE_A ? "MacBook Pro" : "A machine");
  const words = (c: Array<{ words: string; tone?: string }>) => c.map((x) => `${x.words}${x.tone ? `/${x.tone}` : ""}`);
  assert.deepEqual(words(readinessChips("proton_pass", null, name)), ["Cloud 24/7"], "before the probe answers");
  assert.deepEqual(words(readinessChips("proton_pass", probesOf({ found: [{ provider: "proton_pass", state: "not_yet_implemented" }] }), name)), ["Not available yet/quiet"]);
  assert.deepEqual(words(readinessChips("proton_pass", probesOf({ found: [{ provider: "proton_pass", state: "ready" }] }), name)), ["Cloud 24/7/ok"]);
  // 1Password's hub ready and its desktop app locked on the Mac: no red unlock beside a ready cloud way.
  const op = probesOf({ found: [{ provider: "onepassword", state: "ready" }, { provider: "onepassword", state: "locked", node: NODE_A }] });
  assert.deepEqual(words(readinessChips("onepassword", op, name)), ["Cloud 24/7/ok"]);
  const opMac = probesOf({ found: [{ provider: "onepassword", state: "not_yet_implemented" }, { provider: "onepassword", state: "ready", node: NODE_A }] });
  assert.deepEqual(words(readinessChips("onepassword", opMac, name)), ["Not available yet/quiet", "Ready/ok", "MacBook Pro/quiet"]);
  const apw = probesOf({ probes: [{ provider: "apple_passwords", state: "not_yet_implemented", node: NODE_A }] });
  assert.deepEqual(words(readinessChips("apple_passwords", apw, name)), ["Not available yet/quiet"], "the spec's `probes` shape read too");
  assert.deepEqual(words(readinessChips("apple_passwords", probesOf({ found: [{ provider: "apple_passwords", state: "locked", node: NODE_A }] }), name)), ["Needs unlock/fault"]);
});

test("M8, M6, M9, health: live fetch keeps nothing on disconnect; a daily hour kept; a sync already running said quietly", () => {
  const [jit, mirror] = sourcesOf([
    { id: "vs_j1", provider: "proton_pass", label: "J", locality: "hub", mode: "jit_metadata" },
    { id: "vs_m1", provider: "proton_pass", label: "M", locality: "hub", status: { last_pull_at: NOW, pending_writebacks: 2 } },
  ]);
  assert.ok(!keepItemsAllowed(jit!));
  assert.ok(keepItemsAllowed(mirror!));
  assert.deepEqual(scheduleWith({ every: "daily", hour_utc: 3 }, "daily"), { every: "daily", hour_utc: 3 });
  assert.deepEqual(scheduleWith({ every: "daily", hour_utc: 3 }, "6h"), { every: "6h" });
  assert.equal(syncErrorWords("already_running"), "Already syncing");
  assert.ok(syncErrorQuiet("already_running") && !syncErrorQuiet("bad_credential"));
  assert.equal(syncErrorWords("constructor"), "Sync error", "an object's own keys are no codes");
  assert.equal(sourceHealth(mirror!), "pending", "never Synced beside write-backs waiting");
  const [c] = sourcesOf([{ id: "vs_c1", provider: "keeper", label: "C", locality: "hub", status: { last_pull_at: NOW, conflict_count: 1, pending_writebacks: 3 } }]);
  assert.equal(sourceHealth(c!), "conflicts", "never Synced beside a conflict");
});

test("Dashlane is read only, fetched live where the hub syncs it (VS-2F: its CLI never writes)", () => {
  const [dl] = sourcesOf([{ id: "vs_d1", provider: "dashlane", label: "D", locality: "hub", direction: "two_way", settings: { mode: "service_device" } }]);
  assert.ok(directionLocked(dl!), "never offered two-way");
  assert.ok(!sourceWritesBack(dl!));
  const built = buildSourceAdd(draft({ provider: "dashlane", way: "dashlane_service", direction: "two_way", mode: "jit_metadata", secrets: { token: j("dls_", "0123abcd", "_payload") } }));
  assert.ok(built.ok);
  assert.equal(built.args.direction, "pull_only");
  assert.equal(built.args.mode, "jit_metadata", "live fetch on the hub");
  const touch = buildSourceAdd(draft({ provider: "dashlane", way: "dashlane_touch", mode: "jit_metadata", machine_pool: [NODE_A] }));
  assert.ok(touch.ok);
  assert.equal(touch.args.mode, "mirror", "live fetch is the hub's alone");
});

// ---- VS-3 Step 4B: the merged provider contracts (VS-1R2 #50450, VS-2A..G) ----

test("VS-1R2: a synced login's own policy is let go with `clear`, and only then does it follow its source again", () => {
  const kept = [{ secret: "1p/github", assistant: { mode: "ask_each_time" }, projects: {}, allow_projects_list: true }];
  assert.ok(policyKept(kept, "1p/github"));
  assert.ok(!policyKept(kept, "1p/other") && !policyKept(undefined, "1p/github") && !policyKept([null], "1p/github"));
  const cleared = policyCleared("1p/github");
  assert.equal(cleared.clear, true, "sent as `clear: true`, or the hub keeps an ask-each-time of its own");
  assert.equal(cleared.secret, "1p/github");
  assert.deepEqual({ ...cleared, clear: undefined }, { ...loginPolicyFor([], "1p/github", null), clear: undefined }, "nothing else is granted with it");
  // An ordinary write never carries it, and what the row keeps is never read as one.
  assert.ok(!("clear" in loginPolicyFor(kept, "1p/github", "blanket")));
  assert.ok(!("clear" in loginPolicyFor([{ ...kept[0], clear: true }], "1p/github", "blanket")));
});

test("the catalog says what each approved adapter does: Keeper, Dashlane and Apple Passwords pull only, live fetch where the hub syncs", () => {
  const can = (p: keyof typeof PROVIDER_INFO) => [PROVIDER_INFO[p].writeback, PROVIDER_INFO[p].jit, PROVIDER_INFO[p].edits, PROVIDER_INFO[p].deletes];
  assert.deepEqual(can("keeper"), [false, true, "none", false], "ksm 1.5 has no way to write off its argument list (VS-2E)");
  assert.deepEqual(can("dashlane"), [false, true, "none", false], "dcli never writes (VS-2F)");
  assert.deepEqual(can("apple_passwords"), [false, false, "none", false], "no longer synced: nothing goes back");
  assert.deepEqual(can("onepassword"), [true, true, "none", true], "creates and archives, never an edit (VS-2B)");
  assert.deepEqual(can("proton_pass"), [true, true, "none", true]);
  assert.deepEqual(can("bitwarden"), [true, true, "all", true]);
  assert.deepEqual(can("keepassxc"), [true, false, "all", true]);
  assert.ok(!wayWritesBack("bitwarden", "bw_secrets"), "Secrets Manager is read only (VS-2C)");
  assert.ok(wayWritesBack("bitwarden", "bw_api_key"));
  for (const p of Object.values(PROVIDER_INFO)) {
    assert.match(p.mono, /^[A-Z0-9]{2}$/, `${p.id}: a monogram of two`);
    if (p.edits === "all" || !p.writeback) assert.equal(p.twoWay, undefined, `${p.id}: nothing to say of a two-way that is whole, or of none`);
    else assert.ok(p.twoWay && p.twoWay.length <= 100, `${p.id}: what goes back is said, briefly`);
  }
  const kp = buildSourceAdd(draft({ provider: "keeper", way: "keeper_ksm", direction: "two_way", mode: "jit_metadata", secrets: { token: j("eyJ", "ob3N0", "bmFtZSI6") } }));
  assert.ok(kp.ok);
  assert.equal(kp.args.direction, "pull_only");
  assert.equal(kp.args.mode, "jit_metadata");
  const bws = buildSourceAdd(draft({ provider: "bitwarden", way: "bw_secrets", direction: "two_way", secrets: { token: "t" } }));
  assert.ok(bws.ok);
  assert.equal(bws.args.direction, "pull_only");
});

test("a change its manager would refuse is never offered: edits, deletes and a conflict's push by source", () => {
  const src = (provider: string, over: Record<string, unknown> = {}) => sourcesOf([{ id: "vs_a1", provider, label: "A", locality: "hub", direction: "two_way", ...over }])[0]!;
  assert.equal(loginEdits(src("bitwarden")), "all");
  assert.equal(loginEdits(src("onepassword")), "none", "an edit would wipe a passkey: made in 1Password");
  assert.equal(loginEdits(src("proton_pass")), "none");
  assert.equal(loginEdits(src("apple_passwords", { locality: "machine_pool", machine_pool: [NODE_A] })), "none", "made in Apple Passwords");
  assert.equal(loginEdits(src("bitwarden", { direction: "pull_only" })), "none");
  assert.equal(loginEdits(src("bitwarden", { mode: "jit_metadata" })), "none", "a live-fetched value was never here");
  assert.equal(loginEdits(src("bitwarden", { settings: { auth: "secrets_manager" } })), "none");
  assert.equal(loginEdits(null), "none");
  assert.ok(fromManager({ source_id: "vs_a" }) && fromManager({ provenance_unread: true }) && !fromManager({}), "one whose source could not be read is still its manager's");
  assert.ok(loginDeletes(src("onepassword")) && loginDeletes(src("bitwarden")));
  assert.ok(!loginDeletes(src("apple_passwords")) && !loginDeletes(src("keeper")) && !loginDeletes(src("onepassword", { direction: "pull_only" })));
  assert.ok(conflictPushes(src("bitwarden"), {}));
  assert.ok(!conflictPushes(src("onepassword"), {}), "over 1Password's own: refused there");
  assert.ok(conflictPushes(src("onepassword"), { upstream_deleted: true }), "one gone is made again, whole");
  assert.ok(!conflictPushes(src("keeper"), { upstream_deleted: true }) && !conflictPushes(null, {}));
  assert.ok(directionLocked(src("bitwarden", { settings: { auth: "secrets_manager" } })));
  assert.ok(directionLocked(src("keeper")));
});

test("Apple Passwords connects no way any more; a source and logins kept from before still read as what they are", () => {
  assert.deepEqual(CONNECT_WAYS.apple_passwords, []);
  for (const p of VAULT_PROVIDERS) assert.equal(CONNECT_WAYS[p].length > 0, p !== "apple_passwords", `${p}: every other manager still connects`);
  for (const settings of [{ mode: "bridge", unattended_unlock: "on" }, { mode: "export", export_path: "/Users/me/Passwords.csv" }, {}]) {
    const kept = sourcesOf([{ id: "vs_a1", provider: "apple_passwords", label: "Apple Passwords", locality: "machine_pool", machine_pool: [NODE_A], direction: "two_way", settings, scope: { vaults: ["Family"], allow_domains: ["github.com"] }, status: { halted: true, last_error_code: "bad_credential" } }])[0]!;
    assert.ok(kept, "read from the workspace's row");
    const way = wayOfSource(kept);
    assert.equal(way, null);
    assert.ok(!wayHasCredential(way) && !credentialFixes(kept), "no credential is asked for");
    assert.ok(!wayWritesBack("apple_passwords", way) && directionLocked(kept) && !sourceWritesBack(kept), "nothing goes back");
    assert.equal(scopeNameProblem(way, "Family"), "", "a name it kept is no problem");
    assert.ok(machineTakes(way, true) && !machineTakes(way, false), "still a Mac's");
    assert.ok(keepItemsAllowed(kept), "and its logins may stay as it is let go");
  }
  assert.equal(PROVIDER_INFO[providerOfName("apw/github")!].name, "Apple Passwords");
  assert.equal(syncErrorWords("apple_passwords_removed"), "No longer supported");
});

test("Keeper and Dashlane: the credential and the folder each takes, checked before they are sent", () => {
  assert.deepEqual(buildCredential("keeper_ksm", { token: j("US:", "one-time") }).problems, { token: "That is a one-time token. Paste the config" });
  assert.equal(buildCredential("keeper_ksm", { token: j("eyJ", "abc=") }).credential, j("eyJ", "abc="));
  const key = j("dls_", "0123abcd", "_pay_load");
  assert.equal(buildCredential("dashlane_service", { token: `\n${key} ` }).credential, key);
  for (const bad of [`export DASHLANE_SERVICE_DEVICE_KEYS=${key}`, `{"token":"${key}"}`, "dls_", "plain"]) assert.deepEqual(buildCredential("dashlane_service", { token: bad }).problems, { token: "Paste the dls_… value only" }, bad.slice(0, 12));
  assert.deepEqual(SCOPE_FIELDS.keeper_ksm, { name: "Shared folders", hint: "Shared Folder UID" });
  assert.equal(scopeNameProblem("keeper_ksm", "Engineering logins"), "Use the folder's UID, not its name");
  assert.equal(scopeNameProblem("keeper_ksm", "AbC-dEf_0123456789xyzQ"), "");
  assert.equal(scopeNameProblem("op_service", "Engineering logins"), "");
  const named = buildSourceAdd(draft({ provider: "keeper", way: "keeper_ksm", vaults: ["Work stuff"], secrets: { token: "eyJhIjoxfQ" } }));
  assert.ok(!named.ok && named.problems.vaults);
  // Touch ID on a Mac alone; a service device never on one.
  assert.ok(machineTakes("dashlane_touch", true) && !machineTakes("dashlane_touch", false));
  assert.ok(!machineTakes("dashlane_service", true) && machineTakes("dashlane_service", false));
  assert.ok(machineTakes("keepass_file", false) && machineTakes("op_desktop", true));
});

test("why a source is not disconnected with its logins kept is known by the hub's very words", () => {
  const hub = readFileSync(new URL("../../../../crates/proto/src/vault.rs", import.meta.url), "utf8");
  assert.ok(hub.includes(`pub const KEEP_LOGINS_UNREAD: &str = ${JSON.stringify(KEEP_LOGINS_UNREAD)};`));
});

test("the adapters' own error codes and the hub's missing CLI are said in words", () => {
  for (const code of ["not_yet_implemented", "provider_unavailable", "provider_locked", "needs_permission", "bad_credential", "not_found", "read_only", "invalid", "timed_out", "provider_error", "machine_away", "mass_tombstone_guard", "credential_missing", "credential_incomplete", "op_edit_unsafe_passkeys", "apw_password_only_writeback", "apple_passwords_removed", "server_url_https_required", "kdbx_inconsistent", "pass_cli_cannot_write_notes", "pass_cli_cannot_update_secret_fields", "pass_cli_cannot_remove_urls", "server_unreachable", "share_not_found", "ambiguous_item_id", "unknown_vault", "url_with_comma", "pull_incomplete"]) assert.notEqual(syncErrorWords(code), "Sync error", code);
  assert.equal(syncErrorWords("server_unreachable"), "Server not reachable");
  assert.equal(syncErrorWords("pass_cli_cannot_update_secret_fields"), "Passwords and notes can't sync back");
  assert.equal(syncErrorWords("pass_cli_cannot_remove_urls"), "Removing websites can't sync back");
  assert.equal(syncErrorWords("share_not_found"), "Vault access changed");
  assert.equal(syncErrorWords("unknown_vault"), "Vault access changed", "said as the same trouble it is");
  assert.equal(syncErrorWords("url_with_comma"), "Website addresses can't contain commas");
  assert.equal(syncErrorWords("ambiguous_item_id"), "Duplicate login ID");
  assert.equal(syncErrorWords("server_url_https_required"), "Server URL must use HTTPS");
  assert.equal(syncErrorWords("kdbx_inconsistent"), "Database could not be saved safely");
  const chips = readinessChips("keeper", probesOf({ found: [{ provider: "keeper", state: "missing" }] }), () => "");
  assert.deepEqual(chips, [{ words: "Cloud 24/7", tone: "quiet" }, { words: "Setup required", tone: "quiet" }], "never a ready-looking Cloud 24/7 over a CLI that is not there");
});

// ---- What the vault's screens say (VS-3R) ----

const ent = (e: Partial<VaultEntry> & { name: string }): VaultEntry => ({ kind: "password", label: null, meta: null, policy: null, ...e }) as VaultEntry;

test("an entry reads as a person would say it: its label, whose it is, where or until when; never its slug", () => {
  const login = ent({ name: "1p/engineering/github", label: "GitHub", source_id: "vs_a", provider: "onepassword", meta: { username: "alex@example.com", urls: ["https://github.com/login"], domains: ["github.com"], has_totp: true } });
  assert.equal(entryTitle(login), "GitHub");
  assert.deepEqual(entryFacts(login), { account: "alex@example.com", detail: "github.com", code: true });
  assert.equal(entryLine(login), "alex@example.com");
  assert.equal(entryLine(ent({ name: "x", meta: { urls: ["https://example.org"] } })), "example.org", "no username: where it is used");
  assert.equal(entryTitle(ent({ name: "1p/engineering/figma", source_id: "vs_a", provider: "onepassword" })), "figma", "a synced one with no label: its own last part");
  assert.equal(entryTitle(ent({ name: "STRIPE_SECRET_KEY", kind: "api_key" })), "STRIPE_SECRET_KEY", "one kept by hand: as it was typed");
  const card = ent({ name: "TRAVEL_CARD", kind: "card", label: "Travel card", meta: { brand: "visa", last4: "4242", exp_month: 4, exp_year: 2029, cardholder: "Alex" } });
  assert.deepEqual(entryFacts(card), { account: "Visa 4242", detail: "04/29", code: false });
  assert.deepEqual(entryFacts(ent({ name: "C", kind: "card" })), { account: "", detail: "", code: false }, "a card told nothing of says nothing");
  assert.deepEqual(entryFacts(ent({ name: "T", kind: "totp", meta: { issuer: "AWS", account: "root", digits: 6, period: 30 } })), { account: "root", detail: "One-time code", code: false });
  assert.deepEqual(entryFacts(ent({ name: "K", kind: "api_key" })), { account: "", detail: "API key", code: false });
  const sorted = [ent({ name: "b", label: "Zed" }), ent({ name: "a", label: "github" }), ent({ name: "c", label: "Figma" }), ent({ name: "d", label: "GitHub 2" })].sort(byTitle).map((e) => entryTitle(e));
  assert.deepEqual(sorted, ["Figma", "github", "GitHub 2", "Zed"]);
});

test("every kind stands under one tab of its own, and under All", () => {
  const tabs = ["passwords", "cards", "keys"] as const;
  for (const kind of ["password", "card", "totp", "api_key", "custom", "generic"] as const) {
    assert.equal(tabs.filter((t) => entryInTab({ kind }, t)).length, 1, kind);
    assert.ok(entryInTab({ kind }, "all"));
  }
  assert.ok(entryInTab({ kind: "totp" }, "keys") && entryInTab({ kind: "custom" }, "keys"));
  assert.deepEqual(ACCESS_WORDS, { ask_each_time: "Ask each time", blanket: "Always allow" });
});

test("a source asks for its owner only when something waits on them, and says what fixes it", () => {
  const T = 1_800_000_000_000;
  const of = (status: Record<string, unknown>, more: Record<string, unknown> = {}) => sourcesOf([{ id: "vs_a", provider: "bitwarden", label: "Home", locality: "hub", settings: { auth: "api_key" }, status: { last_pull_at: T - 60_000, ...status }, ...more }])[0]!;
  const said = (status: Record<string, unknown>, more?: Record<string, unknown>) => ((n) => n && [n.words, n.act])(sourceNeed(of(status, more), T));
  assert.equal(said({}), null);
  assert.equal(said({ consecutive_failures: 2, last_error_code: "network" }), null, "the hub tries again by itself");
  assert.deepEqual(said({ consecutive_failures: 3, last_error_code: "network" }), ["Network error", "review"]);
  assert.deepEqual(said({ halted: true, last_error_code: "bad_credential" }), ["Sign-in refused", "credential"]);
  // As the hub writes it (`vault_sync.rs`): the pull went well, so nothing is halted and nothing failed.
  assert.deepEqual(said({ halted: false, consecutive_failures: 0, last_error_code: "mass_tombstone_guard" }), ["Mass removal held", "review"]);
  assert.deepEqual(said({ halted: false, last_error_code: "mass_tombstone_guard", conflict_count: 2 }), ["Mass removal held", "review"], "before a conflict: a sync would settle it for good");
  assert.equal(said({ last_error_code: "mass_tombstone_guard" }, { paused: true }), null);
  assert.deepEqual(said({ halted: true }), ["Action needed", "review"]);
  assert.deepEqual(said({ conflict_count: 1 }), ["1 conflict", "conflicts"]);
  assert.deepEqual(said({ conflict_count: 2 }), ["2 conflicts", "conflicts"]);
  assert.deepEqual(said({ failed_writebacks: 1 }), ["1 change not sent", "review"]);
  assert.equal(said({ pull_behind_since: T - 3_600_000 }), null, "an hour late is not the owner's to mind");
  assert.deepEqual(said({ pull_behind_since: T - 2 * 86_400_000 }), ["Behind 2d", "review"]);
  assert.equal(said({ halted: true, last_error_code: "bad_credential" }, { paused: true }), null, "a paused source waits on nobody");
  // A credential the source has not got, or only part of (VS-1R3), is mended as one refused is.
  for (const code of ["credential_missing", "credential_incomplete"]) assert.equal(said({ halted: true, last_error_code: code })?.[1], "credential", code);
  assert.equal(said({ halted: true, last_error_code: "op_edit_unsafe_passkeys" })?.[1], "review", "no credential mends a change its manager will not take");
  // A way that unlocks on its machine has no credential to renew.
  const apple = sourcesOf([{ id: "vs_b", provider: "apple_passwords", label: "Apple", locality: "machine_pool", settings: { mode: "bridge" }, status: { halted: true, last_error_code: "bad_credential" } }])[0]!;
  assert.equal(credentialFixes(apple), false);
  assert.equal(sourceNeed(apple, T)?.act, "review");
  assert.deepEqual(sourceNeeds([of({ conflict_count: 1 }), apple, of({})], T).map((n) => n.source.id), ["vs_b", "vs_a"], "those held first");
  const guarded = of({ last_error_code: "mass_tombstone_guard" }, { id: "vs_c" });
  assert.deepEqual(sourceNeeds([of({ conflict_count: 1 }), guarded], T).map((n) => n.source.id), ["vs_c", "vs_a"], "a removal held stands with them");
});

test("a source with what the hub could not read never reads Synced, and says how many logins where the list has them", () => {
  const T = 1_800_000_000_000;
  // As the hub writes it (`vault_sync.rs`): the pull went well but for what it could not read.
  const of = (status: Record<string, unknown> = {}, more: Record<string, unknown> = {}) => sourcesOf([{ id: "vs_a", provider: "bitwarden", label: "Home", locality: "hub", settings: { auth: "api_key" }, status: { last_pull_at: T - 60_000, halted: false, consecutive_failures: 0, last_error_code: "store_failed", ...status }, ...more }])[0]!;
  const said = (s: ReturnType<typeof of>, unread?: number | null) => ((n) => n && [n.words, n.act])(sourceNeed(s, T, unread));
  assert.equal(sourceHealth(of()), "unread");
  assert.deepEqual(said(of()), ["Pill Vault can't be read", "review"], "none known of its logins: it may be the vault itself");
  assert.deepEqual(said(of(), 1), ["1 login can't be read", "review"]);
  assert.deepEqual(said(of(), 3), ["3 logins can't be read", "review"]);
  assert.deepEqual(said(of({ consecutive_failures: 1 })), ["Pill Vault can't be read", "review"], "a pull that could not be kept says so at once");
  // The list on its way: a line that says nothing yet, never the general words and then the count.
  assert.deepEqual(said(of(), null), ["\u00a0", "review"]);
  assert.deepEqual(said(of({ halted: true, last_error_code: "bad_credential" }), null), ["Sign-in refused", "credential"], "what is known without it is said");
  assert.deepEqual(sourceNeeds([of()], T, null).map((x) => x.words), ["\u00a0"]);
  // What stops the source comes first; a login changed on both sides is on its page all the same.
  assert.deepEqual(said(of({ conflict_count: 2, failed_writebacks: 1 }), 1), ["1 login can't be read", "review"]);
  assert.equal(sourceHealth(of({ conflict_count: 2 })), "unread", "its page and its need say the same");
  assert.deepEqual(said(of({ halted: true, last_error_code: "bad_credential" }), 1), ["Sign-in refused", "credential"]);
  assert.deepEqual(said(of({ last_error_code: "mass_tombstone_guard" }), 1), ["Mass removal held", "review"]);
  assert.equal(said(of({}, { paused: true }), 1), null);
  assert.equal(sourceHealth(of({}, { paused: true })), "paused");
  // Of the hub's code alone: a login not read says nothing of a source whose last sync had none.
  assert.equal(said(of({ last_error_code: undefined }), 1), null);
  assert.equal(sourceErrorWords(of(), "network", 1), "Network error", "a sync's own answer is another's");
  assert.equal(faultBesideUnread(of()), null, "nothing else went wrong");

  // A change its manager refused in the same run has the one code: what is not read is told beside it, neither hiding the other.
  const refused = of({ last_error_code: "op_edit_unsafe_passkeys", failed_writebacks: 1, unread: true });
  assert.equal(sourceHealth(refused), "unread");
  assert.deepEqual(said(refused, 1), ["1 login can't be read", "review"]);
  assert.deepEqual(said(refused, null), ["\u00a0", "review"]);
  // What else is wrong is what the source would be at fault for without it, and why.
  const beside = (status: Record<string, unknown>, more?: Record<string, unknown>) => ((f) => f && [f.words, f.why])(faultBesideUnread(of({ unread: true, ...status }, more)));
  assert.equal(beside({ last_error_code: "needs_permission", pending_writebacks: 1 }), null, "refused, and still tried again: it is among those that wait");
  assert.deepEqual(beside({ last_error_code: "needs_permission", pending_writebacks: 1, failed_writebacks: 1 }), ["1 change not sent", "Permission needed"], "given up on");
  assert.deepEqual(beside({ last_error_code: "op_edit_unsafe_passkeys", failed_writebacks: 2 }), ["2 changes not sent", "Edit could remove a passkey"]);
  assert.deepEqual(beside({ last_error_code: "network", consecutive_failures: 2 }), ["Retrying", "Network error"], "its pulls fail");
  assert.deepEqual(beside({ last_error_code: "network", consecutive_failures: 2, failed_writebacks: 1 }), ["Retrying", "Network error"], "the reason is the pull's, never the change's");
  assert.deepEqual(beside({ last_error_code: "machine_away", due_when_online: true, pull_behind_since: T }), ["Behind", "Machine offline"], "its machine is away");
  assert.equal(beside({ last_error_code: undefined, failed_writebacks: 1 }), null, "no reason to say");
  assert.equal(beside({ failed_writebacks: 1 }), null, "the one code says what is not read");
  assert.equal(beside({ last_error_code: "needs_permission", failed_writebacks: 1 }, { paused: true }), null);
  assert.equal(faultBesideUnread(of({ last_error_code: "needs_permission", failed_writebacks: 1 })), null, "with all of it read, its one need says it");
  assert.deepEqual(said(of({ last_error_code: undefined, unread: true }), 1), ["1 login can't be read", "review"], "found by no pull yet");
  // What stops the source still comes first, in its own words, and is not said twice.
  const halted = of({ halted: true, last_error_code: "bad_credential", unread: true });
  assert.deepEqual([said(halted, 1), faultBesideUnread(halted)], [["Sign-in refused", "credential"], null]);
  assert.deepEqual(said(of({ last_error_code: "mass_tombstone_guard", unread: true }), 1), ["Mass removal held", "review"]);
  // An older hub says it by its code alone.
  assert.deepEqual([sourceHealth(of({ last_error_code: "op_edit_unsafe_passkeys", failed_writebacks: 1 })), sourceHealth(of())], ["failing", "unread"]);
  assert.equal(syncErrorWords("store_failed"), "Pill Vault can't be read");

  // By the hub's own rule (`may_be_of`): its source's, or, that not known, any source's of its manager, or of every one.
  const [a, b, c] = [of(), of({}, { id: "vs_b" }), of({}, { id: "vs_c", provider: "onepassword" })];
  const known = { source_id: "vs_a", provider: "bitwarden", provenance_unread: true } as const, same = { provider: "bitwarden", provenance_unread: true } as const, none = { provenance_unread: true } as const;
  const may = (e: Parameters<typeof unreadMayBeOf>[0]) => [a, b, c].map((s) => unreadMayBeOf(e, s));
  assert.deepEqual(may(known), [true, false, false], "its source known: that one's alone");
  assert.deepEqual(may(same), [true, true, false], "its manager alone known: either of that manager's, never another's");
  assert.deepEqual(may(none), [true, true, true], "neither known: it may be any's");
  assert.deepEqual(may({ source_id: "vs_gone", provider: "bitwarden", provenance_unread: true }), [false, false, false], "a source no longer here: no other's");
  assert.deepEqual(may({ source_id: "vs_a", provider: "bitwarden" }), [false, false, false], "one that was read is counted for none");
  const n = unreadBySource([known, known, same, { source_id: "vs_a", provider: "bitwarden" }], [a, b, c]);
  assert.deepEqual([...n], [["vs_a", 3], ["vs_b", 1]], "a source with none is not in it");
  assert.deepEqual(sourceNeeds([a, b, c], T, n).map((x) => x.words), ["3 logins can't be read", "1 login can't be read", "Pill Vault can't be read"]);
});

test("a source changed since its sync failed is never Synced before one goes through", () => {
  const T = 1_800_000_000_000;
  const of = (status: Record<string, unknown>, more: Record<string, unknown> = {}) => sourcesOf([{ id: "vs_a", provider: "bitwarden", label: "Home", locality: "hub", settings: { auth: "api_key" }, status: { last_pull_at: T - 60_000, ...status }, ...more }])[0]!;
  const need = (s: ReturnType<typeof of>) => ((n) => n && [n.words, n.act])(sourceNeed(s, T));
  // As the hub leaves one given a new credential or another filter: its hold lifted, its code kept.
  for (const code of ["bad_credential", "needs_permission", "source_key_missing", "share_not_found", "provider_locked"]) {
    const auto = of({ last_error_code: code });
    assert.equal(sourceHealth(auto), "failing", code);
    assert.equal(need(auto), null, `${code}: tried again by itself`);
    const manual = of({ last_error_code: code }, { schedule: { every: "manual" } });
    assert.equal(sourceHealth(manual), "failing", code);
    assert.deepEqual(need(manual), [syncErrorWords(code), "review"], `${code}: only a sync tells`);
    assert.equal(sourceHealth({ ...manual, paused: true }), "paused", code);
  }
  // Once one goes through, the code is gone.
  assert.equal(sourceHealth(of({})), "synced");
  assert.equal(need(of({}, { schedule: { every: "manual" } })), null);
  // Never synced yet is said as that, and a change on its way as before.
  assert.equal(sourceHealth(of({ last_pull_at: undefined, last_error_code: "bad_credential" })), "never");
  assert.equal(sourceHealth(of({ last_error_code: "rate_limited", pending_writebacks: 1 })), "pending");
  // Moved to where its manager runs, it is in the wrong place no more, and has yet to sync there.
  const moved = of({ last_error_code: "locality_mismatch" }, { schedule: { every: "manual" } });
  assert.deepEqual([sourceHealth(moved), need(moved)], ["never", null]);
});

test("a source kept where its manager does not run says where it does, on the hub's word alone, and moves there", () => {
  const T = 1_800_000_000_000;
  const stuck = { halted: true, consecutive_failures: 1, last_error_code: "locality_mismatch" };
  const of = (provider: string, locality: string, more: Record<string, unknown> = {}) => sourcesOf([{ id: "vs_a", provider, label: "S", locality, status: stuck, ...more }])[0]!;
  assert.equal(syncErrorWords("locality_mismatch"), "Wrong place to sync");
  for (const [provider, locality, to, words] of [
    ["bitwarden", "machine_pool", "hub", "Only syncs in the cloud"],
    ["proton_pass", "machine_pool", "hub", "Only syncs in the cloud"],
    ["keeper", "machine_pool", "hub", "Only syncs in the cloud"],
    ["apple_passwords", "hub", "machine_pool", "Only syncs on a Mac"],
    ["keepassxc", "hub", "machine_pool", "Only syncs on a machine"],
  ] as const) {
    const s = of(provider, locality);
    assert.equal(misplacedTo(s), to, provider);
    assert.equal(sourceErrorWords(s), words, provider);
    assert.deepEqual(((n) => n && [n.words, n.act])(sourceNeed(s, T)), [words, "move"], provider);
    // Moved, the code still kept until its next sync: no longer said.
    const moved = { ...s, ...moveSource(s, to, ["nod_a"]), status: { ...s.status, halted: false, consecutive_failures: 0 } };
    assert.equal(misplacedTo(moved), null, provider);
    assert.equal(sourceHealth(moved), "never", provider);
    assert.equal(sourceNeed(moved, T), null, provider);
    assert.deepEqual(moveSource(moved, to), {}, "moved already, from another device: nothing more is sent");
  }
  // A change that leaves it where it is lifts the hub's hold until its next try (an older hub's, a rename too), and mends nothing.
  const renamed = of("bitwarden", "machine_pool", { status: { last_error_code: "locality_mismatch" } });
  assert.equal(sourceHealth(renamed), "halted");
  assert.equal(nextSyncWords(renamed, T), "On hold");
  assert.equal(sourceNeed({ ...renamed, paused: true }, T), null, "a paused source waits on nobody");
  // Not one the hub has not said it of, nor one that runs on both: its word stands, and there is nowhere to move it.
  assert.equal(misplacedTo(of("bitwarden", "machine_pool", { status: {} })), null);
  assert.equal(misplacedTo(of("onepassword", "hub")), null);
  assert.deepEqual(((n) => n && [n.words, n.act])(sourceNeed(of("onepassword", "hub"), T)), ["Wrong place to sync", "review"]);
  // To machines: those picked alone, each with its file, never live fetch (the hub refuses it there).
  const kpx = of("keepassxc", "hub", { mode: "jit_metadata", node_settings: { nod_old: { database_path: "/old.kdbx" } } });
  assert.deepEqual(moveSource(kpx, "machine_pool", ["nod_b"], { nod_b: " /b.kdbx ", nod_c: "/c.kdbx" }), { locality: "machine_pool", machine_pool: ["nod_b"], node_settings: { nod_b: { database_path: "/b.kdbx" } }, mode: "mirror" });
  assert.deepEqual(moveSource(of("bitwarden", "machine_pool", { machine_pool: ["nod_a"] }), "hub"), { locality: "hub" });
});

test("when it syncs next and synced last, and what its filter comes to, in a word or two", () => {
  const T = 1_800_000_000_000;
  const of = (status: Record<string, unknown>, more: Record<string, unknown> = {}) => sourcesOf([{ id: "vs_a", provider: "keepassxc", label: "K", locality: "machine_pool", schedule: { every: "daily", hour_utc: 6 }, status, ...more }])[0]!;
  assert.equal(nextSyncWords(of({ next_pull_at: T + 8 * 3_600_000 }), T), "In 8h");
  assert.equal(nextSyncWords(of({ next_pull_at: T - 1 }), T), "Soon");
  assert.equal(nextSyncWords(of({}), T), "Daily");
  assert.equal(nextSyncWords(of({}, { schedule: { every: "manual" } }), T), "Manual");
  assert.equal(nextSyncWords(of({ halted: true }), T), "On hold");
  assert.equal(nextSyncWords(of({ halted: true }, { paused: true }), T), "Paused");
  assert.equal(nextSyncWords(of({ due_when_online: true }), T), "When online");
  assert.equal(nextSyncWords(of({ due_when_online: true }), T, true), "Soon", "its machine is back: never said to be waited for");
  assert.deepEqual([undefined, T - 5_000, T - 12 * 60_000].map((x) => lastSyncWords(x, T)), ["Never", "Just now", "12m ago"]);
  assert.equal(websiteFilterWords({ vaults: ["A"], allow_domains: [], deny_domains: [] }), "");
  assert.equal(websiteFilterWords({ vaults: [], allow_domains: ["a.com", "b.com"], deny_domains: ["c.com"] }), "Only 2, Never 1");
});

test("a manager is said ready where it is; what is missing is said only where it was looked for", () => {
  const name = (id: string | undefined) => (id === "nod_m" ? "MacBook Pro" : "");
  const found = probesOf({ found: [{ provider: "apple_passwords", state: "ready", node: "nod_m" }, { provider: "onepassword", state: "ready" }, { provider: "keeper", state: "missing" }, { provider: "dashlane", state: "locked", node: "nod_m" }, { provider: "bitwarden", state: "constructor" }] });
  assert.equal(readyWords("apple_passwords", found, name), "Ready on MacBook Pro");
  assert.equal(readyWords("onepassword", found, name), "Cloud 24/7");
  for (const p of ["keeper", "dashlane", "proton_pass"] as const) assert.equal(readyWords(p, found, name), "", p);
  assert.equal(readyWords("apple_passwords", null, name), "");
  assert.deepEqual(probeOn("keeper", found), { words: "Needs setup", ok: false, missing: true });
  assert.deepEqual(probeOn("dashlane", found, "nod_m"), { words: "Needs unlock", ok: false });
  assert.deepEqual(probeOn("apple_passwords", found, "nod_m"), { words: "Ready", ok: true });
  assert.equal(probeOn("apple_passwords", found), null, "asked of the hub, a machine's answer is not the hub's");
  assert.equal(probeOn("bitwarden", found), null, "a state it does not know says nothing");
});

// ---- VS-3R r2 (Review 1 #54993) ----

test("P1-2: a mass removal held is never said Synced, and what a sync removed is always said", () => {
  const T = 1_800_000_000_000;
  // The hub's own status after a guarded pull: pulled just now, no failure, not halted, the code alone.
  const [s] = sourcesOf([{ id: "vs_a", provider: "onepassword", label: "Work", locality: "hub", status: { item_count: 318, last_pull_at: T - 60_000, halted: false, consecutive_failures: 0, last_error_code: "mass_tombstone_guard" } }]);
  assert.ok(massHeld(s!));
  assert.equal(sourceHealth(s!), "held");
  assert.equal(HEALTH_WORDS.held, "Mass removal held");
  assert.equal(sourceHealth({ ...s!, paused: true }), "paused");
  assert.ok(!massHeld(sourcesOf([{ id: "vs_b", provider: "bitwarden", status: { last_error_code: "network" } }])[0]!));
  assert.equal(syncedWords({ pulled: 12, tombstoned: 0, pushed: 0, failed: 0 }), "12 pulled");
  assert.equal(syncedWords({ pulled: 6, tombstoned: 312 }), "6 pulled, 312 removed");
  assert.equal(syncedWords({ pulled: 6, tombstoned: 1, pushed: 2, failed: 1 }), "6 pulled, 1 removed, 2 pushed, 1 not sent");
  assert.equal(syncedWords({ pushed: 0 }, "push"), "0 pushed");
  assert.equal(syncedWords(undefined), "0 pulled");
});

test("M1: an address a login has already goes back as it is; a new one may be this machine's own", () => {
  const pw = j("n3w-", "pass");
  const kept = ["http://localhost:8080/login", "http://nas:5000", "http://[fd00::1]/", "https://a.example/x,y"];
  const same = buildLoginEdit({ password: pw, urls: kept.join("\n") }, kept);
  assert.ok(same.ok, "a change of the password alone is never stopped by an address");
  assert.deepEqual(same.urls, kept, "never judged, cut or changed");
  const typed = buildLoginEdit({ password: pw, urls: "localhost:3000\n127.0.0.1\nhttp://router\ngithub.com" });
  assert.ok(typed.ok);
  assert.deepEqual(typed.urls, ["http://localhost:3000", "http://127.0.0.1", "http://router", "https://github.com"]);
  for (const bad of ["github", "not a host", "http://", "localhost.", "javascript:alert(1)"]) assert.equal(addressFromInput(bad), "", bad);
  const wrong = buildLoginEdit({ password: pw, urls: "http://localhost:8080/login\ngithub" }, kept);
  assert.ok(!wrong.ok && wrong.problems.urls === "Check github");
});

test("M2, M5: what a manager will not take back is never offered, and a login's direction says what goes back", () => {
  const src = (provider: string, over: Record<string, unknown> = {}) => sourcesOf([{ id: "vs_a1", provider, label: "A", locality: "hub", direction: "two_way", ...over }])[0]!;
  const apple = src("apple_passwords", { locality: "machine_pool", machine_pool: [NODE_A] });
  assert.ok(!conflictPushes(apple, {}) && !conflictPushes(apple, { upstream_deleted: true, kind: "password", meta: { username: "a" } as never }), "nothing goes back to Apple, nor is made there again");
  assert.ok(conflictPushes(src("onepassword"), { upstream_deleted: true, kind: "password", meta: { has_totp: true } as never }));
  assert.equal(loginDirection(src("bitwarden"), {}), "Two-way");
  assert.equal(loginDirection(apple, {}), "Pull only");
  assert.equal(loginDirection(src("onepassword"), {}), "Deletes only", "its edits stay in 1Password");
  assert.equal(loginDirection(src("proton_pass"), {}), "Deletes only");
  assert.equal(loginDirection(src("bitwarden"), { read_only: true }), "Pull only");
  assert.equal(loginDirection(src("bitwarden", { direction: "pull_only" }), {}), "Pull only");
  assert.equal(loginDirection(null, {}), "Pull only");
});

test("one source's conflicts are a filter of their own; a plain secret says nothing more of its kind", () => {
  const a = ent({ name: "1p/a", source_id: "vs_a", provider: "onepassword", sync_state: "conflict" });
  const b = ent({ name: "bw/b", source_id: "vs_b", provider: "bitwarden", sync_state: "conflict" });
  assert.deepEqual([a, b].filter((e) => entryInFilter(e, "conflicts:vs_a")).map((e) => e.name), ["1p/a"]);
  assert.ok(!entryInFilter({ ...a, sync_state: "synced" }, "conflicts:vs_a"));
  assert.equal(entryLine(ent({ name: "DEPLOY_NOTE", kind: "generic" })), "");
  assert.equal(entryLine(ent({ name: "K", kind: "api_key" })), "API key");
});

test("two versions of a login are compared by their whole addresses, never by the hub's registrable domains (r3 P2-B)", () => {
  const at = (urls: string[], more: object = {}) => entryAddresses({ meta: { urls, ...more } });
  assert.deepEqual(at(["https://accounts.google.com/"], { domains: ["google.com"] }), at(["accounts.google.com"]), "one subdomain, as each side keeps it");
  assert.notDeepEqual(at(["https://bank.example/login"]), at(["https://bank.example/signin"]), "a path tells two apart");
  assert.notDeepEqual(at(["https://accounts.google.com"]), at(["https://google.com"]), "and so does a subdomain");
  assert.deepEqual(at(["https://b.example/", "https://A.example"]), at(["https://a.example/", "https://b.example", "https://b.example/"]), "not the order they are kept in, nor one said twice");
  assert.deepEqual(entryAddresses({ meta: { url: "github.com/login" } }), ["https://github.com/login"], "a v1 login's one address");
  assert.deepEqual(at([["https://alex:pw", "bank.example/login?session=1#top"].join("@")]), ["https://bank.example/login"], "nothing of a sign-in is in it");
  assert.deepEqual(entryAddresses({}), []);
});

// ---- One an agent made (AVW-1, AVW-2) ----

const THR = "thr_01JD0000000000000000000001";
const THR_2 = "thr_01JD0000000000000000000002";
const PRJ = "prj_01JD0000000000000000000001";

test("who made an entry is read as the hub lists it; the owner's own, an older hub's and a shape not known say nothing", () => {
  const listed = { name: "ops/login", origin: "agent", created_by_thread: THR, created_by_project: PRJ, created_at: 1000, updated_by_kind: "owner", updated_at: 2000, owner: `project:${PRJ}`, history_count: 3 };
  assert.deepEqual(authorshipOf(listed), { origin: "agent", created_by_thread: THR, created_by_project: PRJ, created_at: 1000, updated_by_kind: "owner", updated_at: 2000, owner: `project:${PRJ}`, history_count: 3 });
  assert.deepEqual(authorshipOf({ name: "x", origin: "agent", created_by_thread: THR, updated_by_kind: "agent", updated_by_thread: THR_2, owner: "home" }), { origin: "agent", created_by_thread: THR, updated_by_kind: "agent", updated_by_thread: THR_2, owner: "home" }, "Home's has no project");
  assert.deepEqual(authorshipOf({ name: "x", version: 2 }), {}, "a hub from before it");
  assert.deepEqual(authorshipOf({ name: "x", owner: "workspace" }), { owner: "workspace" }, "the owner's own");
  assert.deepEqual(authorshipOf({ origin: "robot", created_by_thread: THR, owner: "everyone", history_count: -1 }), {});
  assert.deepEqual(authorshipOf({ origin: "agent", created_by_thread: "javascript:1", created_by_project: 7, updated_by_kind: "nobody", created_at: "x", history_count: 0 }), { origin: "agent" });
});

test("who reaches a secret: the workspace, Home or one project, and nothing else", () => {
  assert.equal(ownerOf("workspace"), "workspace");
  assert.equal(ownerOf("home"), "home");
  assert.equal(ownerOf(`project:${PRJ}`), `project:${PRJ}`);
  for (const bad of ["project:", "project:nope", "Home", "", null, undefined, 3, {}]) assert.equal(ownerOf(bad), null, String(bad));
  assert.equal(ownerProject(`project:${PRJ}`), PRJ);
  for (const none of ["workspace", "home", null, undefined] as const) assert.equal(ownerProject(none), null);
});

test("Home's grant goes back as it came: another grant changed never takes it away, and a hub without one is not sent it", () => {
  const kept = { secret: "ops/login", assistant: { mode: "blanket" }, home: { mode: "blanket" }, projects: { [PRJ]: { mode: "blanket" } } };
  const policy = policyFor([kept], "ops/login");
  assert.equal(policy.home?.mode, "blanket");
  const next = JSON.parse(JSON.stringify({ ...policy, assistant: { ...policy.assistant, mode: "ask_each_time" } }));
  assert.equal(next.home.mode, "blanket");
  assert.deepEqual(policyOf(next, "ops/login"), next, "read back as it was sent");
  assert.equal(loginPolicyFor([kept], "ops/login", "ask_each_time").home?.mode, "blanket");
  assert.ok(!("home" in policyFor([{ secret: "x", assistant: { mode: "blanket" } }], "x")));
  assert.ok(!("home" in policyCleared("x")) && !("home" in policyFor([], "x")));
  assert.equal(policyOf({ home: { mode: "always" } }, "x").home?.mode, "ask_each_time", "a word not known asks");
});

test("a secret's earlier versions: newest first, metadata alone, a row not understood left out", () => {
  const meta = { username: "bot@example.com", urls: ["https://acme.example/"], domains: ["acme.example"] };
  const got = historyOf({
    name: "acme",
    versions: [
      { version: 1, set_at: 100, kind: "password", label: "Acme", meta, by_kind: "agent", by_thread: THR, by_project: PRJ },
      { version: 3, set_at: 300, kind: "password", label: null, meta: null, by_kind: "owner", by_thread: null, by_project: null, value: "never" },
      { version: "2", set_at: 200 },
      null,
    ],
  });
  assert.deepEqual(got.map((v) => [v.version, v.by_kind, v.by_thread, v.by_project, v.set_at]), [[3, "owner", null, null, 300], [1, "agent", THR, PRJ, 100]]);
  assert.ok(!JSON.stringify(got).includes("never"), "only what is named is taken");
  for (const none of [null, undefined, {}, { versions: "x" }, []]) assert.deepEqual(historyOf(none), []);
});

test("an earlier version says what of its metadata is not as it is now, each by its name, and nothing where its value alone differs", () => {
  const now = { kind: "password" as const, label: "Acme", meta: { username: "bot@example.com", domains: ["acme.example"] } };
  assert.deepEqual(versionDiffers(now, now), []);
  assert.deepEqual(versionDiffers({ ...now, meta: { username: "old@example.com", domains: ["acme.example", "login.acme.example"] } }, now), [{ name: "Username", words: "old@example.com" }, { name: "Websites", words: "acme.example, login.acme.example" }]);
  assert.deepEqual(versionDiffers({ ...now, label: "Acme staging" }, now), [{ name: "Name", words: "Acme staging" }]);
  assert.deepEqual(versionDiffers({ ...now, label: null }, now), [], "nothing there then is what it removes");
  const code = { kind: "totp" as const, label: null, meta: { issuer: "Acme", account: "bot", digits: 6, period: 30 } };
  assert.deepEqual(versionDiffers(code, { ...code, meta: { ...code.meta, account: "other" } }), [{ name: "Account", words: "bot" }], "the issuer, the same, is not said");
  assert.deepEqual(versionDiffers({ kind: "custom", label: null, meta: { field_keys: ["id", "key"] } }, { kind: "custom", label: null, meta: { field_keys: ["key"] } }), [{ name: "Fields", words: "id, key" }]);
});

test("what restoring an earlier version takes away is named, never shown", () => {
  const now = { kind: "password" as const, label: "Acme", meta: { username: "bot@example.com", domains: ["acme.example"], has_totp: true } };
  assert.deepEqual(versionRemoves(now, now), []);
  assert.deepEqual(versionRemoves({ kind: "password", label: null, meta: {} }, now), ["Name", "Username", "Websites", "One-time code"]);
  assert.deepEqual(versionRemoves({ ...now, meta: { ...now.meta, username: "old@example.com" } }, now), [], "another is not none");
  assert.deepEqual(versionRemoves(now, { ...now, label: null, meta: null }), [], "what it brings back is no loss");
  const issuerAlone = { kind: "totp" as const, label: null, meta: { issuer: "Acme" } };
  assert.deepEqual(versionRemoves(issuerAlone, { ...issuerAlone, meta: { issuer: "Acme", account: "bot" } }), ["Account"], "an issuer never stands in for the account");
  assert.deepEqual(versionRemoves({ kind: "custom", label: null, meta: { field_keys: ["key"] } }, { kind: "custom", label: null, meta: { field_keys: ["id", "key"] } }), ["id"]);
});

test("history, restore and whose it is go out by the hub's names, on the line that carries the vault's unlock", async () => {
  const out: Array<[string, Record<string, unknown>]> = [];
  // As the app's line does (`vaultLock.ts`): the screen's unlock on each, while a Vault password is on.
  const line = {
    read: async (name: string, args: Record<string, unknown>) => (out.push([name, { ...args, settings_token: "vsu_x" }]), { name: args.name, versions: [{ version: 1, set_at: 5, kind: "api_key", by_kind: "agent" }] }),
    send: (name: string, args: Record<string, unknown>) => (out.push([name, { ...args, settings_token: "vsu_x" }]), "sent" as const),
  };
  assert.equal(SECRET_HISTORY_READ, "secret.history");
  assert.deepEqual((await readSecretHistory(line, { name: "acme" })).map((v) => v.version), [1]);
  assert.equal(restoreSecretVersion(line, { name: "acme", version: 1 }), "sent");
  assert.equal(setSecretOwner(line, { name: "acme", owner: `project:${PRJ}` }), "sent");
  assert.deepEqual(out, [
    ["secret.history", { name: "acme", settings_token: "vsu_x" }],
    ["secret.restore_version", { name: "acme", version: 1, settings_token: "vsu_x" }],
    ["secret.set_owner", { name: "acme", owner: `project:${PRJ}`, settings_token: "vsu_x" }],
  ]);
  // None is ever held on the device to be sent later, unasked.
  for (const name of ["secret.restore_version", "secret.set_owner"]) assert.equal(keptOffDevice(name, { name: "acme" }), true, name);
});

test("those agents made are a filter of their own", () => {
  const mine: VaultEntry = { name: "MINE", kind: "api_key" };
  const theirs: VaultEntry = { name: "ops/key", kind: "api_key", origin: "agent" };
  assert.deepEqual([mine, theirs].filter((e) => entryInFilter(e, "agent")), [theirs]);
});

test("a source's lost vaults are read as the hub tells them, and each says what lets its logins go", () => {
  const of = (status: Record<string, unknown>, vaults: string[] = []) =>
    sourcesOf([{ id: "vs_a", provider: "proton_pass", label: "Proton", locality: "hub", scope: { vaults }, status: { halted: true, last_error_code: "share_not_found", ...status } }])[0]!;
  const home = { id: "vHome", name: "Home", items: 2 };
  // An older hub says none; what is no vault is none.
  assert.deepEqual([of({}).status.lost_vaults, of({ lost_vaults: "x" }).status.lost_vaults, of({ lost_vaults: [null, 3] }).status.lost_vaults], [[], [], []]);
  assert.deepEqual(of({ lost_vaults: [{ items: -1 }] }).status.lost_vaults, [{ id: "", name: "", items: 0, in_scope: false }]);
  const lost = { lost_vaults: [home, { id: "vClub", name: "Home", items: 1 }] };
  assert.deepEqual(lostVaults(of(lost)), [{ name: "Home", ids: ["vHome"], items: 2, by: "sync" }, { name: "Home", ids: ["vClub"], items: 1, by: "sync" }], "two of one name are told apart by id");
  // An edit, or a new credential, lifts the halt and opens no vault: lost until a sync says otherwise, and never Synced.
  const edited = of({ ...lost, halted: false, last_pull_at: 5, next_pull_at: 5 });
  assert.deepEqual(lostVaults(edited), lostVaults(of(lost)));
  assert.deepEqual([sourceHealth(edited), sourceNeed(edited, 9)?.words, sourceTokens(edited, 9).some((x) => x.key === "halted")], ["halted", "Vault access changed", true]);
  // Another error is what is wrong then, and one that opens them all leaves none.
  assert.deepEqual(lostVaults(of({ ...lost, last_error_code: "bad_credential" })), []);
  assert.equal(sourceHealth(of({ halted: false, last_error_code: undefined, last_pull_at: 5 })), "synced");
  // Named by the filter: let go by name, every id of it at once, and never where no other name is left.
  const named = { lost_vaults: [{ ...home, in_scope: true }, { id: "vOld", name: "home", items: 1, in_scope: true }, { id: "", name: "Empty", items: 0, in_scope: true }] };
  assert.deepEqual(lostVaults(of(named, ["Work", " HOME ", "Empty"])), [{ name: "Home", ids: ["vHome", "vOld"], items: 3, by: "filter" }, { name: "Empty", ids: [], items: 0, by: "filter" }]);
  assert.deepEqual(lostVaults(of({ lost_vaults: [{ ...home, in_scope: true }] }, ["Home", "home "])).map((v) => v.by), ["none"]);
  // As the filter is now: with another name in it, or none at all (every vault is synced, so a sync that says it is gone).
  const alone = { halted: false, lost_vaults: [{ ...home, in_scope: true }, { id: "", name: "Empty", items: 0, in_scope: true }] };
  assert.deepEqual(lostVaults(of(alone, ["Home", "Work"])).map((v) => [v.name, v.by]), [["Home", "filter"]], "nothing is left of a name taken out with no login kept");
  assert.deepEqual(lostVaults(of(alone)).map((v) => [v.name, v.ids, v.by]), [["Home", ["vHome"], "sync"]]);
  assert.equal(sourceHealth(of({ halted: false, last_pull_at: 5, lost_vaults: [alone.lost_vaults[1]] })), "halted", "no row, and still not synced");
  // Only renamed: it opens still, so its logins are never offered to be let go, nor those of a namesake with it.
  const renamed = { ...home, in_scope: true, renamed_to: "House" };
  assert.deepEqual(lostVaults(of({ lost_vaults: [renamed] }, ["Work", "Home"])), [{ name: "Home", ids: ["vHome"], items: 2, by: "none", renamed_to: "House" }]);
  assert.deepEqual(lostVaults(of({ lost_vaults: [{ id: "vOld", name: "home", items: 1, in_scope: true }, renamed] }, ["Work", "Home"])).map((v) => [v.items, v.by, v.renamed_to]), [[3, "none", "House"]]);
  assert.deepEqual(lostVaults(of({ halted: false, lost_vaults: [renamed] }, ["Work", "House"])), [], "the filter names it as it is now: only a sync is left");
  assert.equal(of({ lost_vaults: [{ ...home, renamed_to: 3 }] }).status.lost_vaults[0]!.renamed_to, undefined);
  // With no id to tell it from another, no sync could be told which is gone.
  assert.deepEqual(lostVaults(of({ lost_vaults: [{ id: "", name: "Bare", items: 2 }] })), [{ name: "Bare", ids: [], items: 2, by: "access" }]);
  // One name from another as the hub tells them: ASCII's case alone.
  assert.deepEqual(withoutVault(["Équipe", "équipe", "ÉQUIPE"], "équipe"), ["Équipe", "ÉQUIPE"]);
  assert.deepEqual(withoutVault(["Work", " HOME ", "Homes"], "home"), ["Work", "Homes"]);
  assert.deepEqual([0, 1, 2].map(loginsWords), ["0 logins", "1 login", "2 logins"]);
});
