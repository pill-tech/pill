// Unified UX Stage 3, wave U4-A, the channel setup wizard's page (UNIFIED_SPEC 7.7 and 8.2; slices W2 to W8), with no
// browser. The pure parts are read through `ts.mjs` (`setupModel`, `setupWords`); the page's files are read as source,
// for what the spec binds them to: the frame on both frames, the three steps, a key that is never kept, no webhook,
// no control named "Fix", the client's own wait longer than the hub's, the foot above the keyboard, the QR's size and
// caption, Done's segmented "New senders", and leaving that asks first and keeps a channel that was made.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const UI = { "../ui": 'const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v));' };
const [W, M] = await loadMany(["assistant/setup/setupWords", "assistant/setup/setupModel"], UI);

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));
const SETUP = ["ChannelSetup", "Step", "ChooseStep", "ConnectStep", "KeyField", "HowTo", "LinePicker", "HelloStep", "Qr", "DonePane"].map((f) => [f, source(`assistant/setup/${f}.tsx`)]);
const ALL = SETUP.map(([, s]) => s).join("\n");
/** The code alone: line comments and JSX comments taken out. */
const CODE = ALL.replace(/^\s*\/\/.*$/gm, "").replace(/\{\/\*[\s\S]*?\*\/\}/g, "").replace(/\/\*\*[\s\S]*?\*\//g, "");
const CSS = source("assistant/setup/setup.css");

const CATALOG = JSON.parse(readFileSync(new URL("./fixtures/wizard-catalog.json", import.meta.url), "utf8")).catalog;
const entries = M.entriesOf({ plugins: CATALOG });
const E = Object.fromEntries(entries.map((e) => [e.id.replace("dev.pill.", ""), e]));

// ------------------------------------------------------------------ W2: where the wizard opens

test("W2 openAt: step 1, the providers, step 2, and a plugin's own page", () => {
  const add = M.openAt({ kind: "add" }, entries);
  assert.deepEqual([add.open, add.service, add.entry], ["choose", null, null]);
  const im = M.openAt({ kind: "add", service: "imessage" }, entries);
  assert.deepEqual([im.open, im.service], ["choose", "iMessage"], "add-imessage opens the three providers");
  const tg = M.openAt({ kind: "add", service: "telegram" }, entries);
  assert.deepEqual([tg.open, tg.entry], ["connect", "dev.pill.telegram"]);
  const wa = M.openAt({ kind: "add", service: "whatsapp" }, entries);
  assert.deepEqual([wa.open, wa.entry], ["connect", "dev.pill.whatsapp"]);
  const linq = M.openAt({ kind: "plugin", plugin: "dev.pill.linq" }, entries);
  assert.deepEqual([linq.open, linq.entry], ["connect", "dev.pill.linq"], "a plugin's Add a channel opens at that plugin");
  assert.equal(M.openAt({ kind: "plugin", plugin: "x.gone" }, entries).open, "choose", "a plugin not in the catalog: step 1");
});

test("W2: the three entry points are the Assistant's; the wizard keeps no channel list of its own", () => {
  const page = source("assistant/setup/ChannelSetup.tsx");
  assert.match(page, /export function ChannelSetup\(props: \{ start: SetupStart \}\): JSX\.Element/);
  assert.match(source("assistant/setup/setupModel.ts"), /export type SetupStart = \{ kind: "add"; service\?: string \} \| \{ kind: "resume"; channel: string \} \| \{ kind: "plugin"; plugin: string \}/);
  assert.match(page, /read<Row>\("channels\.catalog"\)/, "the catalog is read when the page opens");
  assert.doesNotMatch(ALL, /\.sort\(/, "the hub orders the entries; the client never sorts");
  assert.doesNotMatch(page, /<main\b/, "drawn inside the Assistant's own main");
  assert.doesNotMatch(ALL, /from "\.\.\/Assistant"/, "no import back into the Assistant");
  assert.match(page, /screen: \{ kind: "assistant", tab: "lines"/, "leaving goes to the Assistant's channels");
  assert.match(page, /sel: `line:\$\{channel\}`/, "Done picks the channel's own row");
});

// ------------------------------------------------------------------ the frame: desktop and phone

test("the frame: the desktop's bar and tool, the phone's step screens, Back and Close", () => {
  let s = M.openAt({ kind: "add" }, entries);
  assert.equal(M.leaveWord(s), "Cancel", "before the channel exists");
  assert.equal(M.leaveWord({ ...s, channel: "Telegram" }), "Finish later", "once it does");
  assert.equal(M.leaveWord({ ...s, open: "done" }), null, "none on Done");
  assert.equal(M.phoneTitle(s, entries, ""), "Choose a channel");
  assert.equal(M.phoneStep(s), "Step 1 of 3");
  assert.equal(M.phoneClose(s), false, "Back is the way out from the first screen");
  assert.deepEqual(M.phoneBack(s), { t: "leave" });
  s = M.openAt({ kind: "add", service: "imessage" }, entries);
  assert.equal(M.phoneTitle(s, entries, ""), "iMessage", "the providers' screen is named by the service");
  assert.equal(M.phoneClose(s), true);
  assert.deepEqual(M.phoneBack(s), { t: "other_channels" });
  s = M.openAt({ kind: "add", service: "telegram" }, entries);
  assert.deepEqual([M.phoneTitle(s, entries, ""), M.phoneStep(s)], ["Connect Telegram", "Step 2 of 3"]);
  assert.deepEqual(M.phoneBack(s), { t: "change", step: "choose" });
  assert.deepEqual(M.phoneBack({ ...s, phase: "line" }), { t: "change", step: "connect" }, "from the line picker, back to the keys");
  assert.deepEqual(M.phoneBack({ ...s, open: "hello" }), { t: "change", step: "connect" });
  assert.deepEqual([M.phoneTitle({ ...s, open: "done" }, entries, "Telegram"), M.phoneStep({ ...s, open: "done" })], ["Telegram is connected", ""]);
  assert.deepEqual(M.phoneBack({ ...s, open: "done" }), { t: "done" });

  const page = source("assistant/setup/ChannelSetup.tsx");
  assert.match(page, /layout="reading"/, "one 760px reading column, centred, the bar on its edges (ruling 25)");
  assert.match(page, /WORDS\.title/, "the desktop's bar: Add a channel");
  assert.match(page, /<IconBtn icon="i-x" label="Close"/);
  assert.match(page, /<Skeleton lines=\{4\} \/>/, "loading: the bar and four skeleton lines");
  assert.match(page, /<Fail text=\{WORDS\.loadFailed\} label=\{WORDS\.tryAgain\}/);
  assert.equal(W.WORDS.loadFailed, "The channels did not load.");
  assert.doesNotMatch(page.replace(/^\s*\/\/.*$/gm, ""), /stepper|class=.{0,40}crumb/i, "no stepper rail, and no crumbs of its own: the trail is the kit's");
  assert.match(page, /bound = c\.to\?\.screen\.kind === "assistant" \? null : c;\s*up\(\);/, "a crumb to another screen (a pop-out's first) goes there, once the setup's own leaving let it");
  assert.match(page, /onCancel=\{\(\) => \(\(bound = null\), dispatch\(\{ t: "keep" \}\)\)\}/, "kept: nowhere to go any more");
});

test("W8: the step's actions are the kit's foot bar on the phone, above the keyboard and the safe area", () => {
  const step = source("assistant/setup/Step.tsx");
  assert.match(step, /<PhoneFoot label=\{props\.label \?\? "Actions"\} class="uw-foot">/);
  // The shell sizes the frame to what the keyboard leaves (`--app-h`): a screen never measures the keyboard itself
  // (section 3.5), or the foot rises a second keyboard's height on iOS (Review 1, P1-2).
  for (const f of readdirSync(resolve(SRC, "assistant/setup"))) assert.doesNotMatch(source(`assistant/setup/${f}`), /visualViewport|--uw-kb/, `${f} reads no keyboard of its own`);
  assert.match(CSS, /html\[data-u-at="phone"\] \.uw \.u-phone-foot \{\s*bottom: 0;/);
  assert.match(CSS, /min-height: 44px;/, "44px buttons in the foot");
  for (const f of ["ConnectStep", "LinePicker", "HelloStep", "DonePane"]) assert.match(source(`assistant/setup/${f}.tsx`), /<Acts>/, `${f} puts its actions in the foot`);
  assert.doesNotMatch(source("assistant/setup/ChooseStep.tsx"), /<Acts>/, "step 1 has no foot");
  assert.match(CSS, /\.uw-connect,\s*\n\.uw-connect-body,[\s\S]*grid-template-columns: minmax\(0, 1fr\);/, "step 2 is one column on both frames");
  // Visual round (owner, "Looks messy"): never `.uw-connect > div`, which caught the step's own Confirm and opened its rows.
  assert.doesNotMatch(CSS, /\.uw-connect > div/);
  assert.match(CSS, /html\[data-u-at="phone"\] \.uw-line \{\s*min-height: 56px;/, "a line row is 56px on the phone (ruling 28)");
});

// ------------------------------------------------------------------ W3: the keys

test("W3: a key lives in its input alone, is read only as a command is sent, and shows discs when not focused", () => {
  const key = source("assistant/setup/KeyField.tsx");
  assert.match(key, /type=\{props\.secret \? \(focused\(\) \? "text" : "password"\)/, "discs whenever it is not focused");
  assert.match(key, /\(\) => \(props\.secret \? null : \(props\.value \?\? ""\)\)/, "the page never feeds a key back into its field");
  // A bound `value` is written again on every re-run of the input's other bindings: a key would be emptied as it is typed.
  assert.doesNotMatch(key, /<input\b(?:(?!\/>)[\s\S])*\svalue=\{/, "no JSX value binding on the field's input");
  assert.match(key, /props\.onInput\(props\.secret \? "" : v\)/, "the page is told a key was typed, never what");
  assert.match(key, /autocomplete=\{props\.secret \? "off"/);
  const page = source("assistant/setup/ChannelSetup.tsx");
  assert.match(page, /for \(const k of keysOf\(e\)\) out\[k\.name\] = els\.get\(k\.name\)\?\.value \?\? "";/, "keys are read from the inputs at that moment");
  assert.match(page, /clearKeys\(e\);/, "and emptied once saved");
  assert.doesNotMatch(ALL, /console\.(log|info|debug|warn|error)/, "nothing is logged");
  assert.doesNotMatch(ALL, /localStorage|sessionStorage|indexedDB/, "nothing is stored");
  assert.doesNotMatch(page, /location\.hash\s*=|history\.(push|replace)State/, "nothing goes in an address");
  assert.doesNotMatch(ALL, /createSignal[^;]*(secret|pasted|key)s?\b/i, "no signal holds a key");
});

test("W3: the client waits longer than the hub, and still takes a late answer", () => {
  assert.ok(W.CHECK_WAIT_MS > 15_000 + 2_000, "past the hub's 15 s and the plugin's stop");
  let s = M.openAt({ kind: "add", service: "telegram" }, entries);
  s = M.next(s, { t: "check_sent" }, entries).state;
  const n = s.check;
  s = M.next(s, { t: "check_lost", n }, entries).state;
  assert.deepEqual([s.phase, s.lost], ["keys", n]);
  const late = M.next(s, { t: "checked", n, answer: { ok: true, state: "ok" } }, entries);
  assert.equal(late.state.phase, "saving", "the late pass is taken");
  assert.deepEqual(late.effects, [{ save: "add" }]);
  const page = source("assistant/setup/ChannelSetup.tsx");
  assert.match(page, /setTimeout\(\(\) => \{\s*if \(!alive \|\| cur\.phase !== "asking" \|\| cur\.check !== n\) return;\s*dispatch\(\{ t: "check_lost", n \}\);/);
  assert.match(page, /\}, CHECK_WAIT_MS\)\);/, "kept as the page's check timer, cleared when it goes");
});

test("W3: troubles land on their field, a rate limit counts down, and no control reads Fix", () => {
  const connect = source("assistant/setup/ConnectStep.tsx");
  assert.match(connect, /aria-disabled=\{busy\(\) \|\| waiting\(\) \? "true" : undefined\}/, "Connect is aria-disabled while it waits");
  assert.match(connect, /rateLimitText\(c\(\)\.rateFirst/, "the countdown sentence");
  assert.match(connect, /WORDS\.saveWithoutChecking/);
  assert.match(connect, /WORDS\.details/, "detail only inside Details, in mono");
  assert.match(connect, /askingButton\(e\(\)\)/, "Asking {X}…");
  assert.match(connect, /readOnly=\{busy\(\)\}/, "fields read only while it asks");
  const page = source("assistant/setup/ChannelSetup.tsx");
  assert.match(page, /if \(x\.focus\.to === "field"\) focusField\(x\.focus\.name, x\.focus\.more\);\s*else focusConnect\(\);/);
  assert.match(page, /localTroubles\(e, values, kept\(\)\)/, "what the client finds itself never asks the hub");
  // Ruling 2: no control is named "Fix", in any word the wizard draws.
  assert.doesNotMatch(CODE, />\s*Fix\s*</);
  assert.doesNotMatch(CODE, /["'`]Fix["'` ]/);
  for (const v of Object.values(W.WORDS)) assert.ok(!/\bFix\b/.test(v), v);
  assert.equal(W.rateLimitText("Linq asked to slow down.", 30_000), "Linq asked to slow down. You can try again in 0:30.");
  assert.equal(W.rateLimitText("Linq asked to slow down.", 0), "Linq asked to slow down. You can try again now.");
});

test("W3: Enter moves to the next empty field and connects from the last; More settings holds the optional ones", () => {
  const connect = source("assistant/setup/ConnectStep.tsx");
  assert.match(connect, /\.uw-main \.u-input/);
  assert.match(connect, /WORDS\.moreSettings/);
  assert.match(connect, /e\(\)\.settings\.filter\(\(f\) => !f\.required\)/);
  assert.match(source("assistant/setup/KeyField.tsx"), /<Select/, "a setting with options is the native select (ruling 41)");
});

// ------------------------------------------------------------------ W4: lines and making the channel

test("W4: the line picker is one radio group; a line that cannot be picked says why", () => {
  const lp = source("assistant/setup/LinePicker.tsx");
  assert.match(lp, /role="radiogroup"/);
  assert.match(lp, /role="radio"/);
  assert.match(lp, /aria-disabled=\{pickable\(l\) \? "false" : "true"\}/);
  assert.match(lp, /lineReason\(l, props\.entry\)/);
  assert.match(lp, /ArrowDown/, "the arrows move the pick");
  assert.equal(W.lineReason({ address: "+1", kind: "phone", shared: false, in_use_by: "iMessage" }, E.linq), "In use by iMessage");
  // A passed check with lines opens the picker; Continue saves a new channel with `setting_up`.
  let s = M.openAt({ kind: "plugin", plugin: "dev.pill.linq" }, entries);
  s = M.next(s, { t: "check_sent" }, entries).state;
  const lines = [
    { address: "+14155550132", kind: "phone", shared: false, status: "active" },
    { address: "+14155550199", kind: "phone", shared: true, status: "pending" },
  ];
  s = M.next(s, { t: "checked", n: s.check, answer: { ok: true, state: "ok", lines } }, entries).state;
  assert.deepEqual([s.phase, s.line], ["line", "+14155550132"]);
  const go = M.next(s, { t: "use_line" }, entries);
  assert.deepEqual(go.effects, [{ save: "add" }]);
  const cmd = M.saveCommand(go.state, E.linq, { api_token: "tok" }, []);
  assert.equal(cmd.name, "channel.add");
  assert.equal(cmd.args.setting_up, true);
  assert.equal(cmd.args.assistant, true);
  assert.equal(cmd.args.settings.from_number, "+14155550132");
  assert.deepEqual(cmd.args.own_address, { kind: "phone", address: "+14155550132" });
});

test("W4: a half-made channel resumes from its row: a good one says hello again, a troubled one checks with no keys", () => {
  const good = M.resume(entries, { name: "Telegram", plugin: "dev.pill.telegram" }, { state: "good" });
  assert.equal(good.state.open, "hello");
  assert.deepEqual(good.effects, [{ send: "channel.pair_start", args: { channel: "Telegram" } }]);
  const bad = M.resume(entries, { name: "iMessage", plugin: "dev.pill.photon" }, { state: "down" });
  assert.equal(bad.state.open, "connect");
  const check = M.resumeCheck({ name: "iMessage", plugin: "dev.pill.photon" }, { project_id: "p1", nope: 3 });
  assert.deepEqual(check.args, { plugin: "dev.pill.photon", channel: "iMessage", settings: { project_id: "p1" }, secrets: [] });
  assert.deepEqual([...M.keptKeys(bad.state, E.photon, [])], ["api_key"], "the hub keeps its key: empty keeps it");
  assert.deepEqual([...M.keptKeys(bad.state, E.photon, ["api_key"])], [], "a key the hub no longer holds is asked again");
  assert.deepEqual([...M.keptKeys(M.openAt({ kind: "add" }, entries), E.photon)], [], "nothing is kept before the channel exists");
  const stored = M.storedSettings(E.linq, { from_number: "+14155550132", plan: "hobby", secret_thing: 1 });
  assert.deepEqual([stored.from_number, stored.plan], ["+14155550132", "hobby"]);
  assert.match(source("assistant/setup/ChannelSetup.tsx"), /resumeCheck\(channel, \(row\.settings \?\? \{\}\) as Row\)/);
});

// ------------------------------------------------------------------ W5: hello, with no webhook

test("W5: pairing is the client asking again; no webhook anywhere; a tight loop is never asked", () => {
  assert.doesNotMatch(CODE, /webhook/i, "no webhook in any file of the page");
  const page = source("assistant/setup/ChannelSetup.tsx");
  assert.match(page, /name === "channel\.pair_finish"/);
  assert.match(page, /PAIR_GAP_MS/);
  assert.ok(M.PAIR_GAP_MS >= 1_000);
  assert.match(page, /gen !== pairGen/, "an answer to a pairing that was replaced is dropped");
  assert.match(page, /PAIR_START_WAIT_MS\)/, "no answer to pair_start in 15 seconds");
  // The model: start, the show, waiting answers asked again, then paired finishes the setup.
  let s = M.openAt({ kind: "add", service: "telegram" }, entries);
  s = M.next(s, { t: "check_sent" }, entries).state;
  s = M.next(s, { t: "checked", n: s.check, answer: { ok: true, state: "ok" } }, entries).state;
  let step = M.next(s, { t: "saved", channel: "Telegram" }, entries);
  assert.deepEqual(step.effects, [{ send: "channel.pair_start", args: { channel: "Telegram" } }]);
  step = M.next(step.state, { t: "pairing", show: M.showOf({ kind: "channel_pairing", channel: "Telegram", show: { kind: "link", value: "https://t.me/bot?start=x", code: "/start x", ttl_ms: 600000 } }), now: 0 }, entries);
  assert.deepEqual(step.effects, [{ send: "channel.pair_finish", args: { channel: "Telegram" } }]);
  step = M.next(step.state, { t: "paired", answer: M.pairedOf({ kind: "channel_paired", channel: "Telegram", paired: false, state: "waiting" }) }, entries);
  assert.deepEqual(step.effects, [{ send: "channel.pair_finish", args: { channel: "Telegram" } }], "waiting: ask again");
  step = M.next(step.state, { t: "paired", answer: M.pairedOf({ kind: "channel_paired", channel: "Telegram", paired: true, label: "Sam Rivera" }) }, entries);
  assert.equal(step.state.open, "done");
  assert.deepEqual(step.effects, [{ send: "channel.update", args: { channel: "Telegram", setting_up: false } }]);
});

test("W5: each state of step 3 has its words, the QR is 168px with its caption, and the phone draws none unless it is all there is", () => {
  const hello = source("assistant/setup/HelloStep.tsx");
  for (const w of ["startingText", "waitingText", "stoppedText", "pairNoAnswer", "WORDS.skip", "WORDS.cancelSetup", "newShowButton"]) assert.match(hello, new RegExp(w.replace(".", "\\.")), w);
  assert.match(hello, /show\(\)\?\.kind === "qr" \? show\(\)!\.value : !phone\(\) \? link\(\) : null/);
  assert.match(hello, /<Show when=\{!e\(\)\.pairing\.required\}>/, "Skip for now only where pairing is not required");
  assert.match(CSS, /\.uw-qr-p,\s*\n\.uw-qr-p > svg \{\s*width: 168px;\s*height: 168px;/);
  const qr = source("assistant/setup/Qr.tsx");
  assert.match(qr, /qrSvg\(props\.text/, "the app's own encoder");
  assert.match(qr, /"Or scan with your phone"/);
  assert.equal(W.stoppedText("expired", E.linq, "code").text, "This phrase expired.");
  assert.equal(W.stoppedText("cancelled", E.telegram, "link_or_code").button, "Start again");
  assert.equal(W.helloResult({ kind: "nothing" }), "Nothing to do here");
});

test("W5: Open only goes to a safe address; the phrase opens Messages with it", () => {
  const hello = source("assistant/setup/HelloStep.tsx");
  assert.match(hello, /\/\^\(https:\|tg:\)\/i/, "a link is https or the app's own scheme");
  assert.match(hello, /`sms:\$\{show\.to\}&body=\$\{encodeURIComponent/);
  // The hub's answers, typed: anything else reads as none.
  assert.equal(M.showOf({ kind: "channel_checked" }), null);
  assert.equal(M.pairedOf({ kind: "channel_pairing" }), null);
  assert.equal(M.checkedOf({ kind: "channel_paired", ok: true }), null);
  const c = M.checkedOf({ kind: "channel_checked", ok: false, state: "invalid", error_kind: "rate_limited", retry_after_ms: 30000, chat_url: "javascript:alert(1)", lines: [{ address: "+1", kind: "phone" }, { kind: "phone" }] });
  assert.deepEqual([c.error_kind, c.retry_after_ms, c.chat_url, c.lines.length], ["rate_limited", 30000, null, 1]);
});

// ------------------------------------------------------------------ W6: Done

test("W6 Done: connected, how to write, New senders as one segmented control, the plan, Done and Add another channel", () => {
  const done = source("assistant/setup/DonePane.tsx");
  assert.match(done, /<Seg label=\{WORDS\.newSenders\}/, "one segmented control on both frames");
  assert.match(done, /NEW_SENDER_RULES\(\)\.map/);
  assert.match(done, /WORDS\.whoCanWrite/, "a channel that reaches only you says who can write");
  assert.match(done, /<Show when=\{!phone\(\)\}>\s*<h2/, "the phone's bar says it is connected; the body does not again");
  assert.match(done, /WORDS\.addAnother/);
  assert.deepEqual(W.NEW_SENDER_RULES().map((r) => r.name), ["Text me to approve", "Hold in Requests", "Ignore"], "the three shipped rules (ruling 12)");
  assert.deepEqual(M.ruleCommand("Telegram", "hold_silent"), { name: "assistant.line.update", args: { line: "Telegram", unknown: "hold_silent" } });
  assert.equal(W.doneHeading("Telegram"), "Telegram is connected");
  assert.match(source("assistant/setup/ChannelSetup.tsx"), /if \(s\.open === "done"\) \{\s*if \(s\.channel\) toast\(`\$\{madeName\(s\)\} saved`\);\s*return out\(s\.channel\);\s*\}/, "Done leaves for the channel's row, saying it is saved");
});

// ------------------------------------------------------------------ W7: change and leave

test("W7: every choice changes until Done; leaving with keys typed asks once and keeps a channel that was made", () => {
  let s = M.openAt({ kind: "add", service: "telegram" }, entries);
  s = M.next(s, { t: "typed" }, entries).state;
  const asked = M.next(s, { t: "leave" }, entries);
  assert.deepEqual(asked.state.confirm, { kind: "leave" });
  assert.deepEqual(M.next(asked.state, { t: "confirm" }, entries).effects, [{ go: "lines" }], "leaving removes nothing");
  const page = source("assistant/setup/ChannelSetup.tsx");
  assert.match(page, /holdReload\(\)/, "a reload waits while keys are typed (shell/unsaved)");
  assert.match(page, /cancelSheet\(savedName\(\)\)/);
  assert.match(page, /switchSheet\(savedName\(\)/);
  assert.match(page, /leaveSheet\(\)/);
  assert.match(page, /<Confirm/, "the kit's confirm (ruling 19)");
  assert.match(page, /text: "Setup incomplete", subtitle: `\$\{madeName\(s\)\} is saved`, action: \{ label: "Resume setup", run: \(\) => toSetup\(channel\) \}/, "a made channel stays, to finish from its row or the toast");
  assert.match(source("assistant/setup/Step.tsx"), /<Show when=\{v\(\)\.change\}>/, "Change on a folded step, none on Done");
  const views = M.stepsOf({ ...s, open: "done" }, entries);
  assert.ok(views.every((v) => !v.change), "nothing changes after Done");
});

// ------------------------------------------------------------------ a catalog icon

test("an icon the hub did not sanitise is drawn only as plain shapes, as a mask", () => {
  assert.equal(M.safeIcon('<svg viewBox="0 0 24 24"><path d="M1 1h2"/></svg>'), '<svg viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg"><path d="M1 1h2"/></svg>');
  assert.equal(M.safeIcon('<svg viewBox="0 0 24 24" onload="x()"><circle cx="1" cy="1" r="1" style="fill:red"/></svg>'), '<svg viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg"><circle cx="1" cy="1" r="1"/></svg>', "handlers and styles go");
  for (const bad of [
    '<svg><script>alert(1)</script></svg>',
    '<svg><a href="https://x"><path d="M0 0"/></a></svg>',
    '<svg><use href="#x"/></svg>',
    '<svg><style>*{}</style></svg>',
    '<svg><path fill="url(https://x)" d="M0 0"/></svg>',
    '<svg><foreignObject></foreignObject></svg>',
    '<!DOCTYPE svg><svg></svg>',
    '<svg><path d="M0 0">',
    '<div></div>',
    "",
    null,
  ])
    assert.equal(M.safeIcon(bad), null, String(bad));
  assert.doesNotMatch(source("assistant/setup/ChooseStep.tsx"), /innerHTML/, "never into the page");
});

test("a package's icon is a mask over the theme's ink, so currentColor reads in Dark and Light alike", () => {
  const choose = source("assistant/setup/ChooseStep.tsx");
  assert.match(choose, /<span class="u-ic uw-pic uw-pic-mask" style=\{\{ "--uw-pic": iconMask\(svg\(\)\) \}\} aria-hidden="true" \/>/);
  assert.doesNotMatch(choose, /<img\b/, "no picture: an <img> SVG is its own document, where currentColor is black");
  assert.match(CSS, /\.uw-pic-mask \{\s*display: inline-block;\s*background: currentColor;\s*-webkit-mask: var\(--uw-pic\) center \/ contain no-repeat;\s*mask: var\(--uw-pic\) center \/ contain no-repeat;\s*\}/);
  assert.match(CSS, /@media \(forced-colors: active\) \{\s*\.uw-pic-mask \{\s*background: CanvasText;/, "still drawn under forced colours");
  // The value never leaves its url("..."): a sanitised icon's quotes, and any backslash or newline, are percent-encoded.
  const safe = M.safeIcon('<svg viewBox="0 0 24 24" stroke="currentColor"><title>a "b" \\ c</title><path d="M1 1h2"/></svg>');
  const mask = M.iconMask(safe);
  assert.ok(mask.startsWith('url("data:image/svg+xml;charset=utf-8,') && mask.endsWith('")'), mask);
  assert.doesNotMatch(mask.slice(5, -2), /["\\\n\r]/, "nothing that can close the url");
  assert.equal(decodeURIComponent(mask.slice(5, -2).replace("data:image/svg+xml;charset=utf-8,", "")), safe);
  // iconMask on its own, given a raw string with every character that could end the url early: still one url("...").
  const raw = '<svg>"\\)\'\n\r</svg>';
  assert.equal(raw.length, 17, "a double quote, a backslash, a parenthesis, an apostrophe, a newline and a return");
  const own = M.iconMask(raw);
  assert.match(own, /^url\("data:image\/svg\+xml;charset=utf-8,[^"\\\n\r]*"\)$/, own);
  assert.equal(own.indexOf('")'), own.length - 2, "the url closes only at its end");
  assert.equal(decodeURIComponent(own.slice(5, -2).replace("data:image/svg+xml;charset=utf-8,", "")), raw, "and reads back whole");
});

test("the providers' panel: three to a row, four two by two, more in rows of three; no heading over nothing", () => {
  // Four in three columns left the fourth alone on a row (#17542, #18700): two by two now. The rules follow the rows.
  assert.match(CSS, /\.uw-provs \{\s*display: grid;\s*grid-template-columns: repeat\(3, minmax\(0, 1fr\)\);/);
  assert.match(CSS, /\.uw-provs:is\(\[data-n="2"\], \[data-n="4"\]\) \{\s*grid-template-columns: repeat\(2, minmax\(0, 1fr\)\);\s*\}/);
  assert.match(CSS, /\.uw-provs:not\(\[data-n="4"\]\) > \.uw-prov:nth-child\(3n \+ 1\),\s*\.uw-provs\[data-n="4"\] > \.uw-prov:nth-child\(2n \+ 1\) \{\s*border-inline-start: 0;\s*\}/);
  assert.match(CSS, /\.uw-provs:not\(\[data-n="4"\]\) > \.uw-prov:nth-child\(n \+ 4\),\s*\.uw-provs\[data-n="4"\] > \.uw-prov:nth-child\(n \+ 3\) \{\s*border-top: 1px solid var\(--u-rule\);\s*padding-top: 16px;\s*\}/);
  const choose = source("assistant/setup/ChooseStep.tsx");
  assert.match(choose, /<div class="uw-provs u-panel u-on-panel" data-n=\{svc\(\)\.entries\.length\}>/, "the count the CSS reads");
  // Each part keeps its place in the card's five rows (the subgrid), its heading only over something.
  assert.match(choose, /<div class="uw-prov-k">\s*<Show when=\{needs\(e\(\)\)\.length\}>\s*<h5>\{WORDS\.whatYouNeed\}<\/h5>/);
  assert.match(choose, /<div class="uw-prov-k">\s*<Show when=\{plansOf\(e\(\)\)\.length \|\| e\(\)\.tips\.length\}>\s*<h5>\{WORDS\.plansAndLimits\}<\/h5>/);
  assert.match(CSS, /\.uw-prov \{\s*display: grid;\s*grid-template-rows: subgrid;\s*grid-row: span 5;/);
});

test("every sentence the page writes itself is plain: no em dash, no raw code", () => {
  const words = [...ALL.matchAll(/>\s*([A-Z][^<>{}]{3,})\s*</g)].map((m) => m[1].trim());
  for (const w of words) {
    assert.ok(!/[—–·]/.test(w), w);
    assert.ok(!/\b(setting_up|error_kind|pair_start|pair_finish)\b/.test(w), w);
  }
});

// ------------------------------------------------------------ Step 4 fix round (Review 1 #10686)

test("P2-3: the dock stays away for the wizard's whole life, by the shell's own rule for its addresses", async () => {
  // The page writes nothing of the dock's (Review 2, P1-1): `dockShown` hides it on every wizard address.
  const page = source("assistant/setup/ChannelSetup.tsx");
  assert.doesNotMatch(page, /dataset\.uDock|data-u-dock/, "no dock write of the page's own");
  const { dockShown } = await load("shell/dock");
  const at = (screen) => dockShown({ project: null, screen });
  assert.equal(at({ kind: "assistant", tab: "lines", add: true }), false, "#/assistant/lines/add");
  for (const sel of ["add-imessage", "add-telegram", "add:dev.pill.linq", "setup:iMessage", "setup/iMessage (Linq)"]) assert.equal(at({ kind: "assistant", tab: "lines", sel }), false, sel);
  for (const sel of ["line:Telegram", "plugins/dev.pill.linq", "plugins/attach", "plugins/create", "rtn_01"]) assert.equal(at({ kind: "assistant", tab: "lines", sel }), true, sel);
  assert.equal(at({ kind: "assistant", tab: "lines" }), true, "the Channels list keeps it");
  assert.equal(at({ kind: "assistant", tab: "requests", sel: "add-x" }), true, "only the Channels tab's addresses");
  // P2-2: the frame's padding is beaten at the frame's own specificity (0,6,0), on the phone too.
  assert.match(source("design/assistant.css"), /\.bd \.app\.r27>\.main\.asx\.asetup\{padding:0;gap:0\}/, "the kit's own gutters and an edge-to-edge foot");
});

test("Minors: the check's timer goes with the page; one live region; Keep keeps the stored settings; Cancel setup on a stopped hello", () => {
  const page = source("assistant/setup/ChannelSetup.tsx");
  assert.match(page, /clearTimeout\(checkTimer\);\s*\/\/ A pairing still out ends with the page\./, "cleared on unmount");
  assert.match(page, /if \(!alive \|\| cur\.phase !== "asking" \|\| cur\.check !== n\) return;/);
  assert.match(page, /import \{ announce \} from "\.\.\/\.\.\/shell\/Announcer";/);
  assert.doesNotMatch(page, /<Live\b/, "no page-local live region");
  assert.match(page, /const row = s\.channel && s\.entry === s\.saved \? channels\(\)\.find\(\(c\) => str\(c\.name\) === s\.channel\) : undefined;\s*setVals\(row \? storedSettings\(e, row\.settings\) : defaultsOf\(e\)\);/);
  assert.equal((page.match(/focusShown\(\);/g) ?? []).length >= 2, true, "opening the wizard moves the focus (ruling 11)");
  const hello = source("assistant/setup/HelloStep.tsx");
  assert.doesNotMatch(hello, /<Show when=\{!phone\(\)\}>\{cancel\(\)\}<\/Show>/, "a stopped hello keeps Cancel setup on the phone");
  const connect = source("assistant/setup/ConnectStep.tsx");
  assert.equal((connect.match(/<LinePicker\b/g) ?? []).length, 1, "one picker while picking and saving: Continue keeps its focus");
  assert.match(source("assistant/setup/KeyField.tsx"), /autocorrect="off"/);
  assert.match(CSS, /\.uw-in-b::before \{/, "Paste and Clear have the tap floor's press area");
});

// ------------------------------------------------------------------ step 1's custom plugins (the sidebar's Plugins retired)

test("step 1: Custom plugins under the services, Attach a plugin and Create a plugin with an agent, no foot", () => {
  const choose = source("assistant/setup/ChooseStep.tsx");
  assert.match(choose, /onAttach: \(\) => void;\s*onCreate: \(\) => void;\s*\/\*\*[\s\S]*?\*\/\s*onRemoveFolded: \(plugin: FoldedPlugin, name: string\) => Promise<string \| null>;\s*\}\): JSX\.Element/);
  // Under the services' own list, not inside a service's providers.
  const list = choose.indexOf("<List card label={WORDS.channelsList}");
  const more = choose.indexOf('<div class="uw-more-plugins" data-uw-part="custom-plugins">');
  const providers = choose.indexOf("{(svc) => (\n          <Show");
  assert.ok(list > 0 && more > list && more < providers, "Custom plugins follows the services, before the providers' panel");
  // M6: one level under the page's heading on each frame: an h2 under the phone's h1 bar, an h3 under the desktop's step h2.
  assert.match(choose, /<Show when=\{phone\(\)\} fallback=\{<h3 class="uw-h3">\{WORDS\.customPlugins\}<\/h3>\}>\s*<h2 class="uw-h3">\{WORDS\.customPlugins\}<\/h2>\s*<\/Show>\s*<List card label=\{WORDS\.customPlugins\} class="uw-rows">/);
  assert.match(choose, /name=\{WORDS\.attachPlugin\}\s*second=\{WORDS\.attachPluginSub\}\s*chevron\s*ref=\{\(el\) => el\.setAttribute\("data-uw-focus", "attach-row"\)\}\s*onClick=\{\(\) => props\.onAttach\(\)\}/, "the Attach row is where Back and Cancel return the focus (M3)");
  assert.match(choose, /<Row icon=\{<Ic i="i-compose" class="u-ic uw-pic" \/>\} name=\{WORDS\.createPlugin\} second=\{WORDS\.createPluginSub\} chevron onClick=\{\(\) => props\.onCreate\(\)\} \/>/);
  assert.doesNotMatch(choose, /<Acts>/, "step 1 still has no foot");
  // M11: the kit's section rhythm: 28px above the head (the column's 12px gap and 16), 8px under it, 6px on the phone.
  assert.match(CSS, /\.uw-choose \{\s*display: grid;\s*grid-template-columns: minmax\(0, 1fr\);\s*gap: 12px;\s*\}/);
  assert.match(CSS, /\.uw-more-plugins \{\s*display: grid;\s*grid-template-columns: minmax\(0, 1fr\);\s*gap: 8px;\s*margin-top: 16px;\s*\}/);
  assert.match(CSS, /html\[data-u-at="phone"\] \.uw-more-plugins \{\s*gap: 6px;\s*\}/);
  assert.match(CSS, /\.uw-attach \.stf \{\s*padding: 0 0 calc\(24px \+ var\(--u-safe-b, 0px\)\);\s*\}/, "room under the actions at the scroll's end");
});

test("step 1: Attach a plugin opens the shipped form in the page's place, the wizard in its trail, then the new plugin at Connect", () => {
  const page = source("assistant/setup/ChannelSetup.tsx");
  assert.match(page, /onAttach=\{openAttach\} onCreate=\{createPlugin\}/);
  assert.match(page, /const \[attaching, setAttaching\] = createSignal\(false/);
  assert.match(page, /title=\{attaching\(\) \? WORDS\.attachPlugin :/);
  assert.match(page, /sub=\{attaching\(\) \? undefined :/);
  assert.match(page, /trail=\{<ScreenTrail here=\{\(\) => \(attaching\(\) \? \[\{ to: shownPlace\(\), key: "setup", run: closeAttach, label: WORDS\.title \}\] : \[\]\)\}/, "Add a channel stands above it, on every frame");
  assert.match(page, /<Show when=\{!attaching\(\)\}>\s*<Show\s+when=\{phone\(\)\}/, "no tool while the form is open");
  assert.match(page, /<Match when=\{attaching\(\)\}>\s*<div class="uw-attach">\s*<Show when=\{!reloadingAttach\(\)\} fallback=\{<Skeleton lines=\{3\} \/>\}>\s*\{attachForm\(\)\}/, "the form gives way to a skeleton while the catalog is read again");
  assert.match(page, /const attachForm = \(\) => \{\s*const gen = attachGen;\s*return <AttachPlugin kind="channel" done=\{\(attached\) => void finishAttach\(attached, gen\)\} \/>;/, "each form is drawn for its own opening");
  const finish = page.slice(page.indexOf("async function finishAttach("), page.indexOf("const attachForm ="));
  assert.match(finish, /if \(attached === undefined\) \{\s*if \(gen === attachGen\) closeAttach\(\);\s*return;\s*\}/, "Cancel: step 1 as it was");
  assert.match(finish, /const before = ents;/);
  assert.match(finish, /await read<Row>\("channels\.catalog"\);\s*if \(!alive\) return tell\(\);\s*if \(gen !== attachGen\) \{[^}]*return takeLate\(answer, seq\);\s*\}\s*\/\/[^\n]*\n\s*if \(seq > applied\) takeList\(answer, seq\);\s*fresh = freshAttached\(before, ents\);/);
  assert.match(page, /function takeList\(answer: Row, seq: number\) \{[^}]*ents = entriesOf\(answer\);\s*setEntries\(ents\);/);
  assert.match(finish, /\} catch \{/, "a failed read never leaves the form stuck");
  assert.match(finish, /setAttaching\(false\);[\s\S]*const here = !cur\.channel && cur\.open === "choose";\s*if \(fresh\.entry && here\) dispatch\(\{ t: "pick", entry: fresh\.entry\.id \}\);\s*else if \(fresh\.folded && here\) focusFolded\(fresh\.folded\.plugin\.id\);\s*else focusShown\(\);/);
  // The model takes a pick of the new entry from step 1 straight to Connect, with no channel made.
  const fresh = M.entryOf({ id: "x.signal", name: "Signal", auth: [{ name: "token", kind: "secret", label: "Token", required: true }] });
  const s = M.next(M.openAt({ kind: "add" }, entries), { t: "pick", entry: "x.signal" }, [...entries, fresh]).state;
  assert.deepEqual([s.open, s.entry, s.channel ?? null], ["connect", "x.signal", null]);
});

test("step 1: Create a plugin with an agent opens an unsent discussion with the channel plugin brief", () => {
  const page = source("assistant/setup/ChannelSetup.tsx");
  assert.match(page, /import \{ discussBrief, go \} from "\.\.\/\.\.\/route";/);
  assert.match(page, /import \{ newChannelPlugin \} from "\.\.\/\.\.\/settings\/briefs";/);
  const create = page.slice(page.indexOf("function createPlugin("), page.indexOf("// ---------------------------------------------------------------- step 2"));
  assert.match(create, /leftUnfinished\(cur\);/);
  assert.match(create, /discussBrief\(newChannelPlugin\(\)\);/);
  assert.doesNotMatch(create, /thread\.(create|send)/, "nothing is sent for the owner");
});

// ------------------------------------------------------------------ Step 4 fix round (Review 1 #13770, Audit #13800)

/** A function's body in a source, from its head to the next head given. */
const between = (src, from, to) => src.slice(src.indexOf(from), src.indexOf(to, src.indexOf(from) + from.length));

test("P2-1: an attach that answers after its form was left toasts and step 1 lists it; the page never moves for it", () => {
  const page = source("assistant/setup/ChannelSetup.tsx");
  assert.match(page, /const \[reloadingAttach, setReloadingAttach\] = createSignal\(false/);
  assert.match(page, /let attachGen = 0;/);
  const open = between(page, "function openAttach(", "function closeAttach(");
  const close = between(page, "function closeAttach(", "async function finishAttach(");
  for (const [name, body] of [["openAttach", open], ["closeAttach", close]]) assert.match(body, /attachGen\+\+;\s*setReloadingAttach\(false\);/, `${name} starts a new opening`);
  const finish = between(page, "async function finishAttach(", "const attachForm =");
  assert.match(finish, /async function finishAttach\(attached: string \| undefined, gen: number\)/);
  // A Cancel from a form already left closes nothing.
  assert.match(finish, /if \(gen === attachGen\) closeAttach\(\);/);
  // Attached: one toast (the toast host is a polite live region already: M1), told once whichever way it ends; a stale
  // form only reads the list again.
  assert.match(finish, /let told = false;\s*const tell = \(folded\?: Folded \| null\) => \{\s*if \(told\) return;\s*told = true;\s*if \(folded\) toast\(\{ text: `\$\{attached \|\| folded\.plugin\.name\} attached`, subtitle: foldedNote\(folded\.host\) \}\);\s*else toast\(`\$\{name\} attached`\);\s*\};/);
  assert.match(finish, /const name = attached \|\| "The plugin";/);
  assert.equal((finish.match(/toast\(/g) ?? []).length, 2, "the toast's two shapes, both behind `told`");
  assert.match(finish, /if \(!alive \|\| gen !== attachGen\) \{\s*tell\(\);\s*if \(alive\) readLate\(\);\s*return;\s*\}/);
  assert.doesNotMatch(finish, /\bsay\(/, "M1: said once, by the toast");
  // Before the guard nothing is touched: no entries, no attaching, no dispatch, no focus.
  const head = finish.slice(0, finish.indexOf("if (!alive || gen !== attachGen) {"));
  for (const touch of ["setEntries(", "setAttaching(", "takeList(", "dispatch(", "focusShown(", "ents ="]) assert.ok(!head.includes(touch), `${touch} before the stale guard`);
  // The catalog read again: the skeleton up before the late list is waited for (#17891 P2-2: the form's Attach is live
  // again once `done` returns), guarded again once it answers, and cleared in finally.
  assert.match(finish, /setReloadingAttach\(true\);\s*try \{\s*\/\/[^\n]*\n\s*if \(lateRead\) await lateRead;/);
  assert.match(finish, /\} finally \{\s*if \(alive && gen === attachGen\) setReloadingAttach\(false\);\s*\}/);
  // #17891 P2-2: left during the late list's wait, it reads again; left during its own read, it takes what it read
  // (quietly, as a late list). A failed read leaves it for the next opening.
  assert.match(finish, /if \(lateRead\) await lateRead;\s*if \(!alive\) return tell\(\);\s*if \(gen !== attachGen\) \{\s*tell\(\);\s*return readLate\(\);\s*\}/);
  assert.match(finish, /const answer = await read<Row>\("channels\.catalog"\);\s*if \(!alive\) return tell\(\);\s*if \(gen !== attachGen\) \{\s*\/\/[^\n]*\n\s*tell\(freshAttached\(before, entriesOf\(answer\)\)\.folded\);\s*return takeLate\(answer, seq\);\s*\}/);
  assert.match(finish, /\} catch \{\s*tell\(\);\s*\/\/[^\n]*\n\s*if \(!alive \|\| gen !== attachGen\) return;/);
  assert.equal((finish.match(/if \(!alive \|\| gen !== attachGen\) return;/g) ?? []).length, 1, "only a failed read drops the list");
  assert.equal((finish.match(/readLate\(\);/g) ?? []).length, 2, "left before its read: read again, at both guards");
});

test("P2-2 (#14593): a late attach's plugin is listed on step 1 at once, quietly, and a later attach knows it is not new", () => {
  const page = source("assistant/setup/ChannelSetup.tsx");
  const late = between(page, "function readLate(", "async function finishAttach(");
  // Read again, numbered as it is asked, and taken only while step 1 is open and no list asked after it was taken (a
  // removal, another attach): #17891 Minor 1, lists asked, not lists taken.
  assert.match(late, /const seq = \+\+asked;/);
  assert.match(late, /await read<Row>\("channels\.catalog"\);\s*if \(alive\) takeLate\(answer, seq\);/);
  assert.match(late, /function takeLate\(answer: Row, seq: number\) \{\s*if \(seq <= applied\) return;\s*if \(cur\.open !== "choose"\) \{\s*lateStale = seq;\s*return;\s*\}\s*takeList\(answer, seq\);\s*\}/);
  // Every list taken is the newest asked, and a deferred re-read asked before it is done with.
  assert.match(late, /function takeList\(answer: Row, seq: number\) \{\s*applied = seq;\s*if \(seq > lateStale\) lateStale = 0;\s*ents = entriesOf\(answer\);\s*setEntries\(ents\);\s*\}/);
  // The page never moves for it: no dispatch, no focus, the form (open or not) left alone.
  for (const touch of ["dispatch(", "focusShown(", "focus(", "setAttaching(", "setReloadingAttach(", "attachGen", "toast("]) assert.ok(!late.includes(touch), `${touch} in readLate`);
  // Away from step 1, it waits for step 1 to open again.
  const moved = between(page, "function moved(", "function dispatch(");
  assert.match(moved, /if \(lateStale && s\.open === "choose" && was\.open !== "choose"\) readLate\(\);/);
  assert.match(page, /let lateStale = 0;/);
  // A later attach takes its `before` only once the late list is in: the plugin attached late is not its new one.
  const finish = between(page, "async function finishAttach(", "const attachForm =");
  assert.ok(finish.indexOf("if (lateRead) await lateRead;") > 0 && finish.indexOf("if (lateRead) await lateRead;") < finish.indexOf("const before = ents;"), "the late list before the snapshot");
  // Every read is numbered as asked, so an older late read never overwrites a newer list.
  assert.doesNotMatch(page, /catalogGen/);
  assert.match(finish, /const seq = \+\+asked;\s*const answer = await read<Row>/);
  assert.match(finish, /if \(seq > applied\) takeList\(answer, seq\);/);
  const remove = between(page, "async function removePlugin(", "const valuesNow =");
  // A removal's read is asked after the removal: no list asked before it is taken over it, even when the read fails.
  assert.match(remove, /const seq = \+\+asked;\s*let answer: Row \| null = null;\s*try \{\s*answer = await read<Row>\("channels\.catalog"\);/);
  assert.match(remove, /if \(answer && seq > applied\) takeList\(answer, seq\);/);
  assert.match(remove, /if \(g\.seq > applied\) takeList\(g\.answer, g\.seq\);/);
  assert.match(remove, /applied = Math\.max\(applied, g\.seq\);\s*ents = ents\.filter\(\(x\) => x\.id !== g\.id\);\s*setEntries\(ents\);/);
});

test("#17891 P2-1: step 1's lists are keyed by service name and provider id, so a list read again keeps each row (and a focus on it)", () => {
  const choose = source("assistant/setup/ChooseStep.tsx");
  assert.match(choose, /<For each=\{services\(\)\} keyed=\{\(s\) => s\.name\}>/);
  assert.equal((choose.match(/<For each=\{svc\(\)\.entries\} keyed=\{\(e\) => e\.id\}>/g) ?? []).length, 2, "both provider lists, desktop and phone");
  assert.doesNotMatch(choose, /<For each=\{(services\(\)|svc\(\)\.entries)\}>/, "never by object: servicesOf builds new ones on every read");
});

test("M3 (#14434): the attach form's phone fields keep their own type, and name no token the page does not define", () => {
  assert.doesNotMatch(CSS, /\.uw-attach \.fld input \{[^}]*font-size/);
  assert.doesNotMatch(CSS, /--u-fs-input/);
});

test("P2-1 M2: only one new entry opens at Connect; two, or none, leave step 1 to pick from", () => {
  const page = source("assistant/setup/ChannelSetup.tsx");
  const finish = between(page, "async function finishAttach(", "const attachForm =");
  assert.match(finish, /fresh = freshAttached\(before, ents\);/);
  assert.match(finish, /if \(fresh\.entry && here\)/);
  assert.doesNotMatch(finish, /ents\.find\(/, "never the first new entry of several");
  const a = M.entryOf({ id: "x.a", name: "A", built_in: false });
  const b = M.entryOf({ id: "x.b", name: "B", built_in: false });
  assert.deepEqual(M.freshAttached(entries, [...entries, a]), { entry: a, folded: null });
  assert.deepEqual(M.freshAttached(entries, [...entries, a, b]), { entry: null, folded: null }, "two: neither");
  assert.deepEqual(M.freshAttached(entries, entries), { entry: null, folded: null }, "none: neither");
});

test("M3: Back and Cancel from the form return the focus to the Attach a plugin row", () => {
  const page = source("assistant/setup/ChannelSetup.tsx");
  const close = between(page, "function closeAttach(", "async function finishAttach(");
  assert.match(close, /root\?\.querySelector<HTMLElement>\("\[data-uw-focus='attach-row'\]"\)/);
  assert.match(close, /if \(row\) row\.focus\(\{ preventScroll: false \}\);\s*else focusShown\(\);/);
});

test("P2-1: the shipped form's Attach says Attaching while the hub probes the plugin", () => {
  const attach = source("settings/AttachPlugin.tsx");
  assert.match(attach, /data-busy=\{attaching\(\) \? "" : undefined\}>\s*\{attaching\(\) \? "Attaching" : "Attach"\}/);
  assert.match(attach, /disabled=\{!ready\(\) \|\| attaching\(\)\}/);
});

test("P1-1: the catalog's built_in and channels reach each entry; only an unused plugin attached by hand can be removed", () => {
  // The shipped ones read as built in, with the channels on them.
  assert.ok(entries.every((e) => e.built_in === true && Array.isArray(e.channels)));
  const mine = M.entryOf({ id: "x.signal", name: "Signal", built_in: false, channels: [] });
  assert.deepEqual([mine.built_in, mine.channels], [false, []]);
  const used = M.entryOf({ id: "x.signal", name: "Signal", built_in: false, channels: ["Signal", 3, null, "", "Family"] });
  assert.deepEqual(used.channels, ["Signal", "Family"], "names only");
  // An older hub that sends neither: built in, no channels (never offered for removal).
  const old = M.entryOf({ id: "x.old", name: "Old" });
  assert.deepEqual([old.built_in, old.channels], [true, []]);
  const list = [...entries, mine];
  const at = M.next(M.openAt({ kind: "add" }, list), { t: "pick", entry: "x.signal" }, list).state;
  assert.equal(at.open, "connect");
  assert.equal(M.pluginRemovable(at, mine), true, "attached by hand, unused, keys asked for");
  assert.equal(M.pluginRemovable(at, undefined), false);
  assert.equal(M.pluginRemovable(at, { ...mine, built_in: true }), false, "one Pill ships stays");
  assert.equal(M.pluginRemovable(at, { ...mine, channels: ["Signal"] }), false, "one a channel runs on stays");
  assert.equal(M.pluginRemovable({ ...at, channel: "Signal" }, mine), false, "not once a channel is made on it");
  assert.equal(M.pluginRemovable({ ...at, changing: true }, mine), false, "not while a channel's provider is changed");
  for (const phase of ["asking", "saving", "line"]) assert.equal(M.pluginRemovable({ ...at, phase }, mine), false, `not while ${phase}`);
  assert.equal(M.pluginRemovable({ ...at, open: "choose" }, mine), false, "only on step 2");
});

test("P1-1: step 2's Remove plugin asks first, sends plugin.remove, and goes back to step 1 without the plugin", () => {
  const connect = source("assistant/setup/ConnectStep.tsx");
  // Apart from Connect's actions: on the desktop under the form and Good to know; on the phone inside the form, above
  // the foot bar that holds Connect, never stranded under it (visual round).
  const body = connect.slice(connect.indexOf("return (\n    <div class=\"uw-connect\""));
  const acts = body.indexOf("<Acts>");
  const phoneRm = body.indexOf("<Show when={phone()}>{removeRow()}</Show>");
  assert.ok(phoneRm > 0 && phoneRm < acts, "the phone's Remove plugin before the foot bar");
  assert.match(body, /<Show when=\{!phone\(\)\}>\s*<GoodToKnow entry=\{e\(\)\} \/>\s*\{removeRow\(\)\}\s*<\/Show>/, "the desktop's after Good to know");
  assert.ok(body.indexOf("{removeRow()}", acts) > body.indexOf("</Acts>"), "the desktop's after the form's actions");
  assert.match(connect, /<Show when=\{c\(\)\.removable && !busy\(\)\}>\s*<div class="uw-plugin-rm">\s*<Btn\s+kind="danger"/);
  assert.match(connect, /<div class="uw-connect-body" hidden=/, "its own class: no `.uw-connect > div` rule reaches the Confirm");
  // Refused for good (the list read again: not removable now): the reason alone, one Close; else asked again as it was.
  assert.match(connect, /const blocked = \(\) => !!removeWhy\(\) && !c\(\)\.removable;/);
  assert.match(connect, /<Confirm\s+open=\{removeAsk\(\)\}\s+title=\{blocked\(\) \? cantRemove\(who\(e\(\)\)\) : `Remove \$\{who\(e\(\)\)\}\?`\}\s+lead=\{blocked\(\) \? "" : WORDS\.removePluginLead\}\s+ok=\{blocked\(\) \? "" : WORDS\.removePlugin\}\s+safe=\{blocked\(\) \? WORDS\.close : undefined\}\s+danger\s+busy=\{removeBusy\(\)\}\s+why=\{removeWhy\(\)\}/);
  assert.equal(W.cantRemove("Kite Chat"), "Can't remove Kite Chat");
  assert.equal(W.WORDS.close, "Close");
  assert.match(connect, /const why = await c\(\)\.removePlugin\(\);\s*setRemoveBusy\(false\);\s*if \(why\) return void setRemoveWhy\(why\);/, "a refusal stays in the question, in the hub's words");
  assert.match(connect, /setRemoveAsk\(false\);\s*flush\(\);\s*c\(\)\.removed\(\);/, "removed: the question closes, then step 1 opens");
  assert.equal(W.WORDS.removePlugin, "Remove plugin");
  assert.equal(W.WORDS.removePluginLead, "Pill stops loading it. You can attach it again later.");
  const page = source("assistant/setup/ChannelSetup.tsx");
  assert.match(page, /get removable\(\) \{\s*return pluginRemovable\(st\(\), entry\(\)\);\s*\}/);
  const remove = between(page, "async function removePlugin(", "// ---------------------------------------------------------------- opening");
  assert.match(remove, /if \(!e \|\| !pluginRemovable\(cur, e\)\) return null;/);
  // Refused: the hub's words for the question, and the catalog read again behind it, as step 1's Remove does.
  assert.match(remove, /if \(!out\.ok && \(!answer \|\| entriesOf\(answer\)\.some\(\(x\) => x\.id === e\.id\)\)\) \{\s*if \(answer && seq > applied\) takeList\(answer, seq\);\s*return out\.reason;\s*\}/);
  // Mi-1 (Review 1 #39395): said at once, before the list is read again or the wizard is checked; removed elsewhere, said so.
  assert.match(remove, /const out = await act\("plugin\.remove", \{ plugin: e\.id \}\);\s*(\/\/[^\n]*\n\s*)?if \(out\.ok\) toast\(`\$\{who\(e\)\} removed`\);\s*if \(!alive\) return null;/);
  assert.match(remove, /if \(!out\.ok\) toast\(`\$\{who\(e\)\} was already removed`\);\s*gone = \{ id: e\.id, answer, seq \};/);
  assert.match(remove, /if \(g\.seq > applied\) takeList\(g\.answer, g\.seq\);/, "the catalog read again");
  assert.match(remove, /ents = ents\.filter\(\(x\) => x\.id !== g\.id\);/, "or the list shown, less the plugin");
  assert.match(remove, /cur = openAt\(\{ kind: "add" \}, ents\);\s*setSt\(cur\);\s*moved\(was, cur\);/, "step 1 afresh, its heading the focus");
  // Nothing moves in removePlugin itself: step 1 opens from `removed`, once the question has closed.
  const before = remove.slice(0, remove.indexOf("function removed()"));
  for (const touch of ["openAt(", "setSt(", "moved("]) assert.ok(!before.includes(touch), `${touch}: not under the open question`);
  assert.match(page, /removePlugin,\s*removed,/);
});

test("P2-2: the found plugins are a flat list of rows in the wizard, every target 44px to a finger", () => {
  // Not the browser's grooved fieldset: no border, no padding, a grid of rows on the control colour.
  assert.match(CSS, /\.uw-attach \.popts \{\s*display: grid;[\s\S]*?margin: 0;\s*padding: 0;\s*border: 0;\s*\}/);
  assert.match(CSS, /\.uw-attach \.popt \{[\s\S]*?background: var\(--u-step\);[\s\S]*?\}/);
  assert.match(CSS, /\.uw-attach \.popt\.on \{\s*outline: 2px solid var\(--u-text\);/, "the picked row");
  assert.match(CSS, /\.uw-attach \.popt:has\(> input:focus-visible\) \{\s*outline: 2px solid var\(--u-text\);/, "a focus ring on the row");
  for (const sel of ["\\.chxb", "\\.chxt", "\\.chxd", "\\.stfb", "\\.stfa"]) assert.match(CSS, new RegExp(`\\.uw-attach ${sel} \\{`), sel);
  // Only the kit's tokens: no raw colour in the attach rules.
  const attach = CSS.slice(CSS.indexOf("/* ── Attach a plugin"), CSS.indexOf("/* ── step 2's Remove plugin"));
  assert.doesNotMatch(attach, /#[0-9a-f]{3,8}\b|rgb\(/i);
  assert.doesNotMatch(attach, /var\(--(?!u-)/, "only --u-* tokens");
  // 44px on the phone and to a coarse pointer, for the fields, the buttons and the rows.
  assert.match(CSS, /html\[data-u-at="phone"\] \.uw-attach :is\(\.fld, \.btn\) \{\s*height: 44px;\s*min-height: 44px;\s*\}/);
  assert.match(CSS, /html\[data-u-at="phone"\] \.uw-attach \.popt \{\s*min-height: 56px;\s*\}/);
  assert.match(CSS, /@media \(pointer: coarse\) \{\s*\.uw-attach :is\(\.fld, \.btn\) \{\s*height: 44px;\s*min-height: 44px;\s*\}\s*\.uw-attach \.popts \{\s*gap: 8px;\s*\}\s*\.uw-attach \.popt \{\s*min-height: 56px;\s*\}/);
  assert.match(CSS, /\.uw-plugin-rm \{\s*display: grid;\s*justify-items: start;/, "Remove plugin on the column's start edge");
});

test("Step 3 visual audit (#14251): the checks wrap inside a 390px phone and the actions keep room under them", () => {
  // Never wider than the screen: the attach pane, the checks' one column, a long check name.
  assert.match(CSS, /\.uw-attach \{\s*min-width: 0;\s*\}/);
  assert.match(CSS, /\.uw-attach \.apc \{\s*grid-template-columns: minmax\(0, 1fr\);\s*min-width: 0;\s*\}/, "one column; the panel is the form's own, as in Settings");
  assert.match(CSS, /\.uw-attach \.apcn,\s*\.uw-attach \.apcn > b \{\s*min-width: 0;\s*overflow-wrap: anywhere;\s*\}/, "a long check name wraps");
  // 24px and the safe area under Cancel, Check again and Attach at the end of the scroll.
  assert.match(CSS, /\.uw-attach \.stf \{\s*padding: 0 0 calc\(24px \+ var\(--u-safe-b, 0px\)\);\s*\}/);
});

// ------------------------------------------------------------------ folded duplicates (#18805)

test("#18805: the catalog's folded_plugins reach each entry; an older hub's entry has none", () => {
  assert.ok(entries.every((e) => Array.isArray(e.folded_plugins) && e.folded_plugins.length === 0), "the fixture's hub says nothing of them: none");
  const host = M.entryOf({
    id: "dev.pill.sendblue",
    name: "iMessage",
    via: "Sendblue",
    built_in: true,
    folded_plugins: [
      { id: "dev.someone.sendblue", name: "iMessage (sendblue)", version: "0.1.0", channels: [] },
      { id: "", name: "No id" },
      { id: "dev.someone.used", name: "Used", version: "", channels: ["Work", 3, null, ""] },
      "junk",
      { id: "dev.someone.bare" },
    ],
  });
  assert.deepEqual(host.folded_plugins, [
    { id: "dev.someone.sendblue", name: "iMessage (sendblue)", version: "0.1.0", channels: [] },
    { id: "dev.someone.used", name: "Used", version: "", channels: ["Work"] },
    { id: "dev.someone.bare", name: "dev.someone.bare", version: "", channels: [] },
  ]);
  assert.deepEqual(M.entryOf({ id: "x", name: "X", folded_plugins: null }).folded_plugins, []);
});

test("#18805: removableFolded lists each unused folded plugin once, in the catalog's order; freshAttached tells a folded attach", () => {
  const f = (id, channels = []) => ({ id, name: id, version: "1.0.0", channels });
  const linq = M.entryOf({ id: "dev.pill.linq", name: "iMessage", via: "Linq", built_in: true, folded_plugins: [f("x.imessage"), f("x.used", ["Work"])] });
  const kite = M.entryOf({ id: "x.kite", name: "Kite", built_in: false, folded_plugins: [f("x.kite.old"), f("x.imessage")] });
  const list = [...entries, linq, kite];
  const removable = M.removableFolded(list);
  assert.deepEqual(
    removable.map((r) => [r.plugin.id, r.host.id]),
    [
      ["x.imessage", "dev.pill.linq"],
      ["x.kite.old", "x.kite"],
    ],
    "one a channel runs on is not offered; each once",
  );
  assert.deepEqual(M.removableFolded(entries), [], "none: nothing to list");
  // An attach that folds into a built-in entry: no new entry, one plugin newly folded.
  const before = [...entries, M.entryOf({ id: "dev.pill.linq", name: "iMessage", via: "Linq", built_in: true })];
  const after = [...entries, linq];
  const one = M.freshAttached(before, [...entries, M.entryOf({ id: "dev.pill.linq", name: "iMessage", via: "Linq", built_in: true, folded_plugins: [f("x.imessage")] })]);
  assert.deepEqual([one.entry, one.folded?.plugin.id, one.folded?.host.id], [null, "x.imessage", "dev.pill.linq"]);
  // A newer one attached by hand: the older, once an entry, now folds into it; the new entry is the one attached.
  const older = M.entryOf({ id: "x.kite.old", name: "Kite", built_in: false });
  const newer = M.entryOf({ id: "x.kite", name: "Kite", built_in: false, folded_plugins: [f("x.kite.old")] });
  assert.deepEqual(M.freshAttached([...entries, older], [...entries, newer]), { entry: newer, folded: null });
  // Two folded at once is not surely the one attached.
  assert.deepEqual(M.freshAttached(before, after), { entry: null, folded: null }, "two newly folded: neither");
});

test("Wave A N1: a nameless plugin attached by hand, dropped beside providers all attached by hand, is listed to be removed", () => {
  // The hub folds a nameless one only into a provider Pill ships; beside hand-attached providers it is its own entry,
  // which offered() drops as a bare fallback. Without removableFolded it is offered nowhere and cannot be removed.
  const acme = M.entryOf({ id: "x.chat.acme", name: "Chat", via: "Acme", built_in: false, summary: "Chat through Acme, hosted" });
  const beta = M.entryOf({ id: "x.chat.beta", name: "Chat", via: "Beta", built_in: false });
  const bare = M.entryOf({ id: "x.chat", name: "Chat", built_in: false, version: "0.3.0" });
  const list = [...entries, acme, bare, beta];
  assert.deepEqual(M.offeredServices(list).find((x) => x.name === "Chat").entries.map((e) => e.id), ["x.chat.acme", "x.chat.beta"], "not offered");
  const rows = M.removableFolded(list);
  assert.deepEqual(rows.map((r) => [r.plugin.id, r.plugin.name, r.plugin.version, r.host.id]), [["x.chat", "Chat", "0.3.0", "x.chat.acme"]]);
  assert.equal(W.foldedNote(rows[0].host, rows[0].beside), "Replaced by Chat with Acme or Beta");
  // After the hub's folded ones, each once: one also folded by the hub is listed as the hub folded it.
  const linq = M.entryOf({ id: "dev.pill.linq", name: "iMessage", via: "Linq", built_in: true, folded_plugins: [{ id: "x.imessage", name: "iMessage", version: "1.0.0", channels: [] }] });
  assert.deepEqual(M.removableFolded([...entries, linq, ...list.slice(entries.length)]).map((r) => r.plugin.id), ["x.imessage", "x.chat"]);
  // Not listed: offered after all (kept by this setup's pick or the channel's), run by a channel, built-in, or alone.
  assert.deepEqual(M.removableFolded(list, { saved: null, entry: "x.chat" }), [], "picked in this setup: offered");
  assert.deepEqual(M.removableFolded(list, { saved: "x.chat", entry: null }), [], "the channel's: offered");
  assert.deepEqual(M.removableFolded([...entries, acme, M.entryOf({ id: "x.chat", name: "Chat", built_in: false, channels: ["Work"] })]), [], "a channel runs on it");
  assert.deepEqual(M.removableFolded([...entries, acme, M.entryOf({ id: "x.chat", name: "Chat", built_in: true })]), [], "built-in: never removed");
  assert.deepEqual(M.removableFolded([...entries, M.entryOf({ id: "x.solo", name: "Solo", built_in: false })]), [], "alone, a bare entry is the service itself");
  // An entry says its plugin's version; an older hub's says none.
  assert.equal(M.entryOf({ id: "x", name: "X" }).version, "");
  // The hub's folded ones keep their note: no `beside`.
  assert.equal(W.foldedNote({ name: "Kite", via: null, built_in: false }, []), "Replaced by newer Kite");
});

test("#18805: a folded plugin's row says what replaces it, plainly", () => {
  assert.equal(W.foldedNote({ name: "iMessage", via: "Linq", built_in: true }), "Replaced by built-in iMessage with Linq");
  assert.equal(W.foldedNote({ name: "Kite", via: null, built_in: false }), "Replaced by newer Kite");
  assert.equal(W.WORDS.remove, "Remove");
  assert.equal(W.WORDS.foldedList, "Replaced custom plugins");
  for (const w of [W.foldedNote({ name: "A", via: "B", built_in: true }), W.WORDS.remove, W.WORDS.foldedList]) assert.ok(!/[—–·.]$|[—–]/.test(w), w);
});

test("#18805: two folded plugins under one name read apart by their version; a name of its own reads alone", () => {
  const a = { id: "x.chat.a", name: "Chat", version: "1.0.0", channels: [] };
  const b = { id: "x.chat.b", name: "chat ", version: "v2.1.0", channels: [] };
  const c = { id: "x.kite", name: "Kite", version: "0.3.0", channels: [] };
  const shown = [a, b, c];
  assert.equal(W.foldedName(a, shown), "Chat v1.0.0");
  assert.equal(W.foldedName(b, shown), "chat  v2.1.0", "the same name, any case or spacing; one leading v");
  assert.equal(W.foldedName(c, shown), "Kite", "a name of its own: no version");
  assert.equal(W.foldedName(a, [a]), "Chat", "alone: no version");
  assert.equal(W.foldedName({ ...a, version: "" }, shown), "Chat", "no version to tell it by: its name");
});

test("folded removal: the toast says the name the question said, a same-name copy with its version, one alone bare", () => {
  // What ChooseStep hands removeFolded (the question's `name`) and what removeFolded toasts with it.
  const twinA = { id: "dev.test.twin-a", name: "iMessage (Linq)", version: "0.2.0", channels: [] };
  const twinB = { id: "dev.test.twin-b", name: "imessage (linq)", version: "0.3.0", channels: [] };
  const kite = { id: "dev.test.kite", name: "Kite", version: "1.0.0", channels: [] };
  const shown = [twinA, twinB, kite];
  const title = (p) => `Remove ${W.foldedName(p, shown)}?`;
  const toast = (p) => `${W.foldedName(p, shown)} removed`;
  assert.equal(title(twinA), "Remove iMessage (Linq) v0.2.0?");
  assert.equal(toast(twinA), "iMessage (Linq) v0.2.0 removed", "same-name twin: versioned, as the title");
  assert.equal(toast(twinB), "imessage (linq) v0.3.0 removed");
  assert.equal(toast(kite), "Kite removed", "a name of its own: bare");
  assert.equal(`${W.foldedName(twinA, [twinA])} removed`, "iMessage (Linq) removed", "alone: bare");
});

test("serviceLine: each provider once, case aside, the first spelling and the hub's order kept", () => {
  const e = (via) => ({ via, summary: `Through ${via}` });
  assert.equal(W.serviceLine([e("Linq"), e("Photon"), e("Sendblue"), e("Linq")]), "Through Linq, Photon or Sendblue");
  assert.equal(W.serviceLine([e("Linq"), e("linq"), e("Photon"), e("SENDBLUE"), e("Sendblue ")]), "Through Linq, Photon or SENDBLUE", "case aside: the first spelling");
  assert.equal(W.serviceLine([e("Sendblue"), e("Linq"), e("sendblue")]), "Through Sendblue or Linq", "the hub's order, not sorted");
  assert.equal(W.serviceLine([e("Linq"), e("Linq")]), "Through Linq", "two copies under one provider: it once");
  assert.equal(W.serviceLine([e("Linq"), { via: null, summary: "x" }, e("Photon")]), "Through Linq or Photon", "no provider: left out");
  assert.equal(W.serviceLine([e("Linq"), e("Photon"), e("Sendblue")]), "Through Linq, Photon or Sendblue", "unchanged with none repeated");
  assert.equal(W.serviceLine([{ via: "Linq", summary: " One provider. " }]), "One provider.", "one entry: its summary");
  // M2 (#33323): several entries, none naming a provider: the first summary, never a bare "Through ".
  assert.equal(W.serviceLine([{ via: null, summary: "" }, { via: " ", summary: " A bot chat. " }]), "A bot chat.");
  assert.equal(W.serviceLine([{ via: null, summary: null }, { via: "", summary: null }]), "", "nothing to say: nothing, never \"Through \"");
});

test("M1 (#33323): step 2's fields are keyed by name, so a list read again behind a refusal keeps a key typed", () => {
  const connect = source("assistant/setup/ConnectStep.tsx");
  assert.match(connect, /<For each=\{keys\(\)\} keyed=\{\(f\) => f\.name\}>/);
  assert.match(connect, /<For each=\{main\(\)\} keyed=\{\(f\) => f\.name\}>/);
  assert.match(connect, /<For each=\{rest\(\)\} keyed=\{\(f\) => f\.name\}>/);
  assert.doesNotMatch(connect, /<For each=\{(keys|main|rest)\(\)\}>/, "never by object: takeList builds new entries on every read");
  assert.match(connect, /const field = \(f: \(\) => FieldSpec, secret: boolean\) =>/, "the field reads its spec as it is now");
  // Cancel behind a refusal that took its Remove away: Connect, named, never a neighbour.
  assert.match(connect, /const returnTo = \(\): HTMLElement \| null => \(removeBtn\?\.isConnected \? null : \(root\?\.querySelector<HTMLElement>\("\.uw-go"\) \?\? null\)\);/);
  assert.match(connect, /onCancel=\{\(\) => !removeBusy\(\) && setRemoveAsk\(false\)\}\s*returnTo=\{returnTo\}/);
  assert.match(connect, /ref=\{\(el\) => \(removeBtn = el\)\}/);
});

test("Visual round (owner: Looks messy): the Confirm's rows touch, its rhythm is even, a refusal for good only closes, and step 2's foot ends the phone's screen", () => {
  const sheet = source("kit/Sheet.tsx");
  const css = readFileSync(new URL("../src/design/unified.css", import.meta.url), "utf8");
  const setupCss = readFileSync(new URL("../src/assistant/setup/setup.css", import.meta.url), "utf8");
  // No caller's `ancestor > div` gap reaches a sheet's rows: two classes, above any such rule.
  assert.match(css, /\.u-sheet\.u-sheet-in \{\s*(\/\*[\s\S]*?\*\/\s*)?gap: 0;/);
  // Head, body and foot in one rhythm, the phone's own after its sheet parts.
  assert.match(css, /\.u-confirm > \.u-sheet-h \{\s*min-height: 0;\s*padding: 20px 20px 8px;\s*\}/);
  assert.match(css, /\.u-confirm > \.u-sheet-b \{\s*padding: 0 20px 16px;\s*\}/);
  assert.match(css, /\.u-confirm > \.u-sheet-f \{\s*padding: 4px 20px 18px;\s*\}/);
  assert.match(css, /html\[data-u-at="phone"\] \.u-confirm > \.u-sheet-h \{\s*min-height: 0;\s*padding: 14px 16px 6px;\s*\}/);
  assert.match(css, /html\[data-u-at="phone"\] \.u-confirm > \.u-sheet-b \{\s*padding: 0 16px 12px;\s*\}/);
  assert.match(css, /html\[data-u-at="phone"\] \.u-confirm > \.u-sheet-f \{\s*padding: 4px 16px 4px;\s*\}/);
  // The reason read as the lead is, in the text's colour; the mark alone in the fault's.
  assert.match(css, /\.u-confirm \.u-sheet-b > \.u-note\.fault \{\s*margin: 0;\s*color: var\(--u-text\);\s*font: var\(--u-t-read\);\s*\}/);
  assert.match(css, /\.u-confirm \.u-sheet-b > \.u-sheet-d \+ \.u-note\.fault \{\s*margin-top: 12px;\s*\}/);
  assert.match(css, /\.u-confirm \.u-sheet-b > \.u-note\.fault > \.u-ic \{\s*flex: none;[\s\S]*?color: var\(--u-fault\);/);
  // A Confirm with no action: only its safe button, which takes the focus the action held.
  assert.match(sheet, /<Show when=\{props\.ok\}>\s*<Btn kind=\{props\.danger \? "danger" : "pri"\}/);
  assert.match(sheet, /const actionGone = createMemo\(\(\) => isOpen\(\) && !props\.ok\);\s*createEffect\(actionGone, \(gone\) => \{\s*if \(gone\) requestAnimationFrame\(\(\) => safe\?\.isConnected && document\.activeElement !== safe && safe\.focus\(\)\);/);
  // The phone: step 2 fills the screen, its foot bar at the foot, the column's dock room given back.
  // The page's body a column, its column growing in it (never a percentage height, which a scroller may not resolve).
  assert.match(setupCss, /html\[data-u-at="phone"\] \.uw-page > \.u-body:has\(> \.u-col > \.uw-screen\[data-open="connect"\]\) \{\s*display: flex;\s*flex-direction: column;\s*\}/);
  assert.match(setupCss, /html\[data-u-at="phone"\] \.uw-page > \.u-body > \.u-col:has\(> \.uw-screen\[data-open="connect"\]\) \{\s*display: flex;\s*flex: 1 0 auto;\s*flex-direction: column;\s*padding-bottom: 0;\s*\}/);
  assert.match(setupCss, /html\[data-u-at="phone"\] \.uw-connect-body > \.uw-form > \.u-phone-foot \{\s*margin-top: auto;\s*\}/);
});

test("N2 + M3 (#33323): the library mounts the kit's windows, so finalFocus=\"none\" is read; a named return comes into view", () => {
  const sheet = source("kit/Sheet.tsx");
  assert.doesNotMatch(sheet, /<Show when=\{props\.open\}>/, "never unmade by the kit before the dialog's own close");
  // Backdrop and content straight under the root; the caller's body inside them, only while open.
  assert.match(sheet, /persistentElements=\{KEEP\}>\s*<DialogBackdrop class="u-scrim" \/>\s*<DialogContent/);
  assert.match(sheet, /persistentElements=\{KEEP\}>\s*<AlertDialogBackdrop class="u-scrim" onClick=/);
  assert.match(sheet, /<DialogContent[^>]*?\sfinalFocus="none"\s/, "Sheet's content");
  assert.match(sheet, /<AlertDialogContent class="[^"]*u-confirm" initialFocus=\{\(\) => safe \?\? null\} finalFocus="none"/, "Confirm's content");
  assert.equal((sheet.match(/>\s*<Show when=\{isOpen\(\)\}>/g) ?? []).length, 2, "Sheet's and Confirm's bodies");
  // Gone at once as before: no empty window seen on its way out.
  const css = readFileSync(new URL("../src/design/unified.css", import.meta.url), "utf8");
  assert.match(css, /\.u-sheet\.u-sheet-in\[data-ending-style\],\s*\.u-scrim\[data-ending-style\] \{\s*display: none;\s*\}/);
  // The first hand-off brings the control into view at its nearest edge, once.
  // Mi-2 (Review 1 #39395): on the first frame it holds the focus in either branch, given it or holding it already.
  assert.match(sheet, /if \(document\.activeElement === to\) held\+\+;\s*else \{\s*held = 0;\s*if \(!to\.closest\("\[inert\]"\)\) focusQuietly\(to, \(\) => to\.focus\(\{ preventScroll: true \}\)\);\s*\}\s*(\/\/[^\n]*\n\s*)?if \(!shown && document\.activeElement === to\) \{\s*shown = true;\s*to\.scrollIntoView\(\{ block: "nearest" \}\);\s*\}/);
  assert.equal((sheet.match(/scrollIntoView\(/g) ?? []).length, 1, "one scroll, never one per frame");
});

test("#18805: step 1 lists folded plugins under Custom plugins, each a plain row with Remove, only while adding", () => {
  const choose = source("assistant/setup/ChooseStep.tsx");
  const more = choose.slice(choose.indexOf('<div class="uw-more-plugins"'), choose.indexOf("<Confirm"));
  // After the two action rows, a list of its own: never inside the Attach or Create rows, never a button in a button.
  assert.ok(more.indexOf("<Show when={folded().length}>") > more.indexOf("name={WORDS.createPlugin}"), "under the two rows");
  assert.match(more, /<List card label=\{WORDS\.foldedList\} class="uw-rows uw-folded">/);
  assert.match(more, /<For each=\{folded\(\)\} keyed=\{\(f\) => f\.plugin\.id\}>/);
  const row = more.slice(more.indexOf('<li class="uw-folded-row">'), more.indexOf("</li>", more.indexOf('<li class="uw-folded-row">')));
  assert.doesNotMatch(row, /onClick=\{\(\) => props\./, "the row itself is plain: no press of its own");
  assert.match(row, /icon=\{<Ic i="i-plug" class="u-ic uw-pic" \/>\}/);
  assert.match(row, /<span class="uw-folded-n">\{f\(\)\.plugin\.name\}<\/span>\s*<Show when=\{f\(\)\.plugin\.version\}>\s*<span class="uw-folded-v">/);
  assert.match(row, /second=\{foldedNote\(f\(\)\.host, f\(\)\.beside\)\}/);
  assert.match(row, /trail=\{\s*<Btn\s+kind="danger"\s+aria-label=\{`Remove \$\{foldedName\(f\(\)\.plugin, shownFolded\(\)\)\}`\}\s+ref=\{\(el\) => el\.setAttribute\("data-uw-focus", `folded-\$\{f\(\)\.plugin\.id\}`\)\}/);
  assert.match(row, /\{WORDS\.remove\}/);
  // Only while adding: a channel made, or one moving provider, keeps step 1 as it was.
  assert.match(choose, /const folded = \(\) => \(props\.state\.channel \|\| props\.state\.changing \? \[\] : removableFolded\(props\.entries, props\.state\)\);/);
  // The standard question, the hub's refusal kept in it.
  // Refused for good (no longer listed once the list is read again): the reason alone, one Close (visual round).
  assert.match(choose, /const blockedFolded = \(\) => !!removeWhy\(\) && !!target\(\) && !folded\(\)\.some\(\(f\) => f\.plugin\.id === target\(\)!\.plugin\.id\);/);
  // Its own comment above it, never between `returnTo`'s JSDoc and `returnTo` (Review 2 nit).
  assert.match(choose, /const blockedFolded = [^\n]*\n\s*\/\*\*\s*\n\s*\* Where the question gives the focus back:[\s\S]*?\*\/\s*const returnTo = /);
  assert.match(choose, /<Confirm\s+open=\{!!target\(\)\}\s+title=\{blockedFolded\(\) \? cantRemove\(target\(\)\?\.name \?\? ""\) : `Remove \$\{target\(\)\?\.name \?\? ""\}\?`\}\s+lead=\{blockedFolded\(\) \? "" : WORDS\.removePluginLead\}\s+ok=\{blockedFolded\(\) \? "" : WORDS\.removePlugin\}\s+safe=\{blockedFolded\(\) \? WORDS\.close : undefined\}\s+danger\s+busy=\{removeBusy\(\)\}\s+why=\{removeWhy\(\)\}/);
  // The question's own name goes with it: the toast says what the title said (a same-name copy with its version).
  assert.match(choose, /const why = await props\.onRemoveFolded\(t\.plugin, t\.name\);\s*setRemoveBusy\(false\);\s*if \(why\) return void setRemoveWhy\(why\);[\s\S]{0,200}?setTarget\(null\);\s*\};/);
  // Its Remove gone with its row (removed, or behind a refusal): the question's own return names "Attach a plugin", so
  // one return moves the focus, never two racing for it. Only while the wizard is still drawn: closed while
  // plugin.remove was out, no focus is chased in a detached step.
  assert.match(choose, /const returnTo = \(\): HTMLElement \| null => \{\s*if \(!root\?\.isConnected \|\| !asked\) return null;\s*if \(root\.querySelector\(`\[data-uw-focus="folded-\$\{CSS\.escape\(asked\)\}"\]`\)\) return null;\s*return root\.querySelector<HTMLElement>\('\[data-uw-focus="attach-row"\]'\);\s*\};/);
  assert.match(choose, /onCancel=\{cancelRemove\}\s*returnTo=\{returnTo\}/);
  assert.doesNotMatch(choose, /refocus\(/, "no focus moved besides the question's own return");
  // Pressed, the question keeps the name its Remove said: a list read again under it changes neither.
  assert.match(choose, /asked = f\(\)\.plugin\.id;\s*setTarget\(\{ plugin: f\(\)\.plugin, name: foldedName\(f\(\)\.plugin, shownFolded\(\)\) \}\);/);
  // Cancelled while busy: nothing.
  assert.match(choose, /const cancelRemove = \(\) => \{\s*const t = target\(\);\s*if \(!t \|\| removeBusy\(\)\) return;[\s\S]{0,200}setTarget\(null\);\s*\};/);
  // The kit's Confirm: a named return wins over its opener, nothing named leaves the opener's. A field that opened it is left
  // alone where its focus would raise the software keyboard (`quiet`, shell/focusBack.ts).
  const sheet = source("kit/Sheet.tsx");
  assert.match(sheet, /returnTo\?: \(\) => HTMLElement \| null;/);
  assert.match(sheet, /useOpener\(isOpen, \(\) => props\.returnTo\?\.\(\) \?\? null\);/);
  assert.match(sheet, /const named = instead \? untrack\(instead\) : null;\s*const to = opener;\s*opener = null;\s*if \(named\) handTo\(named, instead && \(\(\) => untrack\(instead\)\)\);\s*else if \(!quiet\) refocus\(to\);/);
  // Named, the focus is handed over the dialog's own return (its trigger gone, a neighbour of it), unless the person
  // presses or types meanwhile.
  assert.match(sheet, /function handTo\(to: HTMLElement, again\?: \(\) => HTMLElement \| null, frames = 90\): void \{[\s\S]{0,900}window\.addEventListener\("pointerdown", mine, opts\);\s*window\.addEventListener\("keydown", mine, opts\);/);
  // A selector the Confirm's focus return finds again once the row is gone: the Attach row in the same section.
  assert.match(choose, /<div class="uw-more-plugins" data-uw-part="custom-plugins">/);
});

test("#18805: Remove sends plugin.remove, reads the catalog again (or drops the row), and keeps step 1", () => {
  const page = source("assistant/setup/ChannelSetup.tsx");
  assert.match(page, /onRemoveFolded=\{removeFolded\}/);
  const remove = between(page, "async function removeFolded(", "function createPlugin(");
  // Refused: the list read again before the refusal shows, so the question never says "Remove" and then flips to
  // "Can't remove" as the list lands behind it (visual round).
  // Removed, the toast is said before `alive` is read: Back while busy still tells it, as step 2's does (#45557 Mi-2).
  assert.match(remove, /const out = await act\("plugin\.remove", \{ plugin: plugin\.id \}\);\s*(\/\/[^\n]*\n\s*)?if \(out\.ok\) toast\(`\$\{name\} removed`\);\s*if \(!alive\) return null;\s*if \(!out\.ok\) \{\s*(\/\/[^\n]*\n\s*)?await readBehind\(\);\s*if \(!alive\) return null;/);
  assert.equal((remove.match(/toast\(`\$\{name\} removed`\)/g) ?? []).length, 1, "said once");
  // Refused, but gone from the list read behind it (bare or folded): removed elsewhere, said as step 2 says it, the
  // question closed (null), never "Can't remove" it; still listed, the hub's reason.
  assert.match(remove, /if \(!ents\.some\(\(e\) => e\.id === plugin\.id \|\| e\.folded_plugins\.some\(\(f\) => f\.id === plugin\.id\)\)\) \{\s*toast\(`\$\{name\} was already removed`\);\s*return null;\s*\}\s*return out\.reason;\s*\}/);
  // The catalog read again behind the question, taken only if no list asked after it was taken first.
  const behind = between(page, "function readBehind(", "function createPlugin(");
  assert.match(behind, /function readBehind\(\): Promise<void> \{\s*const seq = \+\+asked;\s*return read<Row>\("channels\.catalog"\)\.then\(\s*\(answer\) => \{\s*if \(alive && seq > applied\) takeList\(answer, seq\);/);
  for (const touch of ["openAt(", "dispatch(", "setSt(", "focus"]) assert.ok(!behind.includes(touch), `${touch}: the question and step 1 stay`);
  // Named as its question named it: "Remove iMessage v0.2.0?" toasts "iMessage v0.2.0 removed"; alone, its bare name.
  assert.match(remove, /^async function removeFolded\(plugin: FoldedPlugin, name: string = plugin\.name\): Promise<string \| null> \{/);
  assert.match(remove, /toast\(`\$\{name\} removed`\);/);
  assert.ok(!remove.includes("toast(`${plugin.name} removed`)"), "never the bare name for a same-name copy");
  assert.match(remove, /const seq = \+\+asked;\s*try \{\s*const answer = await read<Row>\("channels\.catalog"\);\s*if \(!alive\) return null;\s*if \(seq > applied\) takeList\(answer, seq\);/);
  assert.match(remove, /applied = Math\.max\(applied, seq\);\s*\/\/[^\n]*\n\s*ents = ents\.filter\(\(e\) => e\.id !== plugin\.id\)\.map\(/, "unread: the list shown, less it (a bare entry, or a host's folded one)");
  for (const touch of ["openAt(", "dispatch(", "setSt("]) assert.ok(!remove.includes(touch), `${touch}: step 1 stays`);
  // An attach that folded: step 1 stays, its Remove the focus.
  const focus = between(page, "function focusFolded(", "async function removeFolded(");
  assert.match(focus, /root\?\.querySelector<HTMLElement>\(`\[data-uw-focus="folded-\$\{CSS\.escape\(id\)\}"\]`\)/);
  assert.match(focus, /if \(btn\) btn\.focus\(\{ preventScroll: false \}\);\s*else focusShown\(\);/);
});

test("#18805: the folded rows' Remove is 44px to a finger; a long name gives way first", () => {
  assert.match(CSS, /\.uw-folded \.u-row-n \{\s*display: flex;\s*align-items: baseline;\s*gap: 6px;\s*min-width: 0;\s*\}/);
  assert.match(CSS, /\.uw-folded-n \{\s*min-width: 0;\s*overflow: hidden;\s*text-overflow: ellipsis;\s*\}/);
  assert.match(CSS, /\.uw-folded-v \{\s*flex: none;\s*color: var\(--u-text-2\);/);
  assert.match(CSS, /html\[data-u-at="phone"\] \.uw-folded \.u-btn \{\s*min-height: 44px;\s*\}/);
  assert.match(CSS, /@media \(pointer: coarse\) \{\s*\.uw-folded \.u-btn \{\s*min-height: 44px;\s*\}\s*\}/);
});
