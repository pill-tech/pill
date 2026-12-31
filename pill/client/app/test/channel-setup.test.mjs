// Slice W1 of the channel setup wizard: its words (`assistant/setup/setupWords.ts`) and its model of steps
// (`assistant/setup/setupModel.ts`), read with no page. Every `error_kind` of the Channels contract has its sentence
// and its focus target; the model walks choose, connect, hello and done, moves between iMessage's three providers,
// changes a finished step until Done and asks before leaving with work not saved. The catalog is the hub's answer as
// the lab recorded it from the five manifests Pill ships.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import ts from "typescript";
import { loadMany, load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const UI = { "../ui": 'const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v));' };
const [W, M] = await loadMany(["assistant/setup/setupWords", "assistant/setup/setupModel"], UI);
const { hygiene } = await load("assistant/logic");

const CATALOG = JSON.parse(readFileSync(new URL("./fixtures/wizard-catalog.json", import.meta.url), "utf8")).catalog;
const entries = M.entriesOf({ plugins: CATALOG });
const E = Object.fromEntries(entries.map((e) => [e.id.replace("dev.pill.", ""), e]));

/** No raw code, no dash or mid-dot, and Pill in prose: what every sentence a person reads must hold. */
function clean(text, what = text) {
  assert.deepEqual(hygiene(text), [], what);
  assert.ok(!/[—–·]/.test(text), `no em dash, en dash or mid-dot: ${what}`);
  assert.ok(!/pill\.dev/.test(text), `Pill in prose: ${what}`);
  assert.ok(!/\b(missing_fields|auth_failed|invalid_settings|conflict_in_use|rate_limited|unreachable|provider_error|plugin_failed|needs_setup|setting_up|error_kind)\b/.test(text), `no raw code: ${what}`);
}

// ------------------------------------------------------------------ the catalog

test("the catalog reads as typed entries, grouped into services in the hub's order", () => {
  assert.deepEqual(entries.map((e) => e.id), ["dev.pill.linq", "dev.pill.photon", "dev.pill.sendblue", "dev.pill.telegram", "dev.pill.whatsapp"]);
  assert.deepEqual(M.servicesOf(entries).map((s) => [s.name, s.entries.map((e) => e.via ?? "")]), [["iMessage", ["Linq", "Photon", "Sendblue"]], ["Telegram", [""]], ["WhatsApp", [""]]]);
  assert.deepEqual(W.keysOf(E.telegram).map((k) => k.name), ["bot_token"], "a pairing key is no field");
  assert.equal(E.linq.line_setting, "from_number");
  assert.equal(E.whatsapp.pairing.mode, "first_message");
  assert.equal(E.whatsapp.pairing.required, false);
  assert.equal(E.photon.settings.find((s) => s.name === "project_id").required, true);
  // An older hub's `null` pairing reads as nothing to do; missing keys and `null` read the same.
  const old = M.entryOf({ id: "x.old", name: "Old", pairing: null, auth: null, settings: undefined, line_setting: null });
  assert.deepEqual([old.pairing.mode, old.pairing.required, old.auth, old.settings, old.line_setting], ["none", false, [], [], null]);
  assert.equal(W.serviceLine(M.servicesOf(entries)[0].entries), "Through Linq, Photon or Sendblue");
  assert.equal(W.serviceLine([E.telegram]), E.telegram.summary ?? "");
});

// ------------------------------------------------------------------ every error_kind: its sentence and its focus

test("every error_kind of 8.2 has its sentence and its focus target", () => {
  const T = (e, a) => W.checkTrouble(e, { ok: false, state: "invalid", ...a });

  // missing_fields: at each field named, focus on the first; a name the form does not know reads under the button.
  let t = T(E.telegram, { error_kind: "missing_fields", missing: ["bot_token"] });
  assert.deepEqual(t.fields, { bot_token: "Paste the bot token first." });
  assert.deepEqual(t.focus, { to: "field", name: "bot_token", more: false });
  t = T(E.photon, { error_kind: "missing_fields", missing: ["project_id"], reason: "Fill in Project ID." });
  assert.deepEqual(t.fields, { project_id: "Fill in the project ID first." });
  assert.deepEqual(t.focus, { to: "field", name: "project_id", more: false }, "a required setting is not inside More settings");
  t = T(E.photon, { error_kind: "missing_fields", missing: ["webhook_url"] });
  assert.deepEqual([t.fields, t.under, t.focus], [{}, "Something required is still empty. Fill it in, then connect.", { to: "connect" }]);
  // Under the button the hub's reason is the first sentence: here the one place that names the unknown field.
  t = T(E.photon, { error_kind: "missing_fields", missing: ["webhook_url"], reason: "Fill in Webhook address." });
  assert.equal(t.under, "Fill in Webhook address. Fill it in, then connect.");

  // auth_failed: one key, several keys, and the one key `invalid` names.
  t = T(E.telegram, { error_kind: "auth_failed", reason: "Telegram said the token is not valid." });
  assert.deepEqual(t.fields, { bot_token: "Telegram refused this bot token. Copy it again, then connect." });
  assert.equal(t.under, "", "a sentence at a field is the wizard's own");
  assert.deepEqual(t.focus, { to: "field", name: "bot_token", more: false });
  t = T(E.sendblue, { error_kind: "auth_failed" });
  assert.deepEqual(t.fields, { api_key_id: "Sendblue refused these keys. Copy each one again, then connect.", api_secret: "Copy this one again too." });
  assert.deepEqual(t.focus, { to: "field", name: "api_key_id", more: false });
  t = T(E.sendblue, { error_kind: "auth_failed", invalid: ["api_secret"] });
  assert.deepEqual(t.fields, { api_secret: "Sendblue refused this API secret key. Copy it again, then connect." });
  assert.deepEqual(t.focus, { to: "field", name: "api_secret", more: false });

  // invalid_settings: the line field, any other field (More settings opens), and none named.
  t = T(E.linq, { error_kind: "invalid_settings", invalid: ["from_number"], lines: [] });
  assert.deepEqual(t.fields, { from_number: "This number is not one of the account's lines. Leave it empty to pick from them." });
  assert.deepEqual(t.focus, { to: "field", name: "from_number", more: true });
  t = T(E.linq, { error_kind: "invalid_settings", invalid: ["base_url"] });
  assert.deepEqual(t.fields, { base_url: "Linq did not accept this web address. Check it, then connect." });
  assert.deepEqual(t.focus, { to: "field", name: "base_url", more: true });
  t = T(E.linq, { error_kind: "invalid_settings", invalid: ["plan"] });
  assert.equal(t.fields.plan, "Linq did not accept this Linq plan. Check it, then connect.", "a label that starts with the provider keeps its capital");
  t = T(E.linq, { error_kind: "invalid_settings", invalid: [] });
  assert.deepEqual([t.under, t.focus], ["Linq did not accept these settings. Check each one, then connect.", { to: "connect" }]);
  t = T(E.linq, { error_kind: "invalid_settings", invalid: [], reason: "Linq said the plan does not fit this line" });
  assert.equal(t.under, "Linq said the plan does not fit this line. Check each one, then connect.");
  // A field sentence stays the wizard's own whatever the reason says.
  assert.equal(T(E.linq, { error_kind: "invalid_settings", invalid: ["base_url"], reason: "bad url" }).fields.base_url, "Linq did not accept this web address. Check it, then connect.");

  // An address Pill itself blocked (the plugin's permissions): never laid to the provider, which was not asked.
  for (const e of [E.sendblue, E.linq]) {
    t = T(e, { state: "needs_setup", error_kind: "invalid_settings", invalid: ["base_url"], reason: "Pill blocks 127.0.0.1 for this plugin.", detail: "Blocked by plugin permissions.network: 127.0.0.1" });
    assert.deepEqual(t.fields, { base_url: `Pill blocks this address for ${W.who(e)}. Check it, or leave it empty to use the default.` });
    assert.deepEqual([t.under, t.focus], ["", { to: "field", name: "base_url", more: true }]);
    clean(t.fields.base_url);
    // An approved one it blocks for where it led, or for the connection it went over (`blocked_setting` in the plugin
    // host, whose test `a_blocked_settings_reason_starts_as_the_setup_wizard_reads_it` pins these sentences).
    for (const reason of [
      "Pill blocks api.example.com for this plugin while it resolves to a private address.",
      "Pill blocks api.example.com, files.example.com for this plugin while they resolve to private addresses.",
      "Pill blocks api.example.com for this plugin over a connection to another host.",
      "Pill blocks cdn.example.net for this plugin. Pill blocks api.example.com for this plugin while it resolves to a private address.",
    ])
      assert.deepEqual(T(e, { state: "needs_setup", error_kind: "invalid_settings", invalid: ["base_url"], reason }).fields, t.fields, reason);
  }
  // A required address is never let go empty: no way back by emptying it.
  const must = { ...E.sendblue, settings: E.sendblue.settings.map((s) => (s.name === "base_url" ? { ...s, required: true } : s)) };
  t = T(must, { error_kind: "invalid_settings", invalid: ["base_url"], reason: "Pill blocks 127.0.0.1 for this plugin." });
  assert.deepEqual([t.fields, t.focus], [{ base_url: "Pill blocks this address for Sendblue. Check it, then connect." }, { to: "field", name: "base_url", more: false }]);
  clean(t.fields.base_url);
  // A plugin's own words are not the hub's.
  assert.equal(T(E.linq, { error_kind: "invalid_settings", invalid: ["base_url"], reason: "you may not reach this account" }).fields.base_url, "Linq did not accept this web address. Check it, then connect.");
  // Only an address is one it may not reach: another setting keeps its own sentence.
  assert.equal(T(E.linq, { error_kind: "invalid_settings", invalid: ["plan"], reason: "Pill blocks x for this plugin." }).fields.plan, "Linq did not accept this Linq plan. Check it, then connect.");

  // conflict_in_use: another channel of the workspace (always the wizard's), or another program (the reason may stand).
  t = T(E.linq, { error_kind: "conflict_in_use", conflict: { kind: "channel", channel: "iMessage (front desk)" }, reason: "in use" });
  assert.deepEqual([t.under, t.focus], ["Your channel iMessage (front desk) already uses this account. Change it there, or connect another account here.", { to: "connect" }]);
  t = T(E.telegram, { error_kind: "conflict_in_use", conflict: { kind: "other_program" } });
  assert.equal(t.under, "Another program is already using this bot token. Stop it there, then try again.");
  assert.equal(T(E.sendblue, { error_kind: "conflict_in_use", conflict: { kind: "other_program" } }).under, "Another program is already using these keys. Stop it there, then try again.");

  // rate_limited: counts down from retry_after_ms (30 s when absent); Connect waits.
  t = T(E.linq, { error_kind: "rate_limited", retry_after_ms: 30_000 });
  assert.deepEqual([t.under, t.waitMs, t.focus], ["Linq asked to slow down. You can try again in 0:30.", 30_000, { to: "connect" }]);
  assert.equal(T(E.linq, { error_kind: "rate_limited" }).waitMs, 30_000);
  assert.equal(W.rateLimitText("Linq asked to slow down.", 0), "Linq asked to slow down. You can try again now.");
  assert.equal(W.rateLimitText("Linq asked to slow down.", 61_200), "Linq asked to slow down. You can try again in 1:02.");

  // unreachable, provider_error.
  assert.deepEqual([T(E.photon, { error_kind: "unreachable" }).under, T(E.photon, { error_kind: "unreachable" }).focus], ["Photon did not answer. Check the connection, then try again.", { to: "connect" }]);
  assert.equal(T(E.whatsapp, { error_kind: "provider_error" }).under, "WhatsApp answered with an error. Try again in a moment.");

  // plugin_failed: Save without checking shows; a plugin that cannot check sends the focus to it.
  t = T(E.telegram, { error_kind: "plugin_failed" });
  assert.deepEqual([t.under, t.save, t.focus], ["The part of Pill that talks to Telegram stopped. Try again, or save without checking.", true, { to: "connect" }]);
  t = T(E.linq, { error_kind: "plugin_failed", reason: "This plugin cannot check credentials before saving." });
  assert.deepEqual([t.under, t.save, t.focus], ["Linq cannot check keys before saving. Save them, and Pill checks the channel once it is saved.", true, { to: "connect" }], "a trouble under the button focuses Connect (8.2)");

  // A kind the client does not know.
  assert.equal(T(E.linq, { error_kind: "quota_gone" }).under, "The check did not pass. Try again.");
  assert.equal(T(E.linq, {}).under, "The check did not pass. Try again.");

  // Every one of the eight is covered, and each sentence is clean.
  for (const kind of W.ERROR_KINDS)
    for (const e of entries) {
      const tr = T(e, { error_kind: kind, missing: ["nope"], conflict: { kind: "other_program" } });
      const text = [tr.under, ...Object.values(tr.fields)].join(" ");
      assert.ok(text.trim(), `${kind} on ${e.id} says something`);
      clean(text, `${kind} on ${e.id}`);
    }
});

test("the first sentence under the button gives way to the hub's reason; the second is the wizard's", () => {
  const T = (a) => W.checkTrouble(E.linq, { ok: false, ...a });
  assert.equal(T({ error_kind: "unreachable", reason: "Linq timed out after 10 s" }).under, "Linq timed out after 10 s. Check the connection, then try again.");
  assert.equal(T({ error_kind: "provider_error", reason: "Linq said 503." }).under, "Linq said 503. Try again in a moment.");
  assert.equal(T({ error_kind: "rate_limited", reason: "Linq allows 5 checks a minute.", retry_after_ms: 4_000 }).under, "Linq allows 5 checks a minute. You can try again in 0:04.");
  assert.equal(T({ error_kind: "plugin_failed", reason: "The channel's plugin did not answer in time." }).under, "The channel's plugin did not answer in time. Try again, or save without checking.");
  // A host of the plugin's own that Pill blocks: the hub's "it" is named.
  const own = T({ error_kind: "plugin_failed", reason: "it tried to reach 127.0.0.1, which it may not" }).under;
  assert.equal(own, "Linq's plugin tried to reach 127.0.0.1, which it may not. Try again, or save without checking.");
  clean(own);
  // `detail` shows only inside Details, never in the sentence.
  const d = T({ error_kind: "provider_error", detail: "HTTP 503 upstream_connect_error" });
  assert.equal(d.detail, "HTTP 503 upstream_connect_error");
  assert.ok(!d.under.includes("503"));
  // No answer at all: the client's own rule reads as unreachable.
  assert.equal(W.noAnswer(E.sendblue).under, "Sendblue did not answer. Check the connection, then try again.");
  assert.ok(W.CHECK_WAIT_MS > 17_000, "longer than the hub's 15 s and the plugin's stop");
});

test("the client's own checks: an empty required field and a wrong shape, before asking the hub", () => {
  assert.deepEqual(W.localTroubles(E.telegram, {}), { bot_token: "Paste the bot token first." });
  assert.deepEqual(W.localTroubles(E.telegram, { bot_token: "nope" }), { bot_token: "This does not look like a bot token. One looks like 123456789:AA..." });
  assert.equal(W.shapeField({ kind: "text", label: "Account name" }), "This does not look like an account name.");
  assert.deepEqual(W.localTroubles(E.telegram, { bot_token: "123456:ABCDEFGHIJKLMNOPQRSTUVWX" }), {});
  assert.deepEqual(W.localTroubles(E.photon, { api_key: "pho_sk_1" }), { project_id: "Fill in the project ID first." });
  assert.deepEqual(W.localTroubles(E.linq, { api_token: "t", from_number: "555" }), { from_number: `This does not look like a phone number. One looks like ${E.linq.settings[0].placeholder}` });
  assert.deepEqual(W.localTroubles(E.sendblue, { api_key_id: "a" }, new Set(["api_secret"])), {}, "a key the hub holds may stay empty");
  assert.equal(W.matches("([", "x"), true, "a pattern that is no regular expression checks nothing");
  for (const e of entries) for (const s of Object.values(W.localTroubles(e, { from_number: "1" }))) clean(s);
});

// ------------------------------------------------------------------ the line picker

test("the line picker: what can be picked, why not, and which line is picked first", () => {
  const lines = [
    { address: "+14155550170", kind: "phone", shared: false, status: "active", in_use_by: "iMessage (front desk)" },
    { address: "+14155550171", kind: "phone", shared: false, status: "pending" },
    { address: "+14155550172", kind: "phone", shared: false, status: "suspended" },
    { address: "+14155550173", kind: "phone", shared: true, label: "Harbor Studio", status: "unknown" },
    { address: "+14155550174", kind: "phone", shared: false, status: "active" },
  ];
  assert.deepEqual(lines.map(W.pickable), [false, false, false, true, true]);
  assert.deepEqual(lines.map((l) => W.lineReason(l, E.linq)), ["In use by iMessage (front desk)", "Pending. Linq has not turned it on yet", "Suspended. Ask Linq to restore it", "Not checked yet", ""]);
  assert.equal(W.lineSecond(lines[3]), "Shared line, Harbor Studio");
  assert.equal(W.lineSecond(lines[4]), "Your own line");
  assert.equal(W.firstLine(lines, "+14155550174", "+14155550173"), "+14155550174", "the typed one");
  assert.equal(W.firstLine(lines, null, "+14155550173"), "+14155550173", "else the account's own");
  assert.equal(W.firstLine(lines, "+14155550170", null), "+14155550173", "never one that cannot be picked");
  assert.equal(W.firstLine(lines.slice(0, 3), null, null), null);
  assert.equal(W.noLine(E.linq), "No line on this account can be used yet. Free one at Linq, then check again.");
  assert.equal(W.pickerHeading(E.linq), "The line it sends from");
  assert.equal(W.acceptedText(E.linq, { ok: true, account_label: "Harbor Studio", tier: { label: "Hobby" } }), "Linq accepted the API Bearer token. Account Harbor Studio, Hobby.");
  assert.equal(W.acceptedText(E.sendblue, { ok: true }), "Sendblue accepted the keys.");
  assert.equal(W.connectedResult({ ok: true, account_label: "Harbor Studio" }, lines[3]), "+1 (415) 555-0173, shared line, Harbor Studio");
  assert.equal(W.connectedResult({ ok: true }), "Connected");
});

// ------------------------------------------------------------------ step 3 and Done

test("each pairing state has its sentence", () => {
  assert.equal(W.startingText("link_or_code", E.telegram), "Making your link. This can take up to 15 seconds.");
  assert.equal(W.startingText("code", E.linq), "Making your phrase. This can take up to 15 seconds.");
  assert.equal(W.startingText("qr", E.linq), "Asking Linq. This can take up to 15 seconds.");
  assert.equal(W.waitingText("link_or_code", 600_000), "Waiting for Start. The link works for 10:00.");
  assert.equal(W.waitingText("code", 598_000), "Waiting for your text. The phrase works for 9:58.");
  assert.equal(W.waitingText("qr", 1), "Waiting for the scan. The code works for 0:01.");
  assert.equal(W.waitingText("first_message", 0), "Waiting for your first message.");
  assert.equal(W.showLeft({ expires_at: 1_600_000 }, 1_000_000, 1_000_000), 600_000);
  assert.equal(W.showLeft({ ttl_ms: 600_000 }, 1_000_000, 1_300_000), 300_000);
  assert.equal(W.showLeft({}, 0, 5), 0);
  assert.deepEqual(W.stoppedText("expired", E.linq, "code"), { text: "This phrase expired.", button: "New phrase" });
  assert.deepEqual(W.stoppedText("voided", E.linq, "code"), { text: "This phrase was used in a group chat, so it stopped working. Make a new one and send it in a chat with only the line.", button: "New phrase" });
  assert.deepEqual(W.stoppedText("voided", E.telegram, "link_or_code", "The pairing code was posted in a group chat and was voided."), {
    text: "The pairing code was posted in a group chat and was voided. Make a new one and send it in a chat with only the bot.",
    button: "New link",
  });
  assert.deepEqual(W.stoppedText("cancelled", E.linq, "code"), { text: "Setup was stopped from another screen.", button: "Start again" });
  assert.deepEqual(W.stoppedText("failed", E.linq, "code"), { text: "Linq could not finish this.", button: "Try again" });
  // The hub's reason stands for voided only: a cancelled, failed or unknown state never shows it.
  assert.deepEqual(W.stoppedText("cancelled", E.linq, "code", "pair_cancel from device dev_1"), { text: "Setup was stopped from another screen.", button: "Start again" });
  assert.deepEqual(W.stoppedText("failed", E.linq, "code", "plugin said: ERR_PAIR 0x2"), { text: "Linq could not finish this.", button: "Try again" });
  assert.deepEqual(W.stoppedText("frozen", E.telegram, "link_or_code", "state frozen"), { text: "Telegram could not finish this.", button: "Try again" });
  assert.deepEqual(W.stoppedText("rejected", E.telegram, "link_or_code"), { text: "Telegram could not finish this.", button: "Try again" });
  assert.deepEqual(W.pairNoAnswer(E.linq), { text: "Linq did not answer.", button: "Try again" });
  assert.equal(W.pairedState({ paired: true, state: "waiting" }), "paired", "paired wins over any state");
  assert.equal(W.pairedState({ paired: false }), "waiting", "an older hub leaves state out");
  assert.equal(W.openButton(E.telegram, "link_or_code"), "Open in Telegram");
  assert.equal(W.openButton(E.linq, "code"), "Open Messages");
  assert.equal(W.openButton(E.whatsapp, "first_message"), "Open WhatsApp");
  assert.equal(W.helloResult({ kind: "paired", label: "Sam Rivera", address: "+14155550110" }), "Hello from Sam Rivera, +1 (415) 555-0110");
  assert.equal(W.helloResult({ kind: "paired" }), "Hello received");
  assert.equal(W.helloResult({ kind: "skipped" }), "Skipped for now");
  assert.equal(W.helloResult({ kind: "nothing" }), "Nothing to do here");
});

test("Done: its heading, how to write to it, the new-senders rules and the plan", () => {
  assert.equal(W.doneHeading("Telegram"), "Telegram is connected");
  assert.equal(W.doneLine(E.linq, { own: "+14155550132" }), "Text +1 (415) 555-0132 and your assistant answers.");
  assert.equal(W.doneLine(E.whatsapp, { own: "+14155550132" }), "Message your agent and your assistant answers.");
  assert.equal(W.doneLine(E.telegram, { account: "@sams_helper_bot" }), "Message @sams_helper_bot and your assistant answers.");
  assert.equal(W.doneLine(E.telegram, {}), "Send a message and your assistant answers.");
  assert.deepEqual(W.NEW_SENDER_RULES().map((r) => r.name), ["Text me to approve", "Hold in Requests", "Ignore"]);
  assert.equal(W.ruleAnnounce("hold_silent"), "New senders: Hold in Requests. Waits here. No text to you.");
  assert.deepEqual(W.planLines({ tier: { label: "Hobby", unavailable: [{ feature: "group_reply", label: "Group replies", reason: "" }] } }), { label: "Hobby", missing: [{ label: "Group replies", reason: "Not on this plan." }] });
  assert.equal(W.planLines({}), null);
  assert.equal(W.rowState({ setting_up: true }), "Finish setting up");
  assert.equal(W.rowState({}, { state: "degraded", error_kind: "auth_failed" }), "Needs attention");
  assert.equal(W.rowState({}, null), "Connected", "no Health row reads as good");
});

test("the frame's words: step names, Change, the two questions and the failed load", () => {
  assert.equal(W.stepHeading("connect", E.telegram), "Connect Telegram");
  assert.equal(W.stepHeading("connect", null), "Connect");
  assert.equal(W.stepLabel("connect", "open", "Connect Telegram"), "Step 2 of 3: Connect Telegram");
  assert.equal(W.stepLabel("choose", "done", "Choose a channel", "Telegram"), "Step 1 of 3, done: Telegram");
  assert.equal(W.stepLabel("hello", "not_started", "Say hello"), "Step 3 of 3, not started: Say hello");
  assert.equal(W.stepCounter("hello"), "3 of 3");
  assert.deepEqual(W.CHANGE_NAME, { choose: "Change the channel", connect: "Change the keys or the line", hello: "Say hello again" });
  assert.deepEqual(W.cancelSheet("iMessage"), { title: "Cancel this setup?", text: "The iMessage channel you started is removed. Nothing is kept.", keep: "Keep setting up", go: "Remove channel" });
  assert.deepEqual(W.switchSheet("iMessage", "Telegram"), { title: "Switch to Telegram?", text: "The iMessage channel you started is removed. Nothing is kept.", keep: "Keep iMessage", go: "Switch to Telegram" });
  assert.equal(W.WORDS.loadFailed, "The channels did not load.");
  assert.equal(W.providerButton(E.linq, null), "Use Linq");
  assert.equal(W.providerButton(E.linq, { current: false }), "Switch to Linq");
  assert.equal(W.providerButton(E.sendblue, { current: true }), "Keep Sendblue");
  assert.deepEqual(W.movingNote("iMessage", "Sendblue", "Linq"), { text: "Your iMessage channel moves from Sendblue to Linq once Linq accepts the keys.", keep: "Keep Sendblue" });
  assert.equal(W.askingButton(E.linq), "Asking Linq…");
  // Step 1's custom plugins, under the services.
  assert.deepEqual([W.WORDS.customPlugins, W.WORDS.attachPlugin, W.WORDS.attachPluginSub, W.WORDS.createPlugin, W.WORDS.createPluginSub], [
    "Custom plugins",
    "Attach a plugin",
    "One you built, checked before it is added",
    "Create a plugin with an agent",
    "An agent builds and checks it with you",
  ]);
  // Every fixed string is clean.
  for (const v of Object.values(W.WORDS)) clean(v);
  for (const v of [...Object.values(W.cancelSheet("Telegram")), ...Object.values(W.switchSheet("iMessage", "WhatsApp")), ...Object.values(W.leaveSheet())]) clean(v);
});

// ------------------------------------------------------------------ the model walks the steps

/** Plays events through the model, collecting the commands each sends. */
function play(state, events, list = entries) {
  const sent = [];
  for (const ev of events) {
    // An answer with no number given answers the latest check, as the screen tags it.
    const tagged = (ev.t === "checked" || ev.t === "check_lost") && ev.n === undefined ? { ...ev, n: state.check } : ev;
    const step = M.next(state, tagged, list);
    state = step.state;
    sent.push(...step.effects);
  }
  return { state, sent };
}
const names = (effects) => effects.map((e) => e.send ?? (e.save ? `save:${e.save}` : `go:${e.go}`));
const view = (s) => M.stepsOf(s, entries).map((v) => `${v.id}:${v.state}${v.result ? `(${v.result})` : ""}${v.change ? "+change" : ""}`);

test("the addresses open the wizard where they say", () => {
  assert.deepEqual([M.start("#/assistant/lines/add", entries).open, M.start("#/assistant/lines/add", entries).service], ["choose", null]);
  assert.deepEqual([M.start("#/assistant/lines/add-imessage", entries).open, M.start("#/assistant/lines/add-imessage", entries).service], ["choose", "iMessage"]);
  const tg = M.start("#/assistant/lines/add-telegram", entries);
  assert.deepEqual([tg.open, tg.entry], ["connect", "dev.pill.telegram"]);
  assert.deepEqual(view(tg), ["choose:done(Telegram)+change", "connect:open", "hello:not_started"]);
  assert.equal(M.start("#/assistant/lines/add-whatsapp", entries).entry, "dev.pill.whatsapp");
  assert.equal(M.start("#/assistant/lines/add-nothing", entries).open, "choose");
});

test("Telegram walks choose, connect, hello and done", () => {
  let s = M.start("#/assistant/lines/add", entries);
  assert.deepEqual(view(s), ["choose:open", "connect:not_started", "hello:not_started"]);
  let r = play(s, [{ t: "open_service", name: "Telegram" }]);
  assert.deepEqual([r.state.open, r.state.entry], ["connect", "dev.pill.telegram"]);
  r = play(r.state, [{ t: "typed" }, { t: "check_sent" }]);
  assert.equal(r.state.phase, "asking");
  // A trouble keeps step 2 open.
  r = play(r.state, [{ t: "checked", answer: { ok: false, state: "needs_setup", error_kind: "auth_failed" } }]);
  assert.deepEqual([r.state.open, r.state.phase, r.sent], ["connect", "keys", []]);
  // `ok` with an `error_kind` is still a trouble: only both decide.
  r = play(r.state, [{ t: "check_sent" }, { t: "checked", answer: { ok: true, state: "ok", error_kind: "provider_error" } }]);
  assert.deepEqual([r.state.phase, r.sent], ["keys", []]);
  r = play(r.state, [{ t: "check_sent" }, { t: "checked", answer: { ok: true, state: "ok", account_label: "@sams_helper_bot" } }]);
  assert.deepEqual(names(r.sent), ["save:add"]);
  r = play(r.state, [{ t: "saved", channel: "Telegram" }]);
  assert.deepEqual([r.state.open, r.state.hello.kind, r.state.channel, r.state.typed], ["hello", "starting", "Telegram", false]);
  assert.deepEqual(r.sent, [{ send: "channel.pair_start", args: { channel: "Telegram" } }]);
  r = play(r.state, [{ t: "pairing", show: { kind: "link", value: "https://t.me/sams_helper_bot?start=abc", code: "/start abc", expires_at: 600_000 }, now: 0 }]);
  assert.deepEqual([r.state.hello.kind, names(r.sent)], ["waiting", ["channel.pair_finish"]]);
  r = play(r.state, [{ t: "paired", answer: { channel: "Telegram", paired: false, state: "waiting" } }]);
  assert.deepEqual(names(r.sent), ["channel.pair_finish"], "asked again while waiting");
  r = play(r.state, [{ t: "paired", answer: { channel: "Telegram", paired: true, state: "paired", label: "Sam Rivera", member_address: { kind: "user_id", address: "" } } }]);
  assert.equal(r.state.open, "done");
  assert.deepEqual(r.sent, [{ send: "channel.update", args: { channel: "Telegram", setting_up: false } }]);
  assert.deepEqual(view(r.state), ["choose:done(Telegram)", "connect:done(@sams_helper_bot)", "hello:done(Hello from Sam Rivera)"], "nothing changes after Done");
  // Done is terminal: Change does nothing.
  assert.equal(M.next(r.state, { t: "change", step: "choose" }, entries).state, r.state);
  r = play(r.state, [{ t: "done" }]);
  assert.deepEqual([r.state.left, r.sent], [true, [{ go: "lines" }]]);
});

test("a pairing stops and starts again: expired, voided, refused, no answer, and a new phrase", () => {
  let r = play(M.start("#/assistant/lines/add-imessage", entries), [{ t: "pick", entry: "dev.pill.linq" }, { t: "check_sent" }, { t: "checked", answer: { ok: true, state: "ok" } }, { t: "saved", channel: "iMessage" }]);
  assert.equal(r.state.hello.kind, "starting");
  r = play(r.state, [{ t: "pair_lost" }]);
  assert.deepEqual(r.state.hello, { kind: "stopped", state: "no_answer", reason: "" });
  r = play(r.state, [{ t: "new_show" }]);
  assert.deepEqual(names(r.sent), ["channel.pair_start"], "nothing is out, so nothing to cancel");
  r = play(r.state, [{ t: "pairing", show: { kind: "code", value: "pill-amber-cove-krtv", to: "+14155550173", ttl_ms: 600_000 }, now: 5 }]);
  r = play(r.state, [{ t: "new_show" }]);
  assert.deepEqual(names(r.sent), ["channel.pair_cancel", "channel.pair_start"], "a phrase that is out is cancelled first");
  r = play(r.state, [{ t: "pairing", show: { kind: "code", value: "pill-x-y-zzzz" }, now: 6 }, { t: "expired" }]);
  assert.equal(r.state.hello.state, "expired");
  r = play(r.state, [{ t: "new_show" }, { t: "pairing", show: { kind: "code", value: "p" }, now: 7 }, { t: "paired", answer: { channel: "iMessage", paired: false, state: "voided", reason: "Used in a group." } }]);
  assert.deepEqual(r.state.hello, { kind: "stopped", state: "voided", reason: "Used in a group." });
  r = play(r.state, [{ t: "new_show" }, { t: "pair_refused" }]);
  assert.equal(r.state.hello.state, "rejected");
  // A required pairing has no Skip.
  assert.equal(M.next(r.state, { t: "skip" }, entries).state, r.state);
});

test("WhatsApp waits for the first message with no pairing command, and Skip ends it", () => {
  let r = play(M.start("#/assistant/lines/add-whatsapp", entries), [{ t: "check_sent" }, { t: "checked", answer: { ok: true, state: "ok", chat_url: "https://wa.me/1" } }, { t: "saved", channel: "WhatsApp" }]);
  assert.deepEqual([r.state.open, r.state.hello.kind, names(r.sent)], ["hello", "waiting", ["save:add"]], "no pairing command");
  r = play(r.state, [{ t: "skip" }]);
  assert.equal(r.state.open, "done");
  assert.deepEqual(r.sent, [{ send: "channel.update", args: { channel: "WhatsApp", setting_up: false } }]);
  assert.equal(M.stepsOf(r.state, entries)[2].result, "Skipped for now");
});

test("a plugin with nothing to pair folds step 3 to Nothing to do here and finishes", () => {
  const none = [...entries, M.entryOf({ id: "x.mail", name: "Mail", auth: [{ name: "key", kind: "secret", label: "Key", required: true }], pairing: { mode: "none", required: false, ttl_ms: null, hint: null } })];
  let s = M.start("#/assistant/lines/add-mail", none);
  let step = M.next(s, { t: "check_sent" }, none);
  step = M.next(step.state, { t: "checked", n: step.state.check, answer: { ok: true, state: "ok" } }, none);
  step = M.next(step.state, { t: "saved", channel: "Mail" }, none);
  assert.equal(step.state.open, "done");
  assert.deepEqual(step.effects, [{ send: "channel.update", args: { channel: "Mail", setting_up: false } }]);
  assert.equal(M.stepsOf(step.state, none)[2].result, "Nothing to do here");
});

test("iMessage: the account's lines are picked before the channel is made", () => {
  const lines = [
    { address: "+14155550170", kind: "phone", shared: false, in_use_by: "iMessage (front desk)" },
    { address: "+14155550173", kind: "phone", shared: true, status: "active" },
  ];
  let r = play(M.start("#/assistant/lines/add-imessage", entries), [{ t: "pick", entry: "dev.pill.sendblue" }, { t: "check_sent" }, { t: "checked", answer: { ok: true, state: "ok", account_label: "Harbor Studio", lines } }]);
  assert.deepEqual([r.state.phase, r.state.line, r.sent], ["line", "+14155550173", []]);
  assert.equal(M.next(r.state, { t: "pick_line", address: "+14155550170" }, entries).state, r.state, "a line in use cannot be picked");
  r = play(r.state, [{ t: "use_line" }]);
  assert.deepEqual(names(r.sent), ["save:add"]);
  assert.equal(r.state.result, "+1 (415) 555-0173, shared line, Harbor Studio");
  const cmd = M.saveCommand(r.state, E.sendblue, { api_key_id: " kid ", api_secret: "sec", base_url: "" }, [{ name: "iMessage (front desk)", plugin: "dev.pill.linq" }]);
  assert.deepEqual(cmd, {
    name: "channel.add",
    args: { name: "iMessage", plugin: "dev.pill.sendblue", settings: { from_number: "+14155550173" }, secrets: [{ name: "api_key_id", value: "kid" }, { name: "api_secret", value: "sec" }], assistant: true, own_address: { kind: "phone", address: "+14155550173" }, setting_up: true },
  });
  // A second channel of the service carries its provider in its name.
  assert.equal(M.saveCommand(r.state, E.sendblue, {}, [{ name: "iMessage", plugin: "dev.pill.linq" }]).args.name, "iMessage (Sendblue)");
});

test("iMessage moves between Sendblue, Linq and Photon, and Keep goes back", () => {
  let r = play(M.start("#/assistant/lines/add-imessage", entries), [{ t: "pick", entry: "dev.pill.sendblue" }, { t: "check_sent" }, { t: "checked", answer: { ok: true, state: "ok" } }, { t: "saved", channel: "iMessage" }]);
  r = play(r.state, [{ t: "pairing", show: { kind: "code", value: "p" }, now: 1 }]);
  // Change the channel: step 1 opens on the providers, and the phrase that was out is cancelled.
  r = play(r.state, [{ t: "change", step: "choose" }]);
  assert.deepEqual([r.state.open, r.state.service, names(r.sent)], ["choose", "iMessage", ["channel.pair_cancel"]]);
  // Keep Sendblue: back to step 3, where the hello starts again.
  let k = play(r.state, [{ t: "pick", entry: "dev.pill.sendblue" }]);
  assert.deepEqual([k.state.open, k.state.hello.kind, names(k.sent)], ["hello", "starting", ["channel.pair_start"]]);
  // Switch to Linq: no question (the channel is kept), every key asked again; it moves once Linq accepts them.
  r = play(r.state, [{ t: "pick", entry: "dev.pill.linq" }]);
  assert.deepEqual([r.state.open, r.state.entry, r.state.moving, r.state.passed, r.state.confirm], ["connect", "dev.pill.linq", "dev.pill.sendblue", false, null]);
  assert.deepEqual(view(r.state), ["choose:done(iMessage with Linq)+change", "connect:open", "hello:not_started"]);
  r = play(r.state, [{ t: "check_sent" }, { t: "checked", answer: { ok: true, state: "ok" } }]);
  assert.deepEqual(names(r.sent), ["save:move"]);
  assert.deepEqual(M.saveCommand(r.state, E.linq, { api_token: "tok", plan: "hobby" }), {
    name: "channel.update",
    args: { channel: "iMessage", plugin: "dev.pill.linq", settings: { plan: "hobby" }, secrets: [{ name: "api_token", value: "tok" }] },
  });
  r = play(r.state, [{ t: "saved", channel: "iMessage" }]);
  assert.deepEqual([r.state.saved, r.state.moving, r.state.open], ["dev.pill.linq", null, "hello"]);
  // Then on to Photon, and back with Keep Linq before its keys pass.
  r = play(r.state, [{ t: "change", step: "choose" }, { t: "pick", entry: "dev.pill.photon" }]);
  assert.equal(r.state.moving, "dev.pill.linq");
  r = play(r.state, [{ t: "change", step: "choose" }, { t: "pick", entry: "dev.pill.sendblue" }]);
  assert.equal(r.state.moving, "dev.pill.linq", "moving on from one move keeps where it came from");
  r = play(r.state, [{ t: "change", step: "choose" }, { t: "pick", entry: "dev.pill.linq" }]);
  assert.deepEqual([r.state.entry, r.state.moving, r.state.passed, r.state.open, r.state.hello.kind], ["dev.pill.linq", null, true, "hello", "starting"], "Keep Linq: its saved keys stand, and the hello starts again");
  assert.deepEqual(names(r.sent), ["channel.pair_start"]);
});

test("another service asks first, and removes the channel that was started", () => {
  let r = play(M.start("#/assistant/lines/add-imessage", entries), [{ t: "pick", entry: "dev.pill.linq" }, { t: "check_sent" }, { t: "checked", answer: { ok: true, state: "ok" } }, { t: "saved", channel: "iMessage" }, { t: "pairing", show: { kind: "code", value: "p" }, now: 1 }]);
  r = play(r.state, [{ t: "change", step: "choose" }, { t: "other_channels" }, { t: "pick", entry: "dev.pill.telegram" }]);
  assert.deepEqual(r.state.confirm, { kind: "switch", to: "dev.pill.telegram" });
  // Keep iMessage: the question goes, nothing is sent.
  const kept = play(r.state, [{ t: "keep" }]);
  assert.deepEqual([kept.state.confirm, kept.sent], [null, []]);
  r = play(r.state, [{ t: "confirm" }]);
  assert.deepEqual(r.sent, [{ send: "channel.remove", args: { channel: "iMessage" } }], "the pairing was already cancelled by Change");
  assert.deepEqual([r.state.open, r.state.entry, r.state.channel], ["connect", "dev.pill.telegram", null]);
});

test("Change on a finished step until Done, and Keep it as it is", () => {
  let r = play(M.start("#/assistant/lines/add-telegram", entries), [{ t: "check_sent" }, { t: "checked", answer: { ok: true, state: "ok", account_label: "@bot" } }, { t: "saved", channel: "Telegram" }, { t: "pairing", show: { kind: "link", value: "l" }, now: 1 }]);
  assert.deepEqual(view(r.state), ["choose:done(Telegram)+change", "connect:done(@bot)+change", "hello:open"]);
  r = play(r.state, [{ t: "change", step: "connect" }]);
  assert.deepEqual([r.state.open, r.state.changing, names(r.sent)], ["connect", true, ["channel.pair_cancel"]]);
  // A new key for the same plugin: every kept key is named, a blank one by its name alone.
  assert.deepEqual(M.saveCommand(r.state, E.telegram, {}), { name: "channel.update", args: { channel: "Telegram", settings: {}, secrets: [{ name: "bot_token" }] } });
  assert.deepEqual(M.checkCommand(r.state, E.telegram, { bot_token: "1:abc", base_url: "" }), { name: "channel.check", args: { plugin: "dev.pill.telegram", channel: "Telegram", settings: {}, secrets: [{ name: "bot_token", value: "1:abc" }] } });
  r = play(r.state, [{ t: "keep_as_is" }]);
  assert.deepEqual([r.state.open, r.state.hello.kind, names(r.sent)], ["hello", "starting", ["channel.pair_start"]]);
  // Say hello again.
  r = play(r.state, [{ t: "pairing", show: { kind: "link", value: "l2" }, now: 2 }]);
  r = play(r.state, [{ t: "change", step: "hello" }]);
  assert.deepEqual(names(r.sent), ["channel.pair_cancel", "channel.pair_start"]);
});

test("leaving: free when nothing is lost, asks once with keys typed, and cancelling removes what was made", () => {
  // Nothing typed, no channel: Cancel leaves at once.
  let r = play(M.start("#/assistant/lines/add-telegram", entries), [{ t: "leave" }]);
  assert.deepEqual([r.state.left, r.sent], [true, [{ go: "lines" }]]);
  // Keys typed and not checked: one question; keeping stays.
  r = play(M.start("#/assistant/lines/add-telegram", entries), [{ t: "typed" }, { t: "leave" }]);
  assert.deepEqual([r.state.confirm, r.state.left], [{ kind: "leave" }, false]);
  const stay = play(r.state, [{ t: "keep" }]);
  assert.deepEqual([stay.state.confirm, stay.state.left], [null, false]);
  r = play(r.state, [{ t: "confirm" }]);
  assert.deepEqual([r.state.left, r.sent], [true, [{ go: "lines" }]]);
  // A channel that was made: Finish later keeps it (no removal).
  let made = play(M.start("#/assistant/lines/add-telegram", entries), [{ t: "check_sent" }, { t: "checked", answer: { ok: true, state: "ok" } }, { t: "saved", channel: "Telegram" }, { t: "pairing", show: { kind: "link", value: "l" }, now: 1 }]);
  r = play(made.state, [{ t: "leave" }]);
  assert.deepEqual([r.state.left, r.sent], [true, [{ go: "lines" }]]);
  // Cancel setup asks, then cancels the pairing that is out and removes the channel.
  r = play(made.state, [{ t: "cancel_setup" }]);
  assert.deepEqual(r.state.confirm, { kind: "cancel" });
  r = play(r.state, [{ t: "confirm" }]);
  assert.deepEqual(r.sent, [{ send: "channel.pair_cancel", args: { channel: "Telegram" } }, { send: "channel.remove", args: { channel: "Telegram" } }, { go: "lines" }]);
  assert.equal(r.state.left, true);
  // Nothing happens once the wizard is left.
  assert.equal(M.next(r.state, { t: "leave" }, entries).state, r.state);
  // Cancel setup with no channel yet is a plain leave.
  assert.deepEqual(play(M.start("#/assistant/lines/add", entries), [{ t: "cancel_setup" }]).sent, [{ go: "lines" }]);
});

test("a half-made channel opens again where it stopped, worked out from its rows", () => {
  const good = M.resume(entries, { name: "iMessage", plugin: "dev.pill.linq" }, null);
  assert.deepEqual([good.state.open, good.state.hello.kind, names(good.effects)], ["hello", "starting", ["channel.pair_start"]], "no Health row reads as good: step 3");
  const bad = M.resume(entries, { name: "iMessage", plugin: "dev.pill.linq" }, { state: "signed_out" });
  assert.deepEqual([bad.state.open, bad.state.channel, bad.effects], ["connect", "iMessage", []]);
  assert.deepEqual(M.resumeCheck({ name: "iMessage", plugin: "dev.pill.linq" }, { from_number: "+14155550173", plan: "", n: 3 }), {
    name: "channel.check",
    args: { plugin: "dev.pill.linq", channel: "iMessage", settings: { from_number: "+14155550173" }, secrets: [] },
  });
  // Once the keys pass on a resumed channel, the save is an update of it.
  const r = play(bad.state, [{ t: "check_sent" }, { t: "checked", answer: { ok: true, state: "ok" } }]);
  assert.deepEqual(names(r.sent), ["save:update"]);
  assert.deepEqual(M.ruleCommand("iMessage", "hold_silent"), { name: "assistant.line.update", args: { line: "iMessage", unknown: "hold_silent" } });
});

test("the model never holds a pasted key", () => {
  let r = play(M.start("#/assistant/lines/add-telegram", entries), [{ t: "typed" }, { t: "check_sent" }]);
  M.checkCommand(r.state, E.telegram, { bot_token: "123456:SECRETSECRETSECRETSECRET" });
  r = play(r.state, [{ t: "checked", answer: { ok: true, state: "ok" } }, { t: "saved", channel: "Telegram" }]);
  assert.ok(!JSON.stringify(r.state).includes("SECRET"));
  assert.ok(!JSON.stringify(r.sent).includes("SECRET"));
});

// ------------------------------------------------------------------ checks by number, and one save at a time

test("a late answer to the latest check is still taken after it was given up on", () => {
  let r = play(M.start("#/assistant/lines/add-telegram", entries), [{ t: "typed" }, { t: "check_sent" }]);
  const n = r.state.check;
  r = play(r.state, [{ t: "check_lost", n }]);
  assert.deepEqual([r.state.phase, r.state.lost], ["keys", n], "Connect is offered again");
  r = play(r.state, [{ t: "checked", n, answer: { ok: true, state: "ok", account_label: "@bot" } }]);
  assert.deepEqual([r.state.phase, names(r.sent)], ["saving", ["save:add"]], "8.2: a late answer is still taken");
  // A late trouble is shown the same way.
  r = play(M.start("#/assistant/lines/add-telegram", entries), [{ t: "check_sent" }]);
  const m = r.state.check;
  r = play(r.state, [{ t: "check_lost", n: m }, { t: "checked", n: m, answer: { ok: false, error_kind: "auth_failed" } }]);
  assert.deepEqual([r.state.phase, r.state.lost, r.sent], ["keys", 0, []]);
  // Once the form changes, the late answer no longer says how it stands, and is dropped.
  r = play(M.start("#/assistant/lines/add-telegram", entries), [{ t: "check_sent" }]);
  const k = r.state.check;
  r = play(r.state, [{ t: "check_lost", n: k }, { t: "typed" }, { t: "checked", n: k, answer: { ok: true, state: "ok" } }]);
  assert.deepEqual([r.state.phase, r.sent], ["keys", []]);
});

test("an answer to an earlier check is dropped once another check is out", () => {
  let r = play(M.start("#/assistant/lines/add-telegram", entries), [{ t: "check_sent" }]);
  const first = r.state.check;
  r = play(r.state, [{ t: "check_lost", n: first }, { t: "typed" }, { t: "check_sent" }]);
  const second = r.state.check;
  assert.notEqual(first, second);
  // Check 1 passes late: dropped, so nothing is saved from values that were never checked.
  r = play(r.state, [{ t: "checked", n: first, answer: { ok: true, state: "ok" } }]);
  assert.deepEqual([r.state.phase, r.sent], ["asking", []]);
  // Check 1 fails late: dropped too, and check 2's answer is still taken.
  r = play(r.state, [{ t: "checked", n: first, answer: { ok: false, error_kind: "auth_failed" } }]);
  assert.equal(r.state.phase, "asking");
  r = play(r.state, [{ t: "checked", n: second, answer: { ok: true, state: "ok" } }]);
  assert.deepEqual(names(r.sent), ["save:add"]);
  // A lost answer for a check that is not the latest changes nothing.
  assert.equal(M.next(r.state, { t: "check_lost", n: first }, entries).state, r.state);
  // A switch to another service keeps counting, so an old answer cannot pass for the new entry's first check.
  const made = play(M.start("#/assistant/lines/add-imessage", entries), [{ t: "pick", entry: "dev.pill.linq" }, { t: "check_sent" }, { t: "checked", answer: { ok: true, state: "ok" } }, { t: "saved", channel: "iMessage" }]);
  const was = made.state.check;
  const sw = play(made.state, [{ t: "change", step: "choose" }, { t: "other_channels" }, { t: "pick", entry: "dev.pill.telegram" }, { t: "confirm" }, { t: "check_sent" }]);
  assert.equal(sw.state.check, was + 1);
});

test("one save at a time: a second answer or a double press sends one save", () => {
  // A pass with no line to pick, answered twice.
  let r = play(M.start("#/assistant/lines/add-telegram", entries), [{ t: "check_sent" }]);
  const n = r.state.check;
  r = play(r.state, [{ t: "checked", n, answer: { ok: true, state: "ok" } }, { t: "checked", n, answer: { ok: true, state: "ok" } }]);
  assert.deepEqual([r.state.phase, names(r.sent)], ["saving", ["save:add"]]);
  // Connect cannot start another check while the save is out.
  assert.equal(M.next(r.state, { t: "check_sent" }, entries).state, r.state);
  // Save without checking, pressed twice.
  r = play(M.start("#/assistant/lines/add-telegram", entries), [{ t: "check_sent" }, { t: "checked", answer: { ok: false, error_kind: "plugin_failed" } }, { t: "save_without_checking" }, { t: "save_without_checking" }]);
  assert.deepEqual([r.state.phase, names(r.sent)], ["saving", ["save:add"]]);
  // A refused save goes back to where it was, and may be pressed again.
  r = play(r.state, [{ t: "save_refused" }, { t: "save_without_checking" }]);
  assert.deepEqual([r.state.phase, names(r.sent)], ["saving", ["save:add"]], "after a refusal it may be pressed again");
  // The line picker: Continue pressed twice, refused, back on the picker.
  const lines = [{ address: "+14155550173", kind: "phone", shared: false, status: "active" }];
  r = play(M.start("#/assistant/lines/add-imessage", entries), [{ t: "pick", entry: "dev.pill.linq" }, { t: "check_sent" }, { t: "checked", answer: { ok: true, state: "ok", lines } }, { t: "use_line" }, { t: "use_line" }]);
  assert.deepEqual([r.state.phase, names(r.sent)], ["saving", ["save:add"]]);
  assert.equal(play(r.state, [{ t: "save_refused" }]).state.phase, "line");
  // `saved` counts only for a save that is out.
  const idle = M.start("#/assistant/lines/add-telegram", entries);
  assert.equal(M.next(idle, { t: "saved", channel: "Telegram" }, entries).state, idle);
});

test("the typed line is picked first when the check passes", () => {
  const lines = [
    { address: "+14155550173", kind: "phone", shared: true, status: "active" },
    { address: "+14155550174", kind: "phone", shared: false, status: "active" },
  ];
  const r = play(M.start("#/assistant/lines/add-imessage", entries), [{ t: "pick", entry: "dev.pill.linq" }, { t: "check_sent" }, { t: "checked", typed: "+14155550174", answer: { ok: true, state: "ok", own_address: { kind: "phone", address: "+14155550173" }, lines } }]);
  assert.equal(r.state.line, "+14155550174");
  const own = play(M.start("#/assistant/lines/add-imessage", entries), [{ t: "pick", entry: "dev.pill.linq" }, { t: "check_sent" }, { t: "checked", answer: { ok: true, state: "ok", own_address: { kind: "phone", address: "+14155550174" }, lines } }]);
  assert.equal(own.state.line, "+14155550174", "else the account's own");
});

test("Keep after a switch brings back the kept provider's line, never the one backed out of", () => {
  const sbLines = [{ address: "+14155550111", kind: "phone", shared: false, status: "active" }];
  const lqLines = [{ address: "+14155550222", kind: "phone", shared: false, status: "active" }];
  // Sendblue made on its line +…111, then a switch to Linq that passes its check and shows Linq's line +…222.
  let r = play(M.start("#/assistant/lines/add-imessage", entries), [
    { t: "pick", entry: "dev.pill.sendblue" },
    { t: "check_sent" },
    { t: "checked", answer: { ok: true, state: "ok", account_label: "Sendblue acct", lines: sbLines } },
    { t: "use_line" },
    { t: "saved", channel: "iMessage" },
    { t: "change", step: "choose" },
    { t: "pick", entry: "dev.pill.linq" },
    { t: "check_sent" },
    { t: "checked", answer: { ok: true, state: "ok", account_label: "Linq acct", lines: lqLines } },
  ]);
  assert.equal(r.state.line, "+14155550222");
  // Back out: Keep Sendblue.
  r = play(r.state, [{ t: "change", step: "choose" }, { t: "pick", entry: "dev.pill.sendblue" }]);
  assert.deepEqual([r.state.entry, r.state.line, r.state.account, r.state.lines.map((l) => l.address)], ["dev.pill.sendblue", "+14155550111", "Sendblue acct", ["+14155550111"]]);
  // A later save on the kept provider writes its own number, never Linq's.
  r = play(r.state, [{ t: "change", step: "connect" }, { t: "save_without_checking" }]);
  const cmd = M.saveCommand(r.state, E.sendblue, {});
  assert.equal(cmd.args.settings.from_number, "+14155550111");
  assert.ok(!JSON.stringify(cmd).includes("+14155550222"));
  // A switch that had not passed leaves nothing of the provider it tried.
  const tried = play(M.start("#/assistant/lines/add-imessage", entries), [{ t: "pick", entry: "dev.pill.linq" }, { t: "check_sent" }, { t: "checked", answer: { ok: true, state: "ok" } }, { t: "saved", channel: "iMessage" }, { t: "change", step: "choose" }, { t: "pick", entry: "dev.pill.photon" }, { t: "change", step: "choose" }, { t: "pick", entry: "dev.pill.linq" }]);
  assert.deepEqual([tried.state.lines, tried.state.line], [[], null]);
});

// ------------------------------------------------------------------ Step 4 fix round (Review 1 #13770): removing an unused custom plugin

test("entriesOf keeps the catalog's built_in and channels; Remove plugin and its question read clean", () => {
  const list = M.entriesOf({
    plugins: [
      ...CATALOG,
      { id: "x.signal", name: "Signal", built_in: false, channels: [] },
      { id: "x.matrix", name: "Matrix", built_in: false, channels: ["Matrix"] },
    ],
  });
  const by = Object.fromEntries(list.map((e) => [e.id, e]));
  assert.deepEqual([by["dev.pill.telegram"].built_in, by["dev.pill.telegram"].channels], [true, []]);
  assert.deepEqual([by["x.signal"].built_in, by["x.signal"].channels], [false, []]);
  assert.deepEqual([by["x.matrix"].built_in, by["x.matrix"].channels], [false, ["Matrix"]]);
  // Removable only where attached by hand and unused, on step 2 before any channel is made.
  const at = (id) => M.next(M.openAt({ kind: "add" }, list), { t: "pick", entry: id }, list).state;
  assert.equal(M.pluginRemovable(at("x.signal"), by["x.signal"]), true);
  assert.equal(M.pluginRemovable(at("x.matrix"), by["x.matrix"]), false);
  assert.equal(M.pluginRemovable(at("dev.pill.telegram"), by["dev.pill.telegram"]), false);
  for (const v of [W.WORDS.removePlugin, W.WORDS.removePluginLead, `Remove ${W.who(by["x.signal"])}?`, `${W.who(by["x.signal"])} removed`]) clean(v);
});

test("one word for a read the line failed, not the hub (sync.ts lineDown): the wizard and Updates both ask it; the Channels catalog reads on each line", () => {
  const src = (rel) => asEnglish(readFileSync(new URL(`../src/${rel}`, import.meta.url), "utf8"));
  const sync = src("sync.ts");
  const from = sync.indexOf("const LINE_DOWN");
  const block = sync.slice(from, sync.indexOf("\n}\n", sync.indexOf("export function lineDown")) + 3);
  const js = ts.transpileModule(block, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText.replace(/^export /m, "");
  const lineDown = new Function(`${js}\nreturn lineDown;`)();
  // The engine's own refusals (engine.ts: none open, `offline`; gone before the answer, `the line dropped`), as a
  // rejection of `read` or as a refusal's reason.
  assert.equal(lineDown(new Error("offline")), true);
  assert.equal(lineDown(new Error("the line dropped")), true);
  assert.equal(lineDown("offline"), true);
  assert.equal(lineDown("the line dropped"), true);
  // The hub's own refusals, and anything else, are not.
  assert.equal(lineDown(new Error("the catalog is not readable here")), false);
  assert.equal(lineDown(new Error("Offline")), false);
  assert.equal(lineDown("offline now"), false);
  assert.equal(lineDown({ message: "offline" }), false);
  assert.equal(lineDown(undefined), false);
  assert.equal(lineDown(null), false);
  assert.equal(lineDown(""), false);
  // Neither caller keeps its own copy of the engine's words.
  for (const rel of ["assistant/setup/ChannelSetup.tsx", "settings/Updates.tsx"]) {
    const s = src(rel);
    assert.match(s, /import \{[^}]*\blineDown\b[^}]*\} from "(\.\.\/)+sync";/, rel);
    assert.doesNotMatch(s, /"the line dropped"|LINE_DOWN|lineWent/, rel);
  }
  assert.match(src("assistant/setup/ChannelSetup.tsx"), /if \(!lineDown\(e\)\) return void setFailed\(true\);/);
  // The Channels view's catalog (`useCatalog`) is read again once on each line, after it caught up (`caughtUps`), not
  // only when a row moves; and only once both its lists have loaded (their rows coming in from the copy are not a
  // change), keyed through a memo. Not on the line's opening (`link`): that went up before the welcome and read twice.
  const channels = src("settings/Channels.tsx");
  const use = channels.slice(channels.indexOf("export function useCatalog"), channels.indexOf("function SettingIn"));
  assert.match(use, /const asked = createMemo\(\(\) =>\s*plugins\.loaded\(\) && channels\.loaded\(\)\s*\? `\$\{caughtUps\(\)\}\|/);
  assert.doesNotMatch(use, /\blink\(\)/);
  assert.match(use, /createEffect\(asked, \(key\) => \{\s*if \(!key\) return;/);
  assert.match(channels, /import \{[^}]*\bcaughtUps\b[^}]*\} from "\.\.\/sync";/);
  // Bumped on the engine's raw catch-up edges, never held for a resume.
  assert.match(src("sync.ts"), /pill\.onCaughtUp\(\(\) => setCaughtUps\(\(n\) => n \+ 1\)\);/);
});

test("a catalog an older hub serves raw is said in plain text, and one written out already is as it was", () => {
  const BAD = " Safe\u202Eti\n\tforged\u200B ";
  const SAID = "Safe\\u{202e}ti forged\\u{200b}";
  const raw = {
    id: "x.raw",
    name: "Lab\u202Eved",
    via: "By\u200Bme",
    version: "1\u202E0",
    summary: BAD,
    auth: [{ name: "key", kind: "secret", label: BAD, hint: BAD, placeholder: BAD, pattern: "\\S+" }],
    settings: [{ name: "plan", label: BAD, hint: BAD, placeholder: BAD, default: "auto", options: [{ value: "auto", label: BAD }] }],
    setup_steps: [{ text: BAD, copy: "/new\u202Ebot\n\t/next\ta  b\u000B", url: "https://example.com" }],
    tips: [{ title: BAD, text: BAD, copy: "/set\u200B" }],
    pairing: { mode: "code", required: true, ttl_ms: 1, hint: BAD },
    folded_plugins: [{ id: "x.old", name: "Lab\u202Eved", version: "1\u202E0", channels: [] }],
  };
  const e = M.entryOf(raw);
  assert.deepEqual([e.name, e.via, e.version, e.summary, e.pairing.hint], ["Lab\\u{202e}ved", "By\\u{200b}me", "1\\u{202e}0", SAID, SAID]);
  assert.deepEqual([e.auth[0].name, e.auth[0].label, e.auth[0].hint, e.auth[0].placeholder, e.auth[0].pattern], ["key", SAID, SAID, SAID, "\\S+"]);
  assert.deepEqual([e.settings[0].label, e.settings[0].hint, e.settings[0].placeholder, e.settings[0].default], [SAID, SAID, SAID, "auto"]);
  assert.deepEqual(e.settings[0].options, [{ value: "auto", label: SAID }]);
  assert.deepEqual(e.setup_steps, [{ text: SAID, copy: "/new\\u{202e}bot\n\t/next\ta  b\\u{b}", url: "https://example.com" }]);
  assert.deepEqual(e.tips, [{ title: SAID, text: SAID, copy: "/set\\u{200b}" }]);
  assert.deepEqual(e.folded_plugins, [{ id: "x.old", name: "Lab\\u{202e}ved", version: "1\\u{202e}0", channels: [] }]);
  // What stands in for words left out is said so too; the value sent stays as it is.
  const bare = M.entryOf({ id: "x.bare", settings: [{ name: "plan", options: [{ value: "a\u202Eb" }] }], folded_plugins: [{ id: "x.\u202Eold\u200B" }] });
  assert.deepEqual(bare.settings[0].options, [{ value: "a\u202Eb", label: "a\\u{202e}b" }]);
  assert.deepEqual([bare.folded_plugins[0].id, bare.folded_plugins[0].name], ["x.\u202Eold\u200B", "x.\\u{202e}old\\u{200b}"]);
  // As the hub serves it, and as every one Pill ships reads: nothing changes.
  assert.deepEqual(M.entryOf({ ...e, pairing: { ...e.pairing } }), e);
  for (const p of CATALOG) {
    const read = M.entryOf(p);
    assert.deepEqual([read.summary, read.setup_steps.map((s) => s.text), read.tips.map((x) => x.text)], [p.summary ?? null, (p.setup_steps ?? []).map((s) => s.text), (p.tips ?? []).map((x) => x.text)], p.id);
  }
});
