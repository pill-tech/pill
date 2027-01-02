// Unified UX Stage 3, wave U4-A (UNIFIED_SPEC sections 7.7, 7.8 and 9): the Assistant's bar and tabs (R2), the
// Channels tab's addresses (the wizard's, a channel's page, a plugin's pages), a channel's page with its fault button
// (Assistant 1), the plugin pages (Assistant 2, Delta 4) and the retired add drawer (W9), read with no page. The
// wizard's own steps are `uux-stage3-u4-a-wizard.test.mjs`'s; Requests, Approved and Pre-approve are
// `uux-stage3-u4-a-assistant.test.mjs`'s; the chat is `uux-stage3-u4-a-chat.test.mjs`'s.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const C = await load("settings/channelPlugins", { "../ui": 'const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v));' });
const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));
/** A file's code with its comments taken out, so a word in a comment never passes for one on screen. */
const code = (path) => source(path).replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`])\/\/.*$/gm, "$1").replace(/\{\/\*[\s\S]*?\*\/\}/g, "");

// ------------------------------------------------------------ the Channels tab's addresses

test("linesTarget: the wizard's addresses, on the shipped one-part grammar", () => {
  assert.deepEqual(C.linesTarget(undefined, true), { kind: "setup", start: { kind: "add" } }, "#/assistant/lines/add");
  assert.deepEqual(C.linesTarget("add"), { kind: "setup", start: { kind: "add" } });
  assert.deepEqual(C.linesTarget("add-imessage"), { kind: "setup", start: { kind: "add", service: "imessage" } }, "the three providers");
  assert.deepEqual(C.linesTarget("add-telegram"), { kind: "setup", start: { kind: "add", service: "telegram" } });
  assert.deepEqual(C.linesTarget("add-WhatsApp"), { kind: "setup", start: { kind: "add", service: "whatsapp" } });
  assert.deepEqual(C.linesTarget("setup:iMessage"), { kind: "setup", start: { kind: "resume", channel: "iMessage" } }, "a half-made channel resumes (ruling 1)");
  assert.deepEqual(C.linesTarget("setup/iMessage (Linq)"), { kind: "setup", start: { kind: "resume", channel: "iMessage (Linq)" } }, "the proposed two-part address reads the same");
  assert.deepEqual(C.linesTarget("add:dev.pill.linq"), { kind: "setup", start: { kind: "plugin", plugin: "dev.pill.linq" } }, "a plugin's own Add a channel");
});

test("linesTarget: a channel's page, a plugin's pages and a routine", () => {
  assert.deepEqual(C.linesTarget("line:Telegram"), { kind: "channel", name: "Telegram" });
  assert.deepEqual(C.linesTarget("line:iMessage (Linq)"), { kind: "channel", name: "iMessage (Linq)" }, "a name with a colon-free provider");
  assert.deepEqual(C.linesTarget("plugin:dev.pill.linq"), { kind: "plugin", id: "dev.pill.linq" });
  assert.deepEqual(C.linesTarget("plugins/dev.pill.linq"), { kind: "plugin", id: "dev.pill.linq" }, "#/assistant/lines/plugins/<plugin>");
  assert.deepEqual(C.linesTarget("plugins:attach"), { kind: "attach" });
  assert.deepEqual(C.linesTarget("plugins/attach"), { kind: "attach" });
  assert.deepEqual(C.linesTarget("plugins:create"), { kind: "create" });
  assert.deepEqual(C.linesTarget("plugins/create"), { kind: "create" });
  assert.deepEqual(C.linesTarget("rtn_01M9QQ"), { kind: "routine", id: "rtn_01M9QQ" });
  assert.deepEqual(C.linesTarget(""), { kind: "none" });
  assert.deepEqual(C.linesTarget(null), { kind: "none" });
  // The canonical slash forms are what the tab writes now (lockstep with U1-B1); the colon forms still read.
  assert.equal(C.LINES_SEL.plugin("dev.pill.linq"), "plugins/dev.pill.linq");
  assert.equal(C.LINES_SEL.attach, "plugins/attach");
  assert.equal(C.LINES_SEL.create, "plugins/create");
  assert.equal(C.LINES_SEL.resume("iMessage (Linq)"), "setup/iMessage (Linq)");
  // Every address the tab writes reads back as what it opens.
  assert.deepEqual(C.linesTarget(C.LINES_SEL.channel("WhatsApp")), { kind: "channel", name: "WhatsApp" });
  assert.deepEqual(C.linesTarget(C.LINES_SEL.resume("WhatsApp")), { kind: "setup", start: { kind: "resume", channel: "WhatsApp" } });
  assert.deepEqual(C.linesTarget(C.LINES_SEL.addWith("dev.pill.photon")), { kind: "setup", start: { kind: "plugin", plugin: "dev.pill.photon" } });
  assert.deepEqual(C.linesTarget(C.LINES_SEL.plugin("acme.sms")), { kind: "plugin", id: "acme.sms" });
  assert.deepEqual(C.linesTarget(C.LINES_SEL.attach), { kind: "attach" });
  assert.deepEqual(C.linesTarget(C.LINES_SEL.create), { kind: "create" });
});

test("W4: a half-made channel's row resumes the wizard; every other opens its page", () => {
  assert.equal(C.channelRowSel({ name: "iMessage", setting_up: true }), "setup/iMessage", "the canonical #/assistant/lines/setup/<channel>");
  assert.equal(C.channelRowSel({ name: "Telegram" }), "line:Telegram");
  assert.equal(C.channelRowSel({ name: "Telegram", setting_up: false }), "line:Telegram");
  const lines = code("assistant/Lines.tsx");
  assert.match(lines, /onOpen=\{\(\) => ctx\.pick\("lines", channelRowSel\(c\(\)\)\)\}/, "the list's row");
  assert.match(lines, /state=\{channelState\(c\(\), checkOf\(/, "its one state word, Finish setting up among them");
});

// ------------------------------------------------------------ R2: the bar and the tabs

test("R2: three tabs, Requests with its count in its name, Approved with none, the phone's third reading Channels", () => {
  const a = code("assistant/Assistant.tsx");
  assert.match(a, /lines: "Channels and routines"/);
  assert.doesNotMatch(a, /Channels & routines/);
  assert.match(a, /<span class="sr">, <\/span>\s*\{waiting\(\)\}\s*<span class="sr">\{" "\}waiting<\/span>/, "Requests, 3 waiting");
  assert.doesNotMatch(a, /counts\(\)\[/, "the shipped count beside Approved goes");
  assert.match(a, /<span class="atl-l">\{label\[x\]\}<\/span>\s*<span class="atl-s" aria-hidden="true">\s*Channels\s*<\/span>/, "Channels on the phone, read in full");
  const css = source("design/assistant.css");
  assert.match(css, /\.asx\.aphn \.atabs \.atl-l\{position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset\(50%\)/, "the full name stays for a screen reader");
  assert.match(css, /\.asx\.aphn \.atabs\{display:grid;grid-template-columns:repeat\(3,minmax\(0,1fr\)\)/, "three equal segments");
  assert.match(css, /\[data-slot=tabs-tab\]\{justify-content:center;min-height:44px/);
});

test("R2: the Assistant's model lives in the bar, right before Pre-approve; the phone's root has its name in the bar alone", () => {
  const a = code("assistant/Assistant.tsx");
  const bar = a.slice(a.indexOf("const bar = (tabs"), a.indexOf("return (\n    <AssistantContext"));
  assert.ok(bar.indexOf("<AssistantModelPicker") > 0 && bar.indexOf("<AssistantModelPicker") < bar.indexOf("Pre-approve"), "model, then Pre-approve");
  assert.ok(bar.indexOf("{tabs}") > bar.indexOf("<h1") && bar.indexOf("{tabs}") < bar.indexOf("<AssistantModelPicker"), "name, tabs, model");
  assert.match(bar, /<ScreenTrail frame=\{\(\) => \(\{ assistant: !ctx\.detail\(\) \}\)\} onGo=\{goUp\} \/>/, "what is open alone stands under the Assistant's list; beside it, the list is on screen");
  assert.doesNotMatch(bar, /i-back/, "no Back");
  assert.doesNotMatch(bar, /setDrawer\(true\)/, "the root is a root screen: never a drawer");
  assert.match(bar, /when=\{stack\(\)\}/, "under 832px of pane Pre-approve is an icon button with the same name");
  assert.match(bar, /aria-label="Pre-approve"/);
  assert.match(a, /ctx\.detail\(\) && shown\(\) \? shown\(\) : "Assistant"/, "a pushed page's bar names what is shown");
});

test("W2: the wizard is drawn in place of the tabs at its addresses", () => {
  const a = code("assistant/Assistant.tsx");
  assert.match(a, /import \{ ChannelSetup \} from "\.\/setup\/ChannelSetup";/);
  assert.match(a, /const t = linesTarget\(screen\(\)\.sel, !!screen\(\)\.add\);\s*return t\.kind === "setup" \? t\.start : null;/);
  assert.match(a, /\{\(start\) => <ChannelSetup start=\{start\} \/>\}/);
  assert.doesNotMatch(a, /ChannelWizard/, "the walkthrough's Set up a channel opens the wizard too");
  assert.match(a, /onClick=\{\(\) => addChannel\(\)\}/);
});

// ------------------------------------------------------------ W9: one way to add a channel

test("W9: the add drawer is retired; Add a channel opens the wizard's address", () => {
  const ch = code("settings/Channels.tsx");
  assert.doesNotMatch(ch, /function ChannelWizard|<ChannelWizard/, "the drawer is gone");
  assert.doesNotMatch(ch, /title="Add a channel"/);
  assert.match(ch, /export function addChannel\(plugin\?: string, close\?: \(\) => void\): void \{/);
  assert.match(ch, /screen: plugin \? \{ kind: "assistant", tab: "lines", sel: LINES_SEL\.addWith\(plugin\) \} : \{ kind: "assistant", tab: "lines", add: true \}/);
  assert.match(ch, /onAdd=\{\(\) => addChannel\(g\(\)\.id, props\.close\)\}/, "a plugin's own Add a channel");
  assert.match(ch, /<AttachPlugin kind="channel"/, "Attach a plugin works as before");
  const lines = code("assistant/Lines.tsx");
  assert.match(lines, /<ListAction icon="i-plus" label="Add a channel" disabled=\{offline\(\)\} onClick=\{\(\) => addChannel\(\)\} \/>/);
  assert.match(lines, /<ListAction icon="i-plus" label="Add a channel" disabled=\{offline\(\)\} onClick=\{\(\) => addChannel\(props\.id\)\} \/>/, "on a plugin's page, opened at that plugin");
});

// ------------------------------------------------------------ Assistant 1: a channel's page

const FIELDS = {
  auth: [{ name: "bot_token", label: "Bot token" }],
  settings: [
    { name: "base_url", label: "Web address" },
    { name: "project_id", label: "Project ID" },
  ],
};

test("Assistant 1 faultAction: the one button is named from the hub's error_kind, and never reads Fix", () => {
  assert.deepEqual(C.faultAction("missing_fields", FIELDS, { missing: ["bot_token"] }), { label: "Add bot token", field: "bot_token", which: "key" });
  assert.deepEqual(C.faultAction("missing_fields", FIELDS, { missing: ["project_id"] }), { label: "Add project ID", field: "project_id", which: "setting" });
  assert.deepEqual(C.faultAction("missing_fields", FIELDS, { missing: ["nope"] }), { label: "Try again", field: null, which: null }, "a field the page does not know");
  assert.deepEqual(C.faultAction("auth_failed", FIELDS), { label: "Change bot token", field: "bot_token", which: "key" });
  assert.deepEqual(C.faultAction("auth_failed", { auth: [{ name: "a", label: "API key id" }, { name: "b", label: "API secret key" }], settings: [] }, { invalid: ["b"] }), { label: "Change API secret key", field: "b", which: "key" }, "the refused key");
  assert.deepEqual(C.faultAction("conflict_in_use", FIELDS, { conflict: { kind: "channel" } }), { label: "Change bot token", field: "bot_token", which: "key" }, "another channel of the owner's holds the account");
  assert.deepEqual(C.faultAction("conflict_in_use", FIELDS, { conflict: { kind: "other_program" } }), { label: "Try again", field: null, which: null });
  assert.deepEqual(C.faultAction("invalid_settings", FIELDS, { invalid: ["base_url"] }), { label: "Change web address", field: "base_url", which: "setting" });
  // As the shipped manifests label it ("Sendblue's address", "WhatsApp API address"): never the brand lowered.
  for (const id of ["linq", "photon", "sendblue", "telegram", "whatsapp"]) {
    const { auth, settings } = JSON.parse(readFileSync(resolve(SRC, `../../../plugins/${id}/pill-plugin.json`), "utf8"));
    assert.deepEqual(C.faultAction("invalid_settings", { auth, settings }, { invalid: ["base_url"] }), { label: "Change web address", field: "base_url", which: "setting" }, id);
  }
  assert.deepEqual(C.faultAction("invalid_settings", FIELDS, { invalid: [] }), { label: "Try again", field: null, which: null });
  for (const kind of ["rate_limited", "unreachable", "provider_error", "plugin_failed", "something_new", undefined, null]) {
    assert.deepEqual(C.faultAction(kind, FIELDS), { label: "Try again", field: null, which: null }, String(kind));
  }
  for (const kind of ["missing_fields", "auth_failed", "invalid_settings", "conflict_in_use", "rate_limited", "unreachable", "provider_error", "plugin_failed"]) {
    assert.doesNotMatch(C.faultAction(kind, FIELDS, { missing: ["bot_token"], invalid: ["base_url"], conflict: { kind: "channel" } }).label, /\bfix\b/i, kind);
  }
});

test("Assistant 1: the state row reads Checking while channel.check is out (ruling 48)", () => {
  assert.equal(C.pageStateWord({ name: "T" }, { state: "down" }, true), "Checking");
  assert.equal(C.pageStateWord({ name: "T" }, { state: "down" }, false), "Needs attention");
  assert.equal(C.pageStateWord({ name: "T" }, null, false), "Connected");
  assert.equal(C.pageStateWord({ name: "T", line: { paused: true } }, { state: "down" }, false), "Off");
});

test("Assistant 1: a channel in use lists what holds it instead of asking", () => {
  const routines = [
    { name: "Morning brief", assistant: { line: "Telegram" } },
    { name: "Elsewhere", assistant: { line: "iMessage" } },
  ];
  const contacts = [
    { name: "You", access: { tier: "owner" }, addresses: [{ channel: "Telegram", address: "@me" }] },
    { name: "Sam Rivera", access: { tier: "trusted" }, addresses: [{ channel: "Telegram", address: "@sam" }] },
    { name: "Ada", access: { tier: "read_only" }, addresses: [{ channel: "Telegram", address: "@ada" }] },
    { name: "Bo", addresses: [{ channel: "iMessage", address: "+1" }] },
  ];
  assert.deepEqual(C.channelHolders("Telegram", routines, contacts), { routines: ["Morning brief"], people: ["Ada", "Sam Rivera"] }, "the owner never holds it: the hub takes their address off");
  assert.deepEqual(C.channelHolders("WhatsApp", routines, contacts), { routines: [], people: [] });
});

test("Assistant 1: the page's parts in order, each saving by itself, with no save bar and no Fix", () => {
  const lines = code("assistant/Lines.tsx");
  const page = lines.slice(lines.indexOf("function ChannelPage("), lines.indexOf("function PluginPage("));
  const order = ['name="On"', 'name="Messages"', 'name="Plugin"', 'title="How it answers"', 'name="New senders"', 'label="How it writes"', 'label="How it writes to you"', 'name="Fresh after"', 'title="Setup"', 'name="Runs on"', 'name="Message your assistant here"', "<Plan ", "<ReachSection", 'title="Routines on this channel"', "Remove channel"];
  let at = -1;
  for (const part of order) {
    const i = page.indexOf(part);
    assert.ok(i > at, `${part} after the one before it`);
    at = i;
  }
  assert.doesNotMatch(page, /SaveBar|stfa/, "each row saves by itself");
  assert.doesNotMatch(page, />\s*Fix\s*</, "no control reads Fix (ruling 2)");
  assert.match(page, /const out = await act\("channel\.check", resumeCheck\(\{ name: name\(\), plugin: pluginId\(\) \}, now\)\.args\);/, "Try again, and a page at fault, send channel.check with no secrets");
  assert.match(page, /fault: createMemo\(\(\) => faultOf\(props\.c, health\(\)\)\),/, "a page at fault, from its opening or since, reads missing and invalid from the check");
  assert.match(page, /if \(atFault\(\)\) void check\(false\);/, "a save on a channel at fault checks it again by itself");
  assert.match(page, /say\("The check did not pass\."\)/);
  assert.match(page, /const mendOff = \(\) => checking\(\) \|\| /);
  assert.match(page, /aria-disabled=\{mendOff\(\) \? "true" : undefined\}/, "the button is dimmed while it checks and keeps the focus");
  assert.match(page, /title=\{`\$\{label\(\)\} is in use`\}/);
  assert.match(page, /<h3>Routines<\/h3>/);
  assert.match(page, /<h3>People reached on it<\/h3>/);
  assert.match(page, /title=\{`Remove \$\{label\(\)\}\?`\}\s*lead="People stop reaching the assistant on it\."/);
  // A key travels only in the command that saves it: never kept in the page's state beyond its sheet's field.
  assert.match(page, /secrets = names\.flatMap\(\(n\): Row\[\] => \(n === f\.name \? \[\{ name: n, value: v \}\] : kept\(\)\.filter\(\(k\) => k\.name === n && k\.secret_ref\)\)\)/);
  assert.doesNotMatch(lines, /console\.(log|info|debug)/);
});

// ------------------------------------------------------------ Assistant 2 and Delta 4: the plugin pages

test("Assistant 2: a plugin row ends in how many channels run on it, or Not used", () => {
  assert.equal(C.pluginUses(0), "Not used");
  assert.equal(C.pluginUses(1), "1 channel");
  assert.equal(C.pluginUses(3), "3 channels");
});

test("Delta 4: a plugin Pill ships shows no Remove, and says why it stays", () => {
  assert.equal(C.pluginStays(true, 0), "Pill ships this plugin, so it stays. A channel that uses it can be removed instead.");
  assert.equal(C.pluginStays(true, 2), "Pill ships this plugin, so it stays. A channel that uses it can be removed instead.");
  assert.match(C.pluginStays(false, 1), /^A channel runs on it, so it stays\./);
  assert.match(C.pluginStays(false, 2), /^Channels run on it, so it stays\./);
  assert.equal(C.pluginStays(false, 0), "", "one attached by hand with no channel can go");
  const lines = code("assistant/Lines.tsx");
  const page = lines.slice(lines.indexOf("function PluginPage("), lines.indexOf("function AttachPage("));
  assert.match(page, /<Show when=\{removable\(row\(\) \?\? \{ id: props\.id \}, bundled\(\), channels\(\)\.length\)\} fallback=\{<p class="aq"><bdi>\{pluginStays\(bundled\(\), channels\(\)\.length\)\}<\/bdi><\/p>\}>/);
  assert.match(page, /Remove plugin/);
});

test("Delta 4: the provider links read Linq dashboard and Photon dashboard", () => {
  assert.equal(C.dashboardName("Linq"), "Linq dashboard");
  assert.equal(C.dashboardName("Photon"), "Photon dashboard");
  assert.equal(C.dashboardName(""), "Dashboard");
  const lines = code("assistant/Lines.tsx");
  assert.equal((lines.match(/\{dashboardName\(siteName\(setup\(\)\.url\)\)\}/g) ?? []).length, 2, "on a channel's page and on a plugin's page");
  assert.doesNotMatch(lines, /`waits \$\{|"waits "/, "no line reads waits Waits");
});

