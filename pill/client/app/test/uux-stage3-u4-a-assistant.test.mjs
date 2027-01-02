// Unified UX Stage 3, wave U4-A: the Assistant's Requests, Approved and Pre-approve (UNIFIED_SPEC 7.8; section 9: R3,
// and the Requests and Approved halves of Assistant 3 and Assistant 4), with no page. R3: every shipped control stays
// (the owner's point E; Hive's B2 lock), Access is one segmented control over a real table that compares Read only
// with Trusted, Where it runs is one native select of Places in three groups with its four states, an attachment's
// warning is a visible line, and a request has one filled button that names the choice. Assistant 3: a group is told
// apart and never named by one member's number; a name is renamed in place with `assistant.contact.update`; a group's
// "People", with a member named only where the hub takes `member_names` (G44). Assistant 4: "Open chat" on every
// channel of every contact who is not blocked, the owner's own included; a blocked contact has "No chat to open".

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
import { asEnglish, englishWords } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));
const PARTS = source("assistant/parts.tsx");
const REQUESTS = source("assistant/Requests.tsx");
const APPROVED = source("assistant/Approved.tsx");
const PREAPPROVE = source("assistant/Preapprove.tsx");
const CSS = source("design/r5a-assistant.css");
const ACSS = source("design/assistant.css");

