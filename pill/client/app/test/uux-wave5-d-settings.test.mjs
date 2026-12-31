// Unified UX Wave U5-D (UNIFIED_SPEC section 9: R1, Settings 11, Delta 4, Settings 13), with no page; the pages drawn
// are `uux-wave5-d-render.test.mjs`'s.
//
// R1: one channel row (ruling 22) for the Assistant's list: one state word at its end, its last thing ("Connected",
// "Finish setting up", "Needs attention", "Off"; the second and third in the name's weight, "Needs attention" alone in
// the fault colour, with no icon and no chevron), its second line ("With Linq" while it is being set up, then its
// account, else its own address, else nothing; never an opaque id, never the provider again), and one name for the
// whole button; Back finds it again. Settings 11: Settings' own channel list keeps the shipped row until the window
// goes. Delta 4: "Create a plugin with an agent", no "Remove" on a plugin that ships with pill.dev, the provider links
// named "Linq dashboard" and "Photon dashboard", and no line reading "waits Waits". Settings 13: the one project page
// (its words, the hub-capability gates of section 8.3, the confirms, A21, the kit's parts) and New project's sheet.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { AS_MARKUP, asEnglish } from "./i18n-english.mjs";

const C = await load("settings/channelPlugins", { "../ui": 'const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v));' });
const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"), {}, AS_MARKUP);

// ------------------------------------------------------------ R1: the channel row's words

test("R1 channelState: the one state word comes from the wire", () => {
  const telegram = { name: "Telegram", plugin: "dev.pill.telegram" };
  assert.deepEqual(C.channelState(telegram), { word: "Connected", stands: false, fault: false }, "no check kept: connected");
  assert.deepEqual(C.channelState(telegram, { state: "good" }), { word: "Connected", stands: false, fault: false });
  assert.deepEqual(C.channelState(telegram, { state: "ok" }), { word: "Connected", stands: false, fault: false }, "the proposed contract's ok");
  for (const state of ["degraded", "down", "signed_out", "starting"]) {
    assert.deepEqual(C.channelState(telegram, { state }), { word: "Needs attention", stands: true, fault: true }, state);
  }
  assert.deepEqual(C.channelState({ ...telegram, setting_up: true }, { state: "down" }), { word: "Finish setting up", stands: true, fault: false }, "setting up wins");
  assert.deepEqual(C.channelState({ ...telegram, line: { paused: true } }, { state: "down" }), { word: "Off", stands: false, fault: false }, "switched off: Off, quietly");
});

test("R1 channelSecond: With {provider} while setting up, then the account, else its own address, else nothing", () => {
  const own = { kind: "phone", address: "+1 202 555 0100" };
  assert.equal(C.channelSecond({ name: "iMessage", setting_up: true, own_address: own }, "Linq"), "With Linq");
  assert.equal(C.channelSecond({ name: "iMessage", setting_up: true }, ""), "", "nothing to say");
  assert.equal(C.channelSecond({ name: "iMessage", own_address: own }, "Sendblue"), "+1 202 555 0100");
  assert.equal(C.channelSecond({ name: "Telegram", own_address: own }, "Telegram", "@sams_helper_bot"), "@sams_helper_bot", "the account's label, from channel.check");
  // Never the provider's name again once it is set up; never a provider's opaque id.
  assert.equal(C.channelSecond({ name: "Telegram", own_address: { kind: "user_id", address: "8812345" } }, "Telegram"), "");
  assert.equal(C.channelSecond({ name: "Telegram" }, "Telegram"), "");
  assert.equal(C.channelSecond({ name: "WhatsApp", own_address: { kind: "phone", address: "user:123@s" } }, "WhatsApp"), "");
});

test("R1 channelRowName: one name for the one button", () => {
  assert.equal(C.channelRowName("Telegram", "@sams_helper_bot", "Connected"), "Telegram, @sams_helper_bot, Connected");
  assert.equal(C.channelRowName("Telegram", "", "Connected"), "Telegram, Connected", "never 'Telegram, Telegram'");
  assert.equal(C.channelRowName("iMessage", "With Linq", "Finish setting up"), "iMessage, With Linq, Finish setting up");
});