test("Assistant 2: Attach a plugin and Create a plugin with an agent keep their pages at their addresses, with their words", () => {
  const lines = code("assistant/Lines.tsx");
  // Their ways on are the wizard's step 1 now (Custom plugins); the pages stay for their addresses.
  assert.doesNotMatch(lines, /<ListAction icon="i-plug" label="Attach a plugin"/, "no Attach a plugin in the list");
  assert.doesNotMatch(lines, /<ListAction icon="i-compose" label="Create a plugin with an agent"/, "no Create a plugin in the list");
  assert.match(lines, /<Match when=\{target\(\)\.kind === "attach"\}>\s*<AttachPage \/>/);
  assert.match(lines, /<Match when=\{target\(\)\.kind === "create"\}>\s*<CreatePage \/>/);
  assert.match(lines, /<Head icon="i-plug" name="Attach a plugin" \/>/);
  assert.match(lines, /<Head icon="i-compose" name="Create a plugin with an agent" \/>/, "one name on both frames");
  assert.match(lines, /<h3>What the agent is asked<\/h3>/);
  assert.match(lines, /brief\.prompt \?\? "Which service do people write to you on\?"/);
  assert.match(lines, /<span>Open in a new thread<\/span>/);
  // A new thread's composer with the brief and the service named: nothing made or sent from the page (no auto-send).
  assert.match(lines, /discussBrief\(channelPluginBrief\(answer\(\)\)\)/, "the shipped brief opens in a new thread, Not sent");
  assert.match(lines, /facts: \[\["Service", named\]\], instruction: `The service: \$\{named\}\\n\\n\$\{base\.instruction\}`/);
  assert.doesNotMatch(lines, /"thread\.create"|"thread\.send"/, "the page makes no thread and sends nothing");
  assert.match(lines, /say\(`\$\{attached \|\| "The plugin"\} attached`\)/, "attached: a toast, then the new plugin's page");
  const attach = code("settings/AttachPlugin.tsx");
  assert.match(attach, /export const NOT_ATTACHED = \(\) => "The hub did not attach it\. Try again\.";/);
  assert.match(attach, /setWhy\(hubWords\(\(a as \{ reason\?: unknown \}\)\.reason, NOT_ATTACHED\(\)\)\)/, "the hub's own reason when it sends one");
  assert.doesNotMatch(attach, /"Not attached"/);
  assert.match(attach, /"Couldn't check it\. Try again\."/, "no answer, as shipped");
  assert.match(attach, /disabled=\{!ready\(\) \|\| attaching\(\)\}/, "Attach is off until it can be attached");
  assert.match(attach, /const ready = \(\) => attachable\(current\(\), name\(\)\);/, "by its checks (sandboxes-sizing-ui.test.mjs runs `attachable`)");
});