// The words of parts.tsx are one pure block (`words:start` to `words:end`): compiled alone and imported.
const block = PARTS.slice(PARTS.indexOf("// words:start"), PARTS.indexOf("// words:end"));
assert.ok(block.length > 200, "the words block is there");
const js = ts.transpileModule(block, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
const W = await import(`data:text/javascript;base64,${Buffer.from(js).toString("base64")}`);
const L = await load("assistant/logic");
// A group's words and its name as drawn have one home, `chat/parts.ts` (Review 1, P2-5): `parts.tsx` passes them on.
const G = await load("chat/parts", { "../ui": 'const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v));' });

/** The source of one function, from its head to the next top-level one. */
const fn = (text, head) => {
  const at = text.indexOf(head);
  assert.ok(at >= 0, `${head} is there`);
  const next = text.slice(at + head.length).search(/\n(export )?(async )?function |\n\/\*\*/);
  return text.slice(at, next < 0 ? undefined : at + head.length + next);
};

// ------------------------------------------------------------ the words

test("Assistant 3: a group is told apart and never named by one member's number", () => {
  assert.equal(G.GROUP_CHAT(), "Group chat");
  assert.equal(G.groupLine("Telegram", 4), "Telegram group, 4 people");
  assert.equal(G.groupLine("WhatsApp", 1), "WhatsApp group, 1 person");
  assert.equal(G.groupLine("Telegram", null), "Telegram group", "no count on a hub that sends no members");
  assert.equal(G.groupLine("Telegram", 0), "Telegram group", "never 0 people (P2-5)");
  assert.match(PARTS, /export \{ GROUP_CHAT, groupLine, memberShown, nameShown, peopleWords, whoIs \} from "\.\.\/chat\/parts";/, "one home, passed on");
  for (const twin of [/export const GROUP_CHAT =/, /export const groupLine =/, /export function whoIs\(/, /export function nameShown\(/]) assert.doesNotMatch(PARTS, twin, "no twin in parts.tsx");
  assert.equal(G.nameShown("", true, "+14155550110"), "Group chat", "no title: Group chat, never the number");
  assert.equal(G.nameShown("+1 415 555 0110", true), "Group chat", "a title that is only a member's number is no title");
  assert.equal(G.nameShown("-100123456", true), "Group chat", "a provider's numeric id is no title");
  assert.equal(G.nameShown("Wave 7", true), "Wave 7");
  assert.equal(G.nameShown("", false, "+14155550110"), "+14155550110", "a person known only by their address");
  assert.equal(G.nameShown("Mara Ilić", false, "+14155550110"), "Mara Ilić");
});

test("R3 held attachment: a visible warning line, Show then Hide, by its kind", () => {
  assert.equal(W.heldWarning("image"), "Untrusted photo. It could be harmful.");
  assert.equal(W.heldWarning("application/pdf"), "Untrusted file. It could be harmful.");
  assert.equal(W.heldWarning("video"), "Untrusted video. It could be harmful.");
  assert.equal(W.heldButton("image", false), "Show photo");
  assert.equal(W.heldButton("image", true), "Hide photo");
  assert.equal(W.heldButton("audio", false), "Show audio");
});

test("R3 the answer: one filled button that names the choice", () => {
  assert.equal(W.approveWord("read_only"), "Approve as Read only");
  assert.equal(W.approveWord("trusted"), "Approve as Trusted");
  assert.equal(W.approveWord("custom"), "Approve", "under Fine-tune");
});

test("R3 the comparison: seven capabilities, Yes read out, every other cell a word", () => {
  assert.equal(W.CMP_CAPTION(), "What Read only and Trusted allow");
  assert.deepEqual(
    W.CMP_ROWS().map((r) => r.name),
    ["Auto-reply", "Public lookups", "Memory", "Run tools and tasks", "Agent-to-agent communication", "Contact wiki", "Hive mind"],
  );
  // The rows follow the capabilities Fine-tune keeps, so a row stays where it is when the choice changes; Keep private
  // from other contacts is Fine-tune's alone (no preset keeps a contact private, AHM-S1), so it has no row.
  assert.deepEqual(W.CMP_ROWS().map((r) => r.key), L.CAPS_META().map((m) => m.key).filter((k) => k !== "private_from_contacts"));
  const col = (tier) => W.CMP_ROWS().map((r) => W.cmpCell(r.key, L.PRESETS[tier][r.key]).text);
  assert.deepEqual(col("read_only"), ["Yes", "Yes", "Off", "No", "No", "Own wiki", "Off"]);
  assert.deepEqual(col("trusted"), ["Yes", "Yes", "Read and store", "Yes", "Yes", "Trusted wikis, edit own", "Trusted circle"]);
  assert.equal(W.cmpCell("auto_reply", true).yes, true, "Yes is drawn as a check");
  assert.equal(W.cmpCell("memory", "read_store").yes, false, "a memory is a word, never a check");
});

test("R3 Where it runs: loading, failed, none and ready, with their words", () => {
  assert.equal(W.placesState(0, true), "loading");
  assert.equal(W.placesState(3, true), "loading");
  assert.equal(W.placesState(3, false, true), "failed", "a failed load wins");
  assert.equal(W.placesState(0), "none");
  assert.equal(W.placesState(2), "ready");
  assert.equal(W.PLACES_WORDS.lead, "The machine or sandbox its work runs on.");
  assert.equal(W.PLACES_WORDS.loading, "Loading places");
  assert.equal(W.PLACES_WORDS.failed, "Places did not load.");
  assert.equal(W.PLACES_WORDS.none, "Add a sandbox provider or a machine in Places first.");
  // The locked glossary: Place, Machine, Folder, never Node, in what Where it runs says.
  for (const [k, v] of Object.entries(W.PLACES_WORDS)) assert.doesNotMatch(v, /\bnodes?\b/i, `PLACES_WORDS.${k} never says node`);
  assert.equal(W.PLACES_WORDS.choose, "Choose");
  assert.equal(W.PLACES_WORDS.another, "Choose another");
  assert.equal(W.PLACES_WORDS.add, "Add a place");
  assert.equal(W.PLACES_WORDS.manage, "Manage in Places");
  assert.equal(W.PLACES_WORDS.unset, "Choose where it runs.");
});

test("R3 a pre-approval: its head, its expiry buttons and the refusal that names the channel's handle", () => {
  assert.equal(W.preapprovedLine(L.left(Date.now() + 6.2 * 86_400_000)), "Pre-approved, 6 d left");
  assert.equal(W.preapprovedLine(L.left(null)), "Pre-approved, no expiry");
  assert.deepEqual(
    L.EXPIRY_OPTIONS().map((o) => W.expiryWord(o[1], o[2])),
    ["48 hours from now", "7 days from now", "No expiry"],
  );
  assert.equal(W.noHandleWords("phone"), "Add a phone number or a name.");
  assert.equal(W.noHandleWords("phone_or_apple_id"), "Add a phone number, an Apple ID or a name.");
  assert.equal(W.noHandleWords("username"), "Add a Telegram username or a name.");
  assert.equal(W.noHandleWords("email"), "Add an email address or a name.");
  assert.equal(L.handleRefusal("phone"), "Enter a phone number with its country code.");
});

test("Assistant 4: each chat row's name; the blocked contact's line", () => {
  assert.equal(W.openChatName("Mara", "Telegram"), "Open chat with Mara on Telegram");
  assert.equal(W.openChatName("You", "iMessage", true), "Open your chat on iMessage");
  assert.equal(W.NO_CHAT(), "No chat to open");
  assert.equal(W.PEOPLE_HINT(), "A name here only labels them in this group. It does not let them message your assistant one to one.");
});

test("Assistant 3: who a handle in a group is, in the spec's order (the one whoIs, the chat's)", () => {
  const contact = (name, address) => ({ name, addresses: [{ channel: "Telegram", address, kind: "username" }] });
  const n = { names: new Map([["@dock", "Ivo Keller"]]), own: ["+14155550100"], contacts: [contact("Mara", "@mara"), contact("Mara", "@dock")] };
  assert.equal(G.whoIs("@dock", n), "Ivo Keller", "the name this group gives wins over a contact's");
  assert.equal(G.whoIs("+14155550100", n), "You", "the owner");
  assert.equal(G.whoIs("@mara", n), "Mara", "a known contact");
  assert.equal(G.whoIs("@new", n, "Sam"), "Sam", "the name the channel sent");
  assert.equal(G.whoIs("@new", n), "@new", "else the handle");
  assert.equal(G.whoIs("@dock", { ...n, names: new Map() }), "Mara", "no name given: falls back");
});

// ------------------------------------------------------------ the parts

test("R3 Access: one segmented control over a real table; the phone shows seven facts; Fine-tune its switches", () => {
  const access = fn(PARTS, "export function AccessChoice(");
  assert.match(access, /<SegmentedControl/, "one segmented control");
  assert.doesNotMatch(access, /role="radiogroup"/, "the three cards are gone");
  assert.match(access, /<table class="us-table acmt">/, "the UUX table, never the legacy .acmp (layout-lint's uux-legacy-container)");
  assert.match(access, /<caption class="u-sr">\{CMP_CAPTION\(\)\}<\/caption>/);
  assert.match(access, /scope="col"/);
  assert.match(access, /scope="row"/);
  assert.match(access, /, chosen/);
  assert.match(access, /<span class="u-sr">Yes<\/span>/, "a check read out as Yes");
  assert.match(access, /phone\(\)/, "the phone's seven facts");
  assert.doesNotMatch(access, /Choose each capability yourself/, "no line restating what the switches show");
  assert.doesNotMatch(access, /afine/);
  assert.match(access, /Memory for \$\{props\.who\}/, "the Memory select");
  assert.match(CSS, /\.us-table\.acmt :is\(td,thead th:not\(:first-child\)\)\{width:132px\}/, "two answer columns of 132px");
  assert.doesNotMatch(CSS + ACSS, /\.acmp(?![\w-])/, "no legacy .acmp rule left");
  assert.match(CSS, /\.us-table\.acmt \[data-on\]\{background:var\(--step\)/, "the chosen column has a ground");
  assert.match(CSS, /\n\.us-table\.acmt :is\(td,thead th\)\{white-space:nowrap\}/, "an answer is one line, so the rows keep one height");
  // The rows' rule runs on across the chosen column: --line is that column's own tone in Ink.
  assert.match(CSS, /\.us-table\.acmt :is\(th,td\)\{[^}]*border-top:1px solid color-mix\(in srgb,var\(--text\) 8%,transparent\)/);
  // What a preset does not allow is quiet, on the phone too (over the phone's own facts, 0,2,2).
  assert.match(access, /class=\{\{ ayes: !cmpNone\(cell\(\)\) \}\}/);
  assert.match(CSS, /\.u-facts\.acmpf dd\.ayes\{color:var\(--text\)\}/);
});

test("R3 Where it runs: a native select in three groups, Manage in Places after it, and its states", () => {
  const where = fn(PARTS, "export function WhereItRuns(");
  assert.match(where, /<Sel\b/, "the native select (ruling 41)");
  assert.match(where, /groups=\{props\.groups\.map\(\(g\) => \(\{ label: g\.name/, "its three classes as option groups");
  assert.match(where, /PLACES_WORDS\.choose/);
  assert.match(where, /PLACES_WORDS\.loading/);
  assert.match(where, /PLACES_WORDS\.failed/);
  assert.match(where, /Try again/);
  assert.match(where, /PLACES_WORDS\.none/);
  assert.match(where, /openSystem\("Places"\)/, "Manage in Places opens Places, as shipped");
  assert.doesNotMatch(where, /role="radiogroup"/);
  assert.equal(L.targetGroups([{ id: "e2b", name: "E2B", kind: "integrated", plugin: "e2b.dev" }], [{ id: "n1", name: "Mac", microvm: { available: true } }]).map((g) => g.name).join(", "), "Sandbox providers, Isolated VMs on machines, Machines (direct)");
  // The locked glossary reaches the select's groups and each place's line too.
  for (const g of L.targetGroups([{ id: "e2b", name: "E2B", kind: "integrated", plugin: "e2b.dev" }], [{ id: "n1", name: "Mac", microvm: { available: true } }])) for (const w of [g.name, ...g.items.map((t) => t.sub)]) assert.doesNotMatch(w, /\bnodes?\b/i, w);
});

test("R3 a request: every shipped control, in order, with one filled button", () => {
  const req = fn(REQUESTS, "function Request(");
  const order = ["Could be ${preName(matched()!)}.", "You pre-approved them by name only.", "Yes gives them", "The place chosen for them", "From ${kindOf(props.r)}", "kind not given", "If yes, runs on", "Yes, it's", "Not them", "<Held ", "<h3>Access</h3>", "place(false)", "approveButton()", "Reply once", "<DoNow label=\"Block\""];
  let at = 0;
  for (const word of order) {
    const i = req.indexOf(word, at);
    assert.ok(i >= 0, `${word} in order`);
    at = i;
  }
  assert.equal((req.match(/class="btn pri" data-act="approve"/g) ?? []).length, 1, "one filled Approve");
  assert.doesNotMatch(req, /\bclaim\(\)!/, "a match gone while its page is open is never read as one there");
  assert.match(req, /\{approveWord\(draft\(\)\.tier\)\}/);
  assert.match(req, /They stay waiting\./);
  assert.match(req, /Send once/);
  assert.match(req, /<Sheet open=\{replying\(\)\} title="Reply once"/, "Reply once is a sheet on the phone");
  assert.match(req, /<PhoneFoot keepDock/, "one foot above the dock on the phone");
  assert.match(req, /disabled=\{busy\(\) \|\| !ready\(\)\}/, "off while places load, fail or are none");
  assert.match(req, /PLACES_WORDS\.unset/, "Choose where it runs.");
  assert.match(req, /sayWithUndo\(/, "the result is said with Undo, which takes the focus");
  for (const cmd of ["assistant.contact.approve", "assistant.contact.block", "assistant.request.dismiss_match", "assistant.request.reply_once"]) assert.ok(req.includes(`"${cmd}"`), cmd);
  assert.ok(REQUESTS.includes('"assistant.request.reveal"'));
  assert.ok(REQUESTS.includes("confirm_preapproval: true"), "Yes, it's still confirms the pre-approval");
});

test("a request's page reads the row it last had: one gone while an answer is still to come is never a stale read", () => {
  const detail = fn(REQUESTS, "export function RequestsDetail(");
  assert.match(detail, /const shown = createMemo<Row \| undefined>\(\(was\) => r\(\) \?\? was\);/);
  assert.match(detail, /<Match when=\{r\(\)\}>\s*<Request r=\{shown\(\)!\} \/>\s*<\/Match>/, "never through the <Match>'s accessor, which throws once it is false");
  // "Sent once to ..." names them after the hub has answered: through that kept row.
  const send = REQUESTS.slice(REQUESTS.indexOf('act("assistant.request.reply_once"'));
  assert.match(send.slice(0, send.indexOf("\n  };")), /say\([^\n]*nameIn\(\)/);
});

test("R3 held attachments: the tooltip goes, the warning is a line, the file's name is under it", () => {
  const held = fn(REQUESTS, "function Held(");
  assert.doesNotMatch(REQUESTS, /Tooltip/);
  assert.match(held, /\{heldWarning\(kind\(\)\)\}/);
  assert.match(held, /\{heldButton\(kind\(\), open\(\)\)\}/);
  assert.match(held, /<figcaption/);
  assert.match(held, /aria-expanded/);
});

test("R3 lists: New senders first, then Waiting and Pre-approved with their trails", () => {
  const list = fn(REQUESTS, "export function RequestsList(");
  const i = (w) => list.indexOf(w);
  assert.ok(i("New senders") < i("Waiting") && i("Waiting") < i("Pre-approved"));
  assert.match(list, /i-shield/);
  assert.match(list, /class="ic achv"/, "a chevron on New senders");
  assert.match(list, /name only/);
  assert.match(list, /left\(Number\(p\(\)\.expires_at\) \|\| null\)/, "time left, No expiry or Expired");
  assert.match(list, /groupLine\(/, "a group waiting says it is one");
  assert.match(REQUESTS, /=== "image" \? "photo"|partWordOf/, "Photo for an attachment alone");
});

test("R3 a pre-approval and New senders keep every shipped control", () => {
  const pre = fn(REQUESTS, "function Preapproved(");
  for (const w of ["<h3>Match</h3>", "Channel", "field().label", "Name", "Note", "Access when they text", "<WhereItRuns", "<h3>Expires</h3>", "expiryWord(", 'label="Revoke"']) assert.ok(pre.includes(w), w);
  assert.match(pre, /preapprovedLine\(/);
  assert.match(pre, /noHandleWords\(kind\(\)\)/);
  assert.doesNotMatch(REQUESTS, /Add a handle or a name\./, "the refusal names the channel's own handle");
  for (const cmd of ["assistant.contact.update_preapproval", "assistant.contact.revoke_preapproval"]) assert.ok(pre.includes(`"${cmd}"`), cmd);
  const senders = fn(REQUESTS, "function Senders(");
  for (const w of ["Every channel", "Text me on", "Quiet hours", "Bundle new senders", "Daily digest", "Per channel", "As every channel (", 'type="time"']) assert.ok(senders.includes(w), w);
  assert.match(senders, />\s*From\s*<\/label>/);
  assert.match(senders, />\s*Until\s*<\/label>/);
  assert.ok(senders.includes('"assistant.policy.set_unknown"') && senders.includes('"assistant.line.update"'));
});

test("R3 Pre-approve: the kit's sheet, its fields in order, Cancel and Pre-approve in its foot", () => {
  assert.match(PREAPPROVE, /<Sheet\b/);
  assert.doesNotMatch(PREAPPROVE, /DialogContent/);
  const form = fn(PREAPPROVE, "function Fields(");
  const order = ["Channel", "field().label", "<span>Name</span>", 'label="Access when they text"', "<WhereItRuns", "Expires", "<span>Note</span>"];
  let at = 0;
  for (const w of order) {
    const i = form.indexOf(w, at);
    assert.ok(i >= 0, `${w} in order`);
    at = i;
  }
  assert.match(PREAPPROVE, /Cancel[\s\S]*form="ap-form"[\s\S]*Pre-approve/, "Cancel, then Pre-approve");
  // By the kind of the channel as it was sent (`k`), read once before the hub is asked.
  assert.match(form, /const k = kind\(\);[\s\S]*await act\("assistant\.contact\.preapprove"/);
  assert.match(form, /noHandleWords\(k\)/);
  assert.match(form, /handleRefusal\(k\)/, "a handle of the wrong shape, as shipped");
  assert.ok(form.includes('"assistant.contact.preapprove"'));
  assert.equal(L.HANDLE_FIELD.username.label, "Telegram username");
  assert.equal(L.HANDLE_FIELD.username.placeholder, "@username");
});

test("Pre-approve sheet: one rail, the sheet scrolls its body, groups by a rule, snug controls, compact Where it runs", () => {
  const form = fn(PREAPPROVE, "function Fields(");
  assert.match(form, /<WhereItRuns compact /, "the sheet's Where it runs is compact");
  assert.match(form, /name="note"[^>]*placeholder="Optional"/, "Note says it is optional");
  assert.equal(L.HANDLE_FIELD.phone_or_apple_id.placeholder, "+1 202 555 0100 or Apple ID", "a whole number with its area code, as Phone number's");
  // With no channel that reaches other people the sheet has no foot (and no rule above one).
  assert.match(PREAPPROVE, /const foot = createMemo\(\(\) => \(any\(\) \? <Foot \/> : undefined\)\);/);
  assert.match(PREAPPROVE, /foot=\{foot\(\)\}/);
  assert.match(ACSS, /\.apd>\.u-sheet-f:not\(:has\(>\*\)\)\{display:none\}/);
  // The sheet's box never scrolls (a phone's keyboard, focus or script would move the head away); ui-sdk's hidden inputs
  // take the body as their containing block.
  assert.match(ACSS, /\.apd\.u-sheet-in\{[^}]*overflow:hidden;overflow:clip;/);
  assert.match(ACSS, /\.apd>\.u-sheet-b\{position:relative;[^}]*scrollbar-width:thin/);
  // Its thumb is the theme's own (about 2:1 on Ink), never the faint --line.
  const sheetBody = ACSS.match(/\.apd>\.u-sheet-b\{([^}]*)\}/)?.[1] ?? "";
  assert.doesNotMatch(sheetBody, /scrollbar-color/, "the body's thumb is the theme's, not --line");
  assert.doesNotMatch(ACSS, /\.apd[^{]*\{[^}]*scrollbar-color:var\(--line\)/, "no Pre-approve rule fades the thumb to --line");
  // A channel's name in its part ends in an ellipsis, never into the next part.
  assert.match(PREAPPROVE, /<SegmentedControlItem value=\{l\} data-l=\{ctx\.label\(l\)\}><span class="asegl"><bdi>\{ctx\.label\(l\)\}<\/bdi><\/span><\/SegmentedControlItem>/);
  assert.match(ACSS, /\.apd \.asegl\{min-width:0;max-width:100%;overflow:hidden;text-overflow:ellipsis;white-space:nowrap\}/);
  // Channel names to a finger are never cut to tell two lines apart (#20687: "iMessage" and "iMessage (Sendblue)" both
  // read "iMessa…" at 390): each part starts at its name's width and the row wraps; the chosen weight's room is held.
  assert.match(ACSS, /\.apd \[data-f=line\] \.aseg>\[data-l\]::after\{content:attr\(data-l\);content:attr\(data-l\) \/ "";grid-area:1\/1;height:0;overflow:hidden;visibility:hidden;font:var\(--t-name\);white-space:nowrap\}/);
  assert.match(ACSS, /\.apd \[data-f=line\] \.aseg>\[data-l\]>\.asegl\{grid-area:1\/1\}/);
  assert.match(ACSS, /\n\.apd \[data-f=line\] \[data-slot=segmented-control\]\.aseg\{flex-wrap:wrap\}\n\.apd \[data-f=line\] \.aseg>:is\(button,\[data-slot=segmented-control-item\]\)\{flex:1 1 auto\}\n/, "channels wrap and fill their rows, never cut");
  assert.match(ACSS, /\nhtml\[data-u-at="phone"\] \.apd \[data-f=line\] \.aseg>:is\(button,\[data-slot=segmented-control-item\]\)\{flex:1 1 auto\}\n/, "over the phone's equal parts");
  // Under a finger the handle and Name stack, so the example is never cut at an iPad's width.
  assert.match(ACSS, /@media \(pointer:coarse\)\{(?:\n {2}[^\n]*)*\n {2}\.apd \.apf>\.atwo\{grid-template-columns:minmax\(0,1fr\)\}(?:\n {2}[^\n]*)*\n\}/);
  // On a desktop a part shrinks to the row, so a name longer than the sheet ends in an ellipsis too.
  assert.match(ACSS, /\n\.apd \.aseg>:is\(button,\[data-slot=segmented-control-item\]\)\{[^}]*min-width:0[;}]/, "a desktop part shrinks to the row");
  // Selects answer hover and focus as the fields do: a step of their own, never the shared one over it (hover-fill.css).
  assert.match(ACSS, /\.apd :is\(\.awir,\.acapl\) \.sel\.pd-sel\.asel>select:hover:not\(:disabled\)\{--u-wash:transparent;background-color:color-mix\(in srgb,var\(--text\) 5%,var\(--fld\)\)\}/);
  // Focused, a select shows it by a deeper step (any outline it names is taken off by no-focus-outline.css: no focus rings).
  assert.match(ACSS, /\.apd :is\(\.awir,\.acapl\) \.sel\.pd-sel\.asel>select:focus-visible\{background-color:color-mix\(in srgb,var\(--text\) 9%,var\(--fld\)\);/);
  assert.match(ACSS, /html\[data-u-at="phone"\] \.apd>\.u-sheet-h\{padding-block:4px 8px;padding-inline:16px 10px\}/, "Close clear of the phone's edge");
  // The foot's buttons span the phone's foot, and take their own width on its one row on its side with the keys up.
  assert.match(ACSS, /\nhtml\[data-u-at="phone"\] \.apd>\.u-sheet-f>\.btn\{width:100%\}\n/, "full width on the phone");
  assert.match(ACSS, /\n@media \(max-height:500px\) and \(orientation:landscape\)\{html\[data-u-at="phone"\]\[data-u-kb\] \.apd>\.u-sheet-f>\.btn\{width:auto\}\}\n/, "their own width on its side with the keys up");
  // The fields stay the form's own children (assistant.test.mjs reads `.apd .apf > .afld, .apd .apf > .atwo`).
  assert.doesNotMatch(form, /class="apsec"|<section/, "no wrapper round a group");
  // The sheet: the kit's pinned head and foot with its body scrolling, never the outer box; it floats, so no border.
  // A border or a shadow, never `border-radius`.
  const EDGE = /(?:^|[;{])\s*border(?:-(?:top|right|bottom|left|width|style|color))?:|box-shadow/;
  const shell = ACSS.match(/\.apd\.u-sheet-in\{([^}]*)\}/)?.[1] ?? "";
  assert.match(shell, /overflow:hidden/, "the kit's sheet scrolls its body, not itself");
  assert.match(shell, /width:min\(520px,calc\(100% - 32px\)\)/);
  assert.doesNotMatch(shell, EDGE, "the kit's shadow alone: nothing has a border and a shadow");
  assert.doesNotMatch(ACSS, /\n\.apd\{[^}]*overflow:auto/, "the outer box never scrolls");
  assert.match(ACSS, /\.apd \.apf\{gap:14px;padding:0\}/, "no second inset inside the sheet's 20px rail");
  assert.match(ACSS, /\.apd>\.u-sheet-b\{position:relative;padding:16px 20px 20px;/);
  assert.match(ACSS, /\.apd \.apf>:is\(\[data-f=access\],\[data-f=place\]\)\{padding-top:14px;border-top:1px solid var\(--line\)\}/, "Access and Where it runs each open a group");
  // AttachPlugin's form is an .apf too: what the sheet changes is under .apd.
  assert.match(ACSS, /\n\.apf\{display:grid;gap:16px;padding:20px 24px 24px;font:var\(--t-ui\)\}/, "the bare .apf, AttachPlugin's, as it was");
  // Segmented controls hug their parts; the chosen part flat, no border and no shadow.
  // The sheet is drawn inside .asx: the track's rule outweighs `.asx [data-slot=segmented-control].aseg` (0,3,0).
  // Track and parts are pills, as every segmented control is (anti-boxy; AHM-S4 Review 1, m2).
  assert.match(ACSS, /\.apd \[data-slot=segmented-control\]\.aseg\{justify-self:start;width:fit-content;max-width:100%;padding:3px;gap:2px;border-radius:999px;/);
  assert.match(ACSS, /\.apd \.aseg>:is\(button,\[data-slot=segmented-control-item\]\)\{min-width:0;height:28px;padding:0 12px;border-radius:999px\}/);
  const chosen = ACSS.match(/\.apd \.aseg>:is\(button,\[data-slot=segmented-control-item\]\):is\(\[aria-pressed=true\],\[aria-checked=true\]\)\{([^}]*)\}/)?.[1] ?? "";
  assert.match(chosen, /background:var\(--panel\)/);
  assert.doesNotMatch(chosen, EDGE);
  assert.doesNotMatch(ACSS.match(/\.apd \[data-slot=segmented-control\]\.aseg\{[^}]*\}/)[0], EDGE);
  // Where it runs' select outweighs the kit's `.sel.pd-sel.pd-sel>select` (0,3,1) and fills its row.
  assert.match(ACSS, /\.apd \.awir \.sel\.pd-sel\.asel>select\{--fld:var\(--step\);width:100%;height:36px;[^}]*field-sizing:fixed\}/);
  // Fields, selects and the capability card are flat steps, the controls pills: no outline on any of them (anti-boxy). A
  // finger (phone or coarse pointer) gets 44px targets.
  assert.match(ACSS, /\.apd \.ainp\{--fld:var\(--step\);width:100%;height:36px;[^}]*border:0;border-radius:999px/);
  for (const part of ["\\.awir", "\\.acapl"]) assert.match(ACSS, new RegExp(`\\n\\.apd ${part} \\.sel\\.pd-sel\\.asel>select\\{[^}]*border:0;border-radius:999px`), part);
  assert.doesNotMatch(ACSS.match(/\n\.apd \.acapl\{[^}]*\}/)[0], EDGE);
  assert.match(ACSS, /@media \(pointer:coarse\)\{\n {2}\.apd \[data-slot=segmented-control\]\.aseg,\.apd \.aacc>div:first-child\{display:flex;justify-self:stretch;width:100%\}\n {2}\.apd \.aseg>:is\(button,\[data-slot=segmented-control-item\]\)\{flex:1 1 0;min-width:0;height:auto;min-height:44px;/, "equal parts, 44px under a finger");
  assert.match(ACSS, /html\[data-u-at="phone"\] \.apd :is\(\.btn,\.ainp,[^)]*\)\{height:44px;min-height:44px\}/);
  // The comparison is tighter in the sheet only; Requests and Approved keep their 132px columns.
  assert.match(ACSS, /\.apd \.us-table\.acmt :is\(td,thead th:not\(:first-child\)\)\{width:112px\}/);
  // Compact Where it runs: Manage in Places on the heading's row, no lead line, the picker full width.
  const where = fn(PARTS, "export function WhereItRuns(");
  assert.match(where, /compact\?: boolean/);
  assert.match(where, /awcmp: compact\(\)/);
  assert.match(where, /<div class="awir-h">\s*<h3 id=\{`\$\{id\}-h`\}>[\s\S]*?<Show when=\{state\(\) !== "none"\}>\{manage\(\)\}<\/Show>/, "Manage in Places at the heading's end");
  assert.match(where, /<Show when=\{!compact\(\)\}>\{manage\(\)\}<\/Show>/, "not again after the picker");
  assert.match(CSS, /\.awir\.awcmp \.sel\.pd-sel\.asel\{display:flex;width:100%;min-width:0\}/, "over the kit's fit-content select");
  assert.match(CSS, /@media \(pointer:coarse\)\{\.awir\.awcmp \.amng\{height:44px;min-height:44px;margin-inline-end:-8px;/);
  assert.match(CSS, /\.awir\.awcmp \.amng\{height:24px;margin-inline-end:-6px;/, "its words end on the field's end edge");
});

test("Assistant header: Pre-approve keeps a 16px right margin (the board's scoped .main padding is outweighed)", () => {
  assert.match(ACSS, /\.asx \.amh>\.amm,\.asx \.amh>\.apreb:not\(\.amm\+\.apreb\)\{margin-inline-start:auto\}/, "wrapped under the tabs, still at the bar's end");
  assert.match(ACSS, /\.app\.r27>\.main\.asx\{overflow:hidden;padding:12px 16px 16px\}/);
  assert.match(ACSS, /\.app\.r27\.phn>\.main\.asx\{padding:0 var\(--phx,16px\) 12px\}/, "the phone keeps its own inset");
  assert.match(ACSS, /\.bd \.app\.r27>\.main\.asx\.asetup\{padding:0;gap:0\}/, "the channel wizard keeps none");
});

// ------------------------------------------------------------ Approved

test("R3 Approved: the filter is the list's first row, then You, Trusted, Read only, Fine-tuned, Blocked", () => {
  const list = fn(APPROVED, "export function ApprovedList(");
  assert.match(list, /<Menu\b/);
  assert.match(list, /All channels/);
  assert.match(list, /label=\{`Channel: /);
  assert.ok(list.indexOf("<Menu") < list.indexOf("GROUPS"), "the filter comes first");
  assert.match(APPROVED, /\["owner", "assistant\.w\.you"\],\s*\["trusted", "assistant\.tier\.trusted"\],\s*\["read_only", "assistant\.tier\.readOnly"\],\s*\["custom", "assistant\.tier\.tuned"\],\s*\["blocked", "assistant\.tier\.blocked"\]/);
  assert.deepEqual(["w.you", "tier.trusted", "tier.readOnly", "tier.tuned", "tier.blocked"].map((k) => englishWords().get(`assistant.${k}`)), ["You", "Trusted", "Read only", "Fine-tuned", "Blocked"]);
});

test("R3 + Assistant 4: a contact's page draws the facts, Open chat on every channel, then Settings | Chat; Block sits beside Remove", () => {
  const c = fn(APPROVED, "function Contact(");
  const order = ["<NameInPlace", "<dt>Access</dt>", "<dt>Style</dt>", "<dt>Last message</dt>", "<h3>Channels</h3>", "<People", "<SegmentedControlItem value=\"settings\">Settings</SegmentedControlItem>", "<h3>Changes</h3>", 'label="Block"', "Remove\n"];
  let at = 0;
  for (const w of order) {
    const i = c.indexOf(w, at);
    assert.ok(i >= 0, `${w} in order`);
    at = i;
  }
  assert.match(c, /"None yet"/);
  assert.match(c, /openChatName\(nameOf\(props\.c\), ctx\.label\(channel\(\)\), owner\(\)\)/);
  assert.match(c, /onClick=\{\(\) => openChat\(channel\(\), id\(\)\)\}/, "every channel opens its chat, with or without messages");
  assert.match(c, /Open chat\s*<Ic i="i-chev"/);
  assert.match(c, /fallback=\{<p class="aq anochat">\{NO_CHAT\(\)\}<\/p>\}/, "a blocked contact has no chat to open");
  // Nothing floats above Settings | Chat: Block is in the row with Remove, under Changes.
  const seg = c.indexOf('<div class="ads aviewh">');
  assert.ok(seg > 0);
  // Read as code: a comment that names Unblock is not a section above Settings | Chat.
  const above = c.slice(0, seg).replace(/\/\/.*$/gm, "").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.doesNotMatch(above, /label="Block"|Unblock|data-sec="block"/, "no Block section above Settings | Chat");
  assert.match(
    c,
    /<div class="aacts" data-sec=\{blocked\(\) \? undefined : "block"\}>\s*<Show when=\{!blocked\(\)\}>\s*<DoNow label="Block" aria-label=\{`Block \$\{nameOf\(props\.c\)\}`\} onAct=\{block\} \/>\s*<\/Show>\s*<button type="button" class="btn ghost" ref=\{\(el\) => \(removeBtn = el\)\} aria-label=\{`Remove \$\{nameOf\(props\.c\)\}`\} onClick=\{askRemove\}>\s*Remove\s*<\/button>/,
    "Block beside Remove, for a contact not blocked",
  );
  // A blocked contact: Unblock with what blocking does, above Changes; its settings always drawn, with no view to switch.
  assert.match(
    c,
    /<Match when=\{tier\(\) === "blocked"\}>[\s\S]*?<div class="ads" data-sec="block">\s*<div class="alocked">[\s\S]*?<\/div>\s*<div class="aacts">\s*<button type="button" class="btn" onClick=\{\(\) => void unblock\(\)\}>\s*Unblock\s*<\/button>/,
  );
  // Anchored on the control itself, never on a comment that names it.
  assert.ok(c.indexOf("void unblock()") > 0 && c.indexOf("void unblock()") < c.indexOf("<h3>Changes</h3>"), "Unblock is never buried under Changes");
  assert.match(c, /when=\{view\(\) === "settings" \|\| blocked\(\)\}/, "a blocked contact always shows Unblock, whichever view it was left on");
  assert.match(c, /<Show when=\{!blocked\(\)\}>\s*<div class="ads aviewh">/, "no Settings | Chat for a blocked contact");
  // The owner: neither Block, Unblock nor Remove. Block and Remove are only under `tier() !== "owner"`; Unblock only for blocked.
  const mine = c.slice(c.indexOf('<Show when={tier() !== "owner"}>\n          <div class="ads">'));
  assert.ok(mine.includes('label="Block"') && mine.includes("askRemove"), "Block and Remove under tier() !== owner");
  assert.equal(c.split('label="Block"').length, 2, "one Block");
  assert.equal(c.split("void unblock()").length, 2, "one Unblock");
  // Block and Unblock each fold their own section away: focus goes on with refocus(), never to the page's body (m6).
  // Only while the contact is still open (`ctx.stay()`, taken before the hub is asked): a late answer never takes the focus.
  assert.match(c, /const block = async \(\) => \{[^}]*?const \[name, here\] = \[nameOf\(props\.c\), ctx\.stay\(\)\];\s*const out = await act\("assistant\.contact\.block", \{ contact: id\(\) \}\);\s*say\([^;]*\);\s*if \(out\.ok && here\(\)\) refocus\(\);\s*\};/);
  assert.match(c, /const unblock = async \(\) => \{\s*const \[name, here\] = \[nameOf\(props\.c\), ctx\.stay\(\)\];\s*const out = await act\("assistant\.contact\.set_tier", \{ contact: id\(\), access: accessArg\("read_only", null\) \}\);\s*say\([^;]*\);\s*\/\/[^\n]*\n\s*if \(out\.ok && here\(\)\) refocus\(\);\s*\};/);
  // Block is spoken with the name, as Remove is (m8): DoNow carries an aria-label through to its button.
  assert.match(PARTS, /export function DoNow\(props: \{ label: string; "aria-label"\?: string;/);
  assert.match(fn(PARTS, "export function DoNow("), /aria-label=\{props\["aria-label"\]\}/);
  assert.match(c, /\/\/ Remove asks once more, in place: a slip beside Block never removes anyone by itself\./);
  // B2: every shipped control of the detail stays, under the drawn facts.
  for (const w of ["<AccessChoice", "<WhereItRuns", "<h3>Agent</h3>", "<TheirChannels", "<h3>Changes</h3>", "<YourLines", "Remove contact", "<Thread "]) assert.ok(c.includes(w), w);
  for (const w of ["Agent-to-agent communication", "Add your contact", "Full thread", "Earlier messages"]) assert.ok(APPROVED.includes(w), w);
  // The thread's search stays, now the shared Find (thread-find.test.mjs), not the old "Search this thread" filter.
  for (const w of ["<FindButton find={find} />", '<FindBar find={find} what="conversation"']) assert.ok(APPROVED.includes(w), w);
  for (const cmd of ["assistant.contact.set_tier", "assistant.contact.update", "assistant.contact.block", "contact.remove", "assistant.contact.add_owner_line", "contact_channel.style_set", "contact_channel.voice_set"]) assert.ok(APPROVED.includes(`"${cmd}"`), cmd);
});

test("Assistant 3: a name renamed in place; the owner never", () => {
  const rn = fn(PARTS, "export function NameInPlace(");
  assert.match(rn, /aria-label="Rename"/);
  assert.match(rn, /aria-label="Cancel"/);
  assert.match(rn, /e\.key === "Enter"/);
  assert.match(rn, /e\.key === "Escape"/);
  assert.match(rn, /role="alert"/, "a refused save keeps the field and says why");
  const c = fn(APPROVED, "function Contact(");
  assert.match(c, /const args = renameArgs\(id\(\), text, str\(props\.c\.name\)\);\s*if \(!args\) return null;\s*const out = await act\("assistant\.contact\.update", args\);/);
  assert.match(c, /<Show when=\{!owner\(\)\} fallback=\{<h2 tabindex="-1">You<\/h2>\}>\s*<NameInPlace/);
});

test("Assistant 3: a group's People, named only where the hub takes member_names (G44)", () => {
  const people = fn(APPROVED, "function People(");
  assert.match(people, /\{PEOPLE_HINT\(\)\}/);
  assert.match(people, /namesMembers\(props\.c\)/, "gated on the hub's field");
  assert.match(people, /member_names: names/);
  assert.match(people, /memberShown\(/, "whoIs, and a provider's id never shown (memberShown, chat/parts.ts)");
  const member = fn(APPROVED, "function MemberName(");
  assert.match(member, /props\.known \? "Rename" : "Name"/);
  // One G44 check, the chat's (P2-5), and no People section that promises names the hub cannot give (P2-6).
  assert.match(APPROVED, /import \{ isGroup, listedMembers, memberNamesOf, namesMembers, namesSender, sendersOf \} from "\.\.\/chat\/parts";/);
  assert.doesNotMatch(APPROVED, /const namesMembers =/);
  assert.doesNotMatch(APPROVED, /once they write/);
  assert.match(people, /<Show when=\{members\(\)\.length > 0\}>/, "left out with no one to list");
  assert.match(people, /listedMembers\(props\.c\)\.length \? listedMembers\(props\.c\) : heard\(\)/, "who wrote (via_from), where the hub lists no members");
  assert.match(people, /sendersOf\(pieces\)/);
  // One read for each contact that needs it, and only the latest answer taken (Review 2, minor).
  assert.match(people, /const fallbackFor = createMemo\(\(\) => \(listedMembers\(props\.c\)\.length \? "" : str\(props\.c\.id\)\)\);/);
  assert.match(people, /createEffect\(fallbackFor, \(contact\) => \{\s*const mine = \+\+asked;/);
  assert.match(people, /if \(mine !== asked\) return;/);
  assert.equal(G.namesMembers({ member_names: {} }), true);
  assert.equal(G.namesMembers({ members: [] }), true);
  assert.equal(G.namesMembers({ id: "ctc_g" }), false);
  assert.deepEqual(G.listedMembers({ members: ["+1", { handle: "+2" }] }), ["+1", "+2"]);
  assert.deepEqual(G.listedMembers({ participants: [{ address: "+3" }] }), ["+3"], "a request's participants");
  assert.deepEqual(G.listedMembers({}), []);
});

test("Assistant 3: lists and pages name a group as one, never by a member's number", () => {
  assert.match(APPROVED, /const nameOf = \(c: Row \| undefined\) => \(c \? nameShown\(/);
  assert.match(APPROVED, /groupLine\(ctx\.label/);
  assert.match(REQUESTS, /const who = \(r: Row\) => nameShown\(/);
});

test("P4b follow-up: on a phone, Paper's incoming bubble steps off the ground, and what stands on a card or a bubble steps off it", () => {
  // The phone's page is the ground itself (no panel under it), Paper's --bub-in elsewhere.
  assert.match(ACSS, /^\.scr\[data-mode=paper\] \.asx\{--bub-in:var\(--ground\)\}$/m, "on the desktop's panel");
  assert.match(ACSS, /^\.scr\[data-mode=paper\] \.asx\.aphn\{--bub-in:var\(--control\)\}$/m, "on the phone's ground, a step past the outgoing bubble's --step");
  assert.match(ACSS, /^\.scr\[data-mode=paper\] \.asx\.aphn \.abub\.aatt :is\(\.btn,\.aph\)\{background-color:var\(--surf\)\}$/m, "Show photo and the picture on that bubble");
  // --surf is the panel on the desktop and the ground on the phone: the button steps off its card on both.
  assert.match(ACSS, /^\.athc>\.btn\{[^}]*background:var\(--surf\)\}$/m);
  assert.match(ACSS, /^\.scr\[data-mode=ink\] \.asx\.aphn \.athc>\.btn\{background-color:var\(--control\)\}$/m, "Ink's phone: raised off the card");
  // Ink's --step is --bub-in's own tone on the panel, so the outgoing bubble takes the ground there.
  assert.match(ACSS, /^\.scr\[data-mode=ink\] \.asx:not\(\.aphn\) \.atm \.abub\.amine\{background:var\(--ground\)\}$/m, "Ink's panel: the two sides differ");
});