test("R1: one ChannelRow, from assistant/parts, ending in one state word", () => {
  const parts = source("assistant/parts.tsx");
  assert.match(parts, /export function ChannelRow\(/);
  const row = parts.slice(parts.indexOf("export function ChannelRow("), parts.indexOf("/** A change on the hub"));
  assert.match(row, /<button\s+type="button"/, "the row is one button");
  assert.match(row, /aria-label=\{channelRowName\(/, "with one name");
  assert.match(row, /<Ic i=\{props\.icon\} class="u-ic" \/>/, "its plugin's icon at the row's icon size (--u-ic), in the kit's row-icon colour");
  assert.doesNotMatch(row, /24px|style=/, "no size or colour of its own");
  assert.doesNotMatch(row, /i-warn/, "no icon before Needs attention (rulings 37, 46)");
  assert.doesNotMatch(row, /i-chev/, "no chevron: the state word is the row's last thing (ruling 22)");
  assert.match(row, /<span class="u-row-e">\s*<StateWord word=\{props\.state\.word\} stands=\{props\.state\.stands\} fault=\{props\.state\.fault\} \/>\s*<\/span>/, "one state word, the fault colour on the word");

  const lines = source("assistant/Lines.tsx");
  assert.match(lines, /<ChannelRow\b/);
  assert.match(lines, /state=\{channelState\(/);
  assert.match(lines, /second=\{channelSecond\(/);
  assert.match(lines, /dataId=\{LINE_KEY\(/, "the list's key stays on the row, for its focus and current mark");
  assert.doesNotMatch(lines, /class="ait" data-id=\{LINE_KEY/, "the old channel row is gone");
  // Back finds the channel row again (ruling 11): refocus reads both kinds of row.
  assert.match(source("assistant/Assistant.tsx"), /document\.querySelectorAll<HTMLElement>\("\.asx \.alp :is\(\.ait, \.chrow\)"\)/);
});

test("Settings 11: Settings' own channel list keeps the shipped row until the window goes", () => {
  const channels = source("settings/Channels.tsx");
  assert.doesNotMatch(channels, /assistant\/parts/, "the R1 row is the Assistant's");
  assert.match(channels, /<NavRow\s+name=\{name\(\)\}/);
  assert.match(channels, /detailKey=\{`chn:\$\{name\(\)\}`\}/, "Back returns the keyboard to the row");
  assert.match(channels, /<span class="n">Your channel<\/span>/);
});

// ------------------------------------------------------------ Settings 11 + Delta 4

test("Delta 4: Create a plugin with an agent, beside Attach a plugin", () => {
  const channels = source("settings/Channels.tsx");
  assert.match(channels, /<BuildWithAgent label="Create a plugin with an agent" class="btn ton" brief=\{newChannelPlugin\}/);
  assert.doesNotMatch(channels, /Add a custom plugin with agent/);
  assert.match(channels, /Attach a plugin/);
  // W9 (U4-A) retired the add drawer: "Add a channel" opens the wizard's address on the Assistant's screen.
  assert.doesNotMatch(channels, /<ChannelWizard\b/);
  assert.match(channels, /onClick=\{\(\) => addChannel\(undefined, props\.close\)\}/);
});

test("Delta 4: no line reads 'waits Waits'", () => {
  assert.equal(C.pluginAbout("1.2.0", "Sendblue", "Waits 2s, longer while typing"), "Version 1.2.0, through Sendblue, Waits 2s, longer while typing");
  assert.equal(C.pluginAbout("", "", "Waits 1.5s"), "Waits 1.5s");
  assert.equal(C.pluginAbout("", "", ""), "");
  for (const w of ["Waits 2s", "waits 2s", "Answers at once"]) assert.doesNotMatch(C.pluginAbout("1", "Linq", w), /waits\s+waits/i);
  assert.doesNotMatch(source("settings/Channels.tsx"), /`waits \$\{/, "the client adds no waits of its own");
});

test("Delta 4: Remove only on a plugin attached by hand with no channel", () => {
  const shipped = { id: "dev.pill.linq", name: "iMessage (Linq)", source: { kind: "built_in" } };
  const listedBuiltIn = { id: "dev.pill.other", name: "Other" };
  const byHand = { id: "acme.sms", name: "Acme SMS", source: { kind: "file", path: "/opt/acme" } };
  assert.equal(C.removable(shipped, false, 0), false, "ships with pill.dev");
  assert.equal(C.removable(listedBuiltIn, true, 0), false, "the catalog says it is built in");
  assert.equal(C.removable({ id: "dev.pill.photon", name: "iMessage (Photon)" }, false, 0), false, "a built-in manifest");
  assert.equal(C.removable(byHand, false, 0), true, "attached by hand, no channel");
  assert.equal(C.removable(byHand, false, 1), false, "a channel still runs through it");
  assert.equal(C.removable(undefined, false, 0), false);
  assert.match(source("settings/Channels.tsx"), /<Show when=\{removable\(p\(\), props\.bundled, props\.channels\.length\)\}>/);
});

test("Delta 4: the provider links read Linq dashboard and Photon dashboard", async () => {
  const src = source("settings/DetailParts.tsx");
  const from = src.indexOf("const SITE_SERVICES");
  const to = src.indexOf("\n};\n", src.indexOf("export const siteName", from)) + 4;
  const ts = (await import("typescript")).default;
  const js = ts.transpileModule(src.slice(from, to), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  const { siteName } = await import(`data:text/javascript,${encodeURIComponent(js)}`);
  assert.equal(`${siteName(C.BUILT_IN["dev.pill.linq"].setup_url)} dashboard`, "Linq dashboard");
  assert.equal(`${siteName(C.BUILT_IN["dev.pill.photon"].setup_url)} dashboard`, "Photon dashboard");
  assert.equal(`${siteName("https://app.beta.photon.codes/dashboard")} dashboard`, "Photon dashboard", "Photon Beta's dashboard too");
  assert.match(source("settings/Channels.tsx"), /\{siteName\(setup\(\)\.url\)\} dashboard/);
});

test("Settings 11: the empty list says so in a sentence", () => {
  assert.match(source("settings/Channels.tsx"), /No channels yet\.</);
  assert.match(source("assistant/Lines.tsx"), /No channels yet\.</);
});

// ------------------------------------------------------------ Settings 13

test("Settings 13 (A21): a project's places rows end in their controls, the name never cut", () => {
  const parts = source("settings/ProjectParts.tsx");
  const places = parts.slice(parts.indexOf("export function PlacesPart("), parts.indexOf("// ------------------------------------------------------------ integrations"));
  assert.match(places, /<li class=\{l\(\)\.on \? "ppr" : "ppr off"\} data-a21="">/);
  assert.doesNotMatch(places, /<b class="one">/, "the name takes a second line when it must");
  assert.match(places, /<span class="ppst">\s*<span class="ppb">\{badgeWord\(l\(\)\.badge\)\}<\/span>/, "what it is goes under its name (its .ppb kept for the shipped tests), not between it and its controls");
  const li = places.slice(places.indexOf("<li class="), places.indexOf("</li>"));
  const [ppn, pmv] = [li.indexOf('class="ppn"'), li.indexOf('class="pmv"')];
  assert.ok(ppn > 0 && pmv > ppn, "the name first, the controls at the row's end");
  assert.ok(li.indexOf("<Toggle") > pmv, "the switch is the last control");
  // Every capability stays: the order, the last-on rule, the switch.
  for (const s of ["Try ${l().name} sooner", "Try ${l().name} later", "WORDS.onePlace", "project.set_places", "project.set_target"]) assert.ok(places.includes(s), s);
});

test("Settings 13: ProjectIntegrations keeps every capability (Delta 3)", () => {
  const parts = source("settings/ProjectParts.tsx");
  const ints = parts.slice(parts.indexOf("export function ProjectIntegrations("), parts.indexOf("// ------------------------------------------------------------ pause, stop, archive"));
  // Integrations Wave B (INTEGRATIONS_UNIFIED_SPEC 2): on the ledger's rows, each connection the project can use and
  // how, or one row "None" that leads to Integrations.
  for (const s of ["All integrations", "Add integration with agent", '"None"', "accessSays(", "<LSection", 'openSystem("Integrations", `git:', 'openSystem("Integrations", `con:']) assert.ok(ints.includes(s), s);
});

test("Settings 13: Settings 1 mounts the one project page in the old page's place", () => {
  // The old window's project page (settings/Settings.tsx) is gone: `#/settings/projects/<project>` draws ProjectPage, and
  // the G35 branch's switches land in it.
  const settings = source("settings/Settings.tsx");
  assert.ok(!/<span id="ps-hc">Hive check-in<\/span>/.test(settings) && !/export function ProjectSettings\(/.test(settings));
  assert.match(settings, /import \{ ProjectPage \} from "\.\/ProjectParts";/);
  assert.match(settings, /<ProjectPage project=\{r\(\)\} settings=\{projectSettings\(\)\}/);
});


// ------------------------------------------------------------ Settings 13: the one project page

const P = await load("settings/projectPage");

test("Settings 13 words: choices keep a saved value not listed; the state in one word", () => {
  assert.deepEqual(P.withSaved(P.QUIET, 30), [10, 30, 60, 120]);
  assert.deepEqual(P.withSaved(P.QUIET, 45), [10, 30, 45, 60, 120]);
  assert.deepEqual(P.withSaved(P.CHECK_INS, 0).map(P.checkInName), ["Off", "5 min", "10 min", "30 min", "1 h"]);
  assert.deepEqual(P.QUIET.map(P.mins), ["10 min", "30 min", "1 h", "2 h"]);
  assert.equal(P.stateWord("running"), "Running");
  assert.equal(P.stateWord("paused"), "Paused");
  assert.equal(P.stateWord("stopped"), "Stopped");
  assert.equal(P.stateWord(undefined), "Running");
});

test("Settings 13 (R16, G38): Disable when inactive and Can notify you are on unless turned off", () => {
  assert.equal(P.onUnlessOff(undefined), true, "none kept reads as on");
  assert.equal(P.onUnlessOff(true), true);
  assert.equal(P.onUnlessOff(false), false);
  assert.match(P.WORDS.checkInSkip, /^Skips a check-in while the project is inactive/);
  assert.match(P.WORDS.reviewSkip, /^Skips a scheduled review while the project is inactive/);
  // Mobile M5: Off silences the project's notifications (the hub sends none, `can_notify: false`); asks still land.
  assert.equal(P.WORDS.canNotify, "Off silences notifications from this project. Questions still appear in your Inbox.");
  assert.equal(P.projectCanNotify({ settings: { notifications: { can_notify: false } } }), false);
  assert.equal(P.projectCanNotify({ settings: { notifications: { can_notify: true }, notices: false } }), true, "the new policy wins");
  assert.equal(P.projectCanNotify({ settings: { notices: false } }), false, "an older record's switch read the same way");
  assert.equal(P.projectCanNotify({}), true);
  assert.equal(P.projectCanNotify(undefined), true);
});

test("Settings 13: memory asked first, interests in a few words", () => {
  assert.deepEqual(P.memoryAsk("Atlas", true, 12), { title: "Memory off for Atlas?", lead: "What is remembered of its 12 threads is forgotten, and nothing more is kept across them.", yes: "Forget", no: "Keep on" });
  assert.equal(P.memoryAsk("Atlas", true, 1).lead, "What is remembered of its thread is forgotten, and nothing more is kept across it.", "never 'its 1 threads'");
  assert.equal(P.memoryAsk("Atlas", true).lead, "Nothing more is kept across its threads.");
  assert.deepEqual(P.memoryAsk("Atlas", false), { title: "Memory on for Atlas?", lead: "What its threads do from now on is remembered.", yes: "Turn on", no: "Keep off" });
  assert.equal(P.pickedWords([]), "None");
  assert.equal(P.pickedWords(["Atlas"]), "Atlas");
  assert.equal(P.pickedWords(["Atlas", "Northwind"]), "Atlas and Northwind");
  assert.equal(P.pickedWords(["a", "b", "c"]), "3 projects");
  assert.equal(P.pickedWords([], true), "Personal & Home");
  assert.equal(P.pickedWords(["Atlas"], true), "Atlas and Personal & Home");
  assert.equal(P.pickedWords(["a", "b"], true), "2 projects and Personal & Home", "Personal & Home is never counted as a project");
});

test("Settings 13 (P1-4, section 8.3): a row is drawn only where the hub's command takes its field", () => {
  // As the hub's record of settings lists them (`settings_json`): each setting with its commands and their schemas.
  const G35 = [
    { name: "Hive check-in", scope: "project", commands: [{ name: "project.set_hive_heartbeat", args: { type: "object", properties: { project: {}, minutes: {}, skip_when_inactive: { type: "boolean" } } } }] },
    { name: "Wiki", scope: "project", commands: [{ name: "wiki.review_schedule_set", args: { $ref: "#/definitions/Set", definitions: { Set: { type: "object", properties: { project: {}, cadence: {}, skip_when_inactive: {} } } } } }] },
  ];
  const MAIN = [
    { name: "Hive check-in", scope: "project", commands: [{ name: "project.set_hive_heartbeat", args: { type: "object", properties: { project: {}, minutes: {} } } }] },
    { name: "Wiki", scope: "project", commands: [{ name: "wiki.review_schedule_set", args: { type: "object", properties: { project: {}, cadence: {} }, required: ["project", "cadence"] } }] },
  ];
  assert.equal(P.takes(G35, "project.set_hive_heartbeat", "skip_when_inactive"), true);
  assert.equal(P.takes(G35, "wiki.review_schedule_set", "skip_when_inactive"), true, "found under the schema's definitions");
  assert.equal(P.takes(MAIN, "project.set_hive_heartbeat", "skip_when_inactive"), false, "main: the switch is left out, so minutes are never reset to 10");
  assert.equal(P.takes(MAIN, "wiki.review_schedule_set", "skip_when_inactive"), false);
  assert.equal(P.takes([], "project.set_hive_heartbeat", "skip_when_inactive"), false, "no record yet: left out");
  assert.equal(P.takes(G35, "project.set_notices", "on"), false, "a command the record does not list");
});

test("Settings 13: the three confirms in the spec's words, Archive in the danger style, and the archive's toast", () => {
  assert.deepEqual(
    Object.entries(P.LIFE_PAGE).map(([k, l]) => [k, l.title("Atlas"), l.ok, l.danger]),
    [
      ["pause", "Pause Atlas?", "Pause", false],
      ["stop", "Stop Atlas?", "Stop", true],
      ["archive", "Archive Atlas?", "Archive", true],
    ],
  );
  assert.equal(P.archivedToast("Atlas"), "Atlas archived");
  const parts = source("settings/ProjectParts.tsx");
  const life = parts.slice(parts.indexOf("function PageLife("), parts.indexOf("export function ProjectPage("));
  assert.match(life, /<Btn onClick=\{\(\) => open\("pause"\)\}>Pause<\/Btn>/, "on the page Pause asks first");
  assert.match(life, /<Btn kind="danger" onClick=\{\(\) => open\("archive"\)\}>\s*Archive\s*<\/Btn>/, "Archive in the danger style");
  assert.match(life, /<KitConfirm\b/, "the kit's confirm");
  assert.match(life, /<StopsList action=\{l\} target=\{\{ kind: "project", project: id\(\) \}\} \/>/, "each confirm lists what stops");
  assert.match(life, /toast\(archivedToast\(pname\(\)\)\);\s*props\.onArchived\?\.\(\);/, "then the place may leave the page");
  // The old page keeps its shipped behaviour and words.
  const old = parts.slice(parts.indexOf("export function LifeActions("), parts.indexOf("// ------------------------------------------------------------ the project's page"));
  assert.doesNotMatch(old, /props\.page/);
  assert.match(parts, /ok: "Stop project"/);
});

test("Settings 13: a project's name refuses an empty one; New project's limit is a stepper, never a text to refuse", () => {
  assert.equal(P.atOnceOf, undefined, "no text field for a limit, so no fault to say for one");
  assert.equal(P.nameFault("  "), "Enter a name.");
  assert.equal(P.nameFault("Atlas"), "");
});

test("HM-10: a project's description is one line of at most 300 characters as the hub counts them; empty clears it", () => {
  assert.equal(P.DESCRIPTION_MAX, 300);
  assert.equal(P.oneLine("Builds the site\nand\r\nits docs\tfast"), "Builds the site and its docs fast", "a line break or tab is a space");
  assert.equal(P.descriptionSent("  Runs the launch \n"), "Runs the launch");
  assert.equal(P.descriptionSent("   "), "", "empty: none is sent, so it is cleared");
  assert.equal(P.descriptionFault(""), "", "empty is fine");
  assert.equal(P.descriptionFault("x".repeat(300)), "");
  assert.equal(P.descriptionFault(` ${"x".repeat(300)} `), "", "trimmed as the hub trims it");
  assert.equal(P.descriptionFault("x".repeat(301)), "At most 300 characters (301).");
  // Characters as the hub counts them: an emoji is one, never its two UTF-16 halves.
  assert.equal(P.descriptionLength("🚀".repeat(300)), 300);
  assert.equal(P.descriptionFault("🚀".repeat(300)), "");
  assert.equal(P.DESCRIPTION.placeholder, "What this project covers");
  assert.equal(P.DESCRIPTION.hint, "Other projects read this to know when to work with this one.");
  // Drawn on the page only where the hub's `project.create` takes a description; never in New project, where its Hive
  // asks what the project covers in its Project setup discussion.
  const HM10 = [{ name: "Create", scope: "project", commands: [{ name: "project.create", args: { type: "object", properties: { id: {}, name: {}, icon: {}, description: { type: ["string", "null"] } } } }] }];
  const OLD = [{ name: "Create", scope: "project", commands: [{ name: "project.create", args: { type: "object", properties: { id: {}, name: {}, icon: {} } } }] }];
  assert.equal(P.takes(HM10, "project.create", "description"), true);
  assert.equal(P.takes(OLD, "project.create", "description"), false);
  const parts = source("settings/ProjectParts.tsx");
  const page = parts.slice(parts.indexOf("export function ProjectPage("));
  assert.match(page, /const describes = \(\) => takes\(props\.settings, "project\.create", "description"\);/);
  assert.match(page, /<NameRow project=\{props\.project\} \/>\s*<\/Show>\s*\{\/\*[^]*?\*\/\}\s*<Show when=\{describes\(\)\}>\s*<DescriptionRow project=\{props\.project\} \/>/, "under the name");
  const row = parts.slice(parts.indexOf("function DescriptionRow("), parts.indexOf("/** The project's memory interests"));
  assert.match(row, /act\("project\.set_description", next \? \{ project: str\(props\.project\.id\), description: next \} : \{ project: str\(props\.project\.id\) \}\)/, "saved empty, it is sent without one: cleared");
  // One button for both, so the focus comes back to it once its sheet closes, set or not (Review 1 P2-1).
  assert.equal((row.match(/<button\b/g) ?? []).length, 1, "one button");
  assert.doesNotMatch(row, /<SheetRow\b|fallback=/, "never a second button swapped in");
  assert.match(row, /<Show when=\{said\(\)\}>\s*<span class="pjr-s">\{said\(\)\}<\/span>/, "said under the name, never cut");
  assert.match(row, /<Show when=\{!said\(\)\}>\s*<span class="pjv">Not set<\/span>/);
  // Saved as it was opened, nothing is sent: a change made meanwhile is never put back (Review 1 Minor 1).
  assert.match(row, /if \(next === opened\(\)\) return void setOpen\(false\);/);
  const np = source("project/NewProject.tsx");
  assert.doesNotMatch(np, /np-desc|descriptionSent|descriptionFault|DESCRIPTION\b|description: desc/, "New project asks no description");
  assert.match(np, /const setsUp = \(\) => takes\(listed\(\) \?\? \[\], "project\.create", "setup_thread"\);/);
  assert.match(np, /\.\.\.\(setup \? \{ setup_thread: setup \} : \{\}\)/, "its setup discussion's id, where the hub takes one");
  assert.match(np, /go\(\{ project: id, screen: \{ kind: "thread", id: setup \} \}\)/, "lands in it");
  assert.match(np, /const valid = \(\) => !!name\(\)\.trim\(\);/);
});

test("Settings 13: one page holds both shipped tabs, every row ending in its control (A21)", () => {
  const parts = source("settings/ProjectParts.tsx");
  const page = parts.slice(parts.indexOf("export function ProjectPage("));
  const order = ['title="Project"', 'title="Agents"', 'title="Hive check-in"', 'title="Wiki review"', 'title="Memory"', "<ProjectIntegrations", "<PlacesPart", "<PageLife"];
  const at = order.map((x) => page.indexOf(x));
  assert.ok(at.every((i) => i > 0), JSON.stringify(at));
  assert.deepEqual([...at].sort((a, b) => a - b), at, "in the spec's order");
  assert.match(page, /title=\{`Places for \$\{pname\(\)\}`\}/, "Places for {project}, a section of the page");
  assert.match(page, /<PageLife project=\{props\.project\} can=\{has\} onArchived=\{props\.onArchived\} \/>/);
  // P2-3: the kit's Page draws the one column; nothing nests a second.
  assert.doesNotMatch(page, /u-col/);
  // R16 + P1-4: each schedule's switch only where the hub's command takes the field, left out while it is Off.
  assert.match(page, /takes\(props\.settings, "project\.set_hive_heartbeat", "skip_when_inactive"\)/);
  assert.match(page, /takes\(props\.settings, "wiki\.review_schedule_set", "skip_when_inactive"\)/);
  assert.match(page, /<Show when=\{checkInSkips\(\) && checkIn\(\) !== 0\}>\s*<Line name="Disable when inactive" id="pj-hci" label="Disable when inactive, Hive check-in" help=\{WORDS\.checkInSkip\}>/);
  assert.match(page, /<Show when=\{reviewSkips\(\) && cadence\(\) !== "off"\}>\s*<Line name="Disable when inactive" id="pj-wri" label="Disable when inactive, Wiki review" help=\{WORDS\.reviewSkip\}>/);
  assert.match(page, /"project\.set_hive_heartbeat", \{ project: id\(\), skip_when_inactive: on \}/);
  assert.match(page, /"wiki\.review_schedule_set", \{ project: id\(\), skip_when_inactive: on \}/);
  // P2-1 (G38), Mobile M5: Can notify you in the project's own Notifications section, sent as the record now takes it
  // (`project.set_notifications`); an older record's `notices` switch read the same way. Never `project.set_notices`.
  assert.match(page, /<Part id="pj-n" title="Notifications">\s*<Line name="Can notify you"/);
  assert.doesNotMatch(page, /has\("Can notify you"\)/);
  assert.match(page, /"project\.set_notifications", \{ project: id\(\), can_notify: on \}/);
  assert.doesNotMatch(page, /"project\.set_notices"/);
  // P2-4: twin controls named by their section.
  for (const n of ["How often, Hive check-in", "How often, Wiki review", "Disable when inactive, Hive check-in", "Disable when inactive, Wiki review"]) assert.ok(page.includes(`label="${n}"`), n);
  // Every command the spec lists for the page is sent from it (its rows and sheets stand just above it).
  const section = parts.slice(parts.indexOf("// ------------------------------------------------------------ the project's page"));
  for (const c of ["project.rename", "project.set_stuck_if_silent", "project.set_hive_heartbeat", "wiki.review_schedule_set", "project.set_memory", "project.set_memory_filters", "ask.answer", "project.resume", "project.start"]) assert.ok(section.includes(c), c);
  // Pause, Stop and Archive are sent as the confirm's own command, once it is answered.
  assert.match(section, /await act\(`project\.\$\{l\}`, l === "archive" \? \{ project: id\(\) \} : \{ project: id\(\), reason: "" \}\)/);
  // A refused choice is put back to what is saved; the rows that open a sheet say so.
  // What stands when the refusal comes, never a value read before the choice was sent (a later pick on its way stays).
  assert.match(section, /if \(back\) back\.el\.value = back\.now\(\);/);
  assert.doesNotMatch(parts, /back\.was|was: props\.value/);
  assert.match(parts, /onPick\(v, \{ el, now: \(\) => props\.value \}\)/);
  // The choices' lists are made once (static) or memoized on their number, and the numbers memoized: a change
  // elsewhere in the project's row hands no select a new list or value to draw again over a pick on its way.
  assert.match(parts, /^const INTEREST_OPTIONS = \(\) => INTEREST_MODES\(\)\.map\(\(\[value, name\]\) => \(\{ value, name \}\)\);$/m);
  assert.match(page, /const quiet = createMemo\(\(\) => Number\(s\(\)\.stuck_if_silent \?\? s\(\)\.quiet_after \?\? 30\)\);/);
  assert.match(page, /const quietOptions = createMemo\(\(\) => withSaved\(QUIET, quiet\(\)\)\.map\(/);
  assert.match(page, /const checkIn = createMemo\(\(\) => Number\(s\(\)\.hive_heartbeat_mins \?\? 10\)\);/);
  assert.match(page, /const checkInOptions = createMemo\(\(\) => withSaved\(CHECK_INS, checkIn\(\)\)\.map\(/);
  for (const o of ["quietOptions()", "checkInOptions()", "cadenceOptions()"]) assert.ok(page.includes(`options={${o}}`), o);
  assert.doesNotMatch(parts, /options=\{(withSaved|CADENCES|INTEREST_MODES\(\))[^}]*\.map\(/, "no list made anew on each read");
  assert.match(section, /aria-haspopup="dialog"/);
  // The kit's switch.
  assert.match(section, /<Toggle class="u-switch"[^]*?>\s*<i \/>\s*<\/Toggle>/);
  // A21: the row's grid and its help mark at the name's end.
  const line = parts.slice(parts.indexOf("function Line("), parts.indexOf("/** The kit's switch at a row's end"));
  assert.ok(line.indexOf("<Help") > line.indexOf('class="pjr-n"') && line.indexOf("<Help") < line.indexOf('class="pjr-e"'), "the help mark stands at the name's end, before the control");
  const css = source("design/project-page.css");
  assert.match(css, /grid-template-columns: minmax\(0, 1fr\) fit-content\(48%\);/);
  assert.doesNotMatch(css.slice(css.indexOf(".pjr-n"), css.indexOf(".pjr-e")), /nowrap|ellipsis/, "a row's name and second line are never cut");
  // P2-6: the kit's tokens.
  assert.doesNotMatch(css, /--u-line\b/, "the one hairline is --u-rule");
  assert.match(css, /border-bottom: 1px solid var\(--u-rule\)/);
  assert.match(css, /min-height: var\(--u-row-2\)/);
  assert.match(css, /min-height: var\(--u-row\)/);
});

test("New project: a sheet with no page, its words, and Set up with an agent carrying the typed name", () => {
  const np = source("project/NewProject.tsx");
  assert.doesNotMatch(np, /NewProjectPage|NewProjectDialog|We suggest you create the project/, "the page and the popup are gone");
  assert.match(np, /<Sheet\s+open=\{isOpen\(\)\}\s+title="New project"\s+wide\s+class="np-sh"/);
  for (const w of ['placeholder="Project name"', 'aria-label="Project name"', 'aria-label="Choose an icon"', "Team & models", "The one you talk to. It plans the work.", "Does the work Hive hands out.", 'none="Choose a model"', "Set up with an agent"]) assert.ok(np.includes(w), w);
  assert.match(np, /\{busy\(\) \? "Creating" : "Create"\}/);
  assert.match(np, /return w \? `Not created\. \$\{/, "the refusal: Not created., then the hub's reason");
  assert.match(np, /const busy = \(\) => !!draftId\(\) && busyFor\(\) === draftId\(\);/, "Creating belongs to the draft it was for");
  assert.match(np, /return f && f\.draft === draftId\(\) \? f\.why : "";/, "and so does a refusal");
  assert.match(np, /discussBrief\(newProject\(typed\)\)/, "the agent's brief carries the typed name");
  assert.match(np, /<AtOnceStepper label=\{props\.role\.name\}/, "each limit the Roles page's stepper");
  assert.match(np, /go\(\{ project: id, screen: \{ kind: "new" \} \}\)/, "Create lands on the new project's New discussion");
  assert.doesNotMatch(np, /[\u00b7\u2014]/, "no dots between facts");
  const B = source("settings/briefs.ts");
  assert.match(B, /export function newProject\(name\?: string\): Brief/);
  assert.match(B, /facts: called \? \[\["Name", called\]\] : \[\]/);
  assert.match(B, /\$\{called \? `It is called \$\{called\}\.` : "Pick a clear name for it\."\}/);
});