test("Channels and routines on the Channels tab: the list's two groups and their ways on, Sharing with cards on, no Plugins", () => {
  const lines = code("assistant/Lines.tsx");
  const list = lines.slice(lines.indexOf("export function LinesList("), lines.indexOf("export function LinesDetail("));
  const order = ["Channels<span", 'label="Add a channel"', "Routines<span", '{on(r()) ? "On" : "Off"}', 'label="All routines"', "<Show when={cardsOnHub()}>", ">Sharing<"];
  let at = -1;
  for (const part of order) {
    const i = list.indexOf(part);
    assert.ok(i > at, `${part} after the one before it`);
    at = i;
  }
  assert.equal((list.match(/<div class="alg">/g) ?? []).length, 3, "Channels, then Routines, then Sharing (only on a hub with cards on)");
  for (const gone of ["Plugins<span", "pluginUses(", 'label="Attach a plugin"', 'label="Create a plugin with an agent"', "LINES_SEL.attach", "LINES_SEL.create"]) assert.ok(!list.includes(gone), `no ${gone} in the list`);
  // A channel's page still links to its plugin's page.
  assert.match(lines, /<LRow name="Plugin">\s*<button type="button" class="u-btn quiet lnlink" onClick=\{\(\) => ctx\.pick\("lines", LINES_SEL\.plugin\(pluginId\(\)\)\)\}>/);
  assert.match(list, /No channels yet\./);
  assert.match(list, /No routines yet\./);
});

test("the page is one 760px reading column, centred beside the list", () => {
  assert.match(source("design/assistant.css"), /\.asx \.adp>:not\(\.as-welcome\)\{width:100%;max-width:var\(--u-read-col,760px\);margin-inline:auto/);
  assert.match(source("appearance/appearance.css"), /:root \{[^}]*--u-read-col: var\(--u-read\);/, "760px until the member chooses another reading width");
});

// ------------------------------------------------------------ Step 4 fix round (Review 1 #10686)

test("P2-4 Delta 4: a Waits row never reads Waits twice", () => {
  assert.equal(C.waitsValue("Waits 1.5 s after the last message"), "1.5 s after the last message");
  assert.equal(C.waitsValue("Wait while typing (2 s after the last message)"), "While typing (2 s after the last message)");
  assert.equal(C.waitsValue("Wait while typing or an attachment is still loading (2 s after the last message)"), "While typing or an attachment is still loading (2 s after the last message)");
  assert.equal(C.waitsValue("Answers at once"), "Answers at once");
  assert.equal(C.waitsValue(""), "");
  const lines = code("assistant/Lines.tsx");
  assert.match(lines, /<span data-debounce="declared">\{waitsValue\(waits\(\)\)\}<\/span>/, "a channel's page");
  assert.match(lines, /<span>\{waitsValue\(entry\(\)!\.waits\)\}<\/span>/, "a plugin's page");
});

test("P2-10: the channel page's key sheet keeps a key from browsers and password managers, and Cancel drops it", () => {
  const lines = code("assistant/Lines.tsx");
  const sheet = lines.slice(lines.indexOf("function FieldSheet("), lines.indexOf("function Plan("));
  for (const guard of ['autocomplete="off"', 'autocorrect="off"', 'data-1p-ignore=""', 'data-lpignore="true"', 'data-form-type="other"', 'type="password"']) assert.ok(sheet.includes(guard), guard);
  assert.doesNotMatch(sheet, /<Field[^>]*type=\{props\.which === "key"/, "no kit Field (autocomplete new-password) for a key");
  assert.match(sheet, /setV\(""\);\s*props\.onClose\(\);\s*\}\}\s*>\s*Cancel/, "Cancel clears the typed key");
});

test("P2-11: Attach a plugin takes the plugins already there only once their rows are read", () => {
  const lines = code("assistant/Lines.tsx");
  const page = lines.slice(lines.indexOf("function AttachPage("), lines.indexOf("function CreatePage("));
  assert.match(page, /const \{ rows: plugins, loaded \} = useRowsLoaded\("plugin"/);
  assert.match(page, /createEffect\(loaded, \(l\) => \{\s*if \(l && !before\) before = new Set/);
  assert.match(page, /waiting\(\) && loaded\(\) && before \?/);
});

test("Minors: tab changes and removals write over the address; offline turns off Add a channel and On", () => {
  const a = code("assistant/Assistant.tsx");
  assert.match(a, /ctx\.pick\(v as AssistantTab, null, \{ replace: true \}\)/, "a tab change replaces the address (7.8)");
  assert.match(a, /go\(\{ project: null, screen: \{ kind: "assistant", tab, \.\.\.\(sel \? \{ sel \} : \{\}\) \} \}, opts\);/);
  const lines = code("assistant/Lines.tsx");
  // One way for the three pages (In-app's, a channel's, a plugin's): to the list, or to the page `to` names.
  assert.match(lines, /function removed\(.*, to: string \| null = null\): void \{\s*say\(.*\);\s*if \(here\) \{\s*ctx\.pick\("lines", to, \{ replace: true \}\);/, "a removed channel's and plugin's page");
  assert.equal((lines.match(/\bremoved\(ctx, called, here\(\)/g) ?? []).length, 3, "each page's removal takes it");
  assert.match(lines, /const offline = \(\) => status\(\)\?\.line === "offline";/);
  assert.equal((lines.match(/label="Add a channel" disabled=\{offline\(\)\}/g) ?? []).length, 2);
  assert.match(lines, /checked=\{!line\(\)\.paused\} disabled=\{offline\(\)\}/);
});

// ------------------------------------------------------------ Step 4 fix round (Review 1 #13770, Audit #13800)

test("P1-1: removing the last channel on a plugin attached by hand opens that plugin's page, where Remove plugin shows", () => {
  const lines = code("assistant/Lines.tsx");
  const page = lines.slice(lines.indexOf("function ChannelPage("), lines.indexOf("function PluginPage("));
  const remove = page.slice(page.indexOf("const remove = async () => {"), page.indexOf("const ids = {"));
  // Taken before channel.remove: the plugin, whether it was attached by hand, and the channels left after this one.
  const sent = remove.indexOf('act("channel.remove"');
  for (const snap of ["const pid = pluginId();", "const byHand = attachedByHand(entry(), pluginRow());", "const others = ctx.d.channels().filter((r) => str(r.name) !== name());", "const lastOnIt = !!pid && !others.some((r) => pluginIdOf(r, props.catalog()) === pid);"]) {
    const at = remove.indexOf(snap);
    assert.ok(at >= 0 && at < sent, `${snap} before channel.remove`);
  }
  // A refusal stays in the question while this page is open; once something else is, a toast says it.
  assert.match(remove, /if \(!out\.ok\) return here\(\) \? void setRemoveWhy\(out\.reason\) : notRemoved\(called, out\.reason\);/);
  // Only with other channels left: with none, the first visit takes the screen and the plugin page could not show.
  assert.match(remove, /removed\(ctx, called, here\(\), listed, byHand && lastOnIt && others\.length > 0 \? LINES_SEL\.plugin\(pid\) : null\);/);
  // The plugin page it lands on offers Remove plugin once no channel uses it (Delta 4).
  assert.equal(C.removable({ id: "x.signal" }, false, 0), true);
  assert.equal(C.removable({ id: "x.signal" }, true, 0), false, "one Pill ships stays");
  assert.equal(C.removable({ id: "x.signal" }, false, 1), false);
});

test("M7: no stale Attach a plugin in the list's way-on comment, and no dead plugin-row rule", () => {
  const lines = source("assistant/Lines.tsx");
  assert.match(lines, /\/\*\* A list's way on at its foot \("Add a channel"\): a quiet button on the list's start edge\. \*\//);
  assert.doesNotMatch(source("design/assistant.css"), /\.alg \.lnp\b/, "the retired Plugins rows' rule is gone");
});
