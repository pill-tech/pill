// A proposed rule or role drawn as one card, read and edited in one place (`asks/ProposalCard.tsx`, `proposalFacts.ts`;
// itm_01MAH1BYRSSHRWYJEN7DRYNEKW). Pure: what the card says beside its fields, on a hub that says only what is set and on
// an older one that wrote a row for every field; that what a yes would grant is always said, whatever the hub's rows
// leave out; and, read from the source, that each surface draws the card once and nothing of it again.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const source = (p) => asEnglish(readFileSync(resolve(HERE, "../src", p), "utf8"));
const P = await load("asks/proposalFacts");
const N = await load("asks/native");
const E = await load("asks/askEdits");

const PRJ = "prj_01JD0000000000000000000000";
const scope = { kind: "project", project: PRJ };
const native = { record_raised: true };
const header = (what, why) => ({ kind: "meta", title: "This change", items: [{ label: "What", value: what, note: "" }, ...(why ? [{ label: "Why", value: why, note: "" }] : [])] });
const meta = (...rows) => ({ kind: "meta", title: "", items: rows.map(([label, value, note = ""]) => ({ label, value, note })) });
const part = (name, args, blocks) => ({ id: "p", required: true, blocks, spec: { kind: "change", before: "", after: "words", of: { kind: "setting", command: { name, args } } } });
const facts = (p, project = PRJ) => P.cardFacts(p, project).facts.map((f) => [f.label, f.value, f.was]);

/** A new role as the hub keeps the command: every field it serializes, set or not. */
const role = (more = {}) => ({ id: null, scope, name: "reviewer", text: "Reads each change.", model: null, harness: null, effort: null, fallbacks: [], picks_up: { outcomes: [], closes_on: [] }, may_decide: [], may_use: { connections: [], places: [] }, drafts_outward: false, asks_first: null, at_once: 2, compact: "auto", stuck_if_silent: null, ...more });
/** The rows an older hub wrote for it: one for each field, set or not (Sheets 10 and 11). */
const olderRows = (more = {}) => {
  const rows = { "At once": "2", Compact: "auto", "Drafts outward messages": "off", Fallbacks: "none", "Can approve": "none", "May use": "connections none, places none", "Picks up": "closes on none, outcomes none", Scope: "project (project Cobalt)", "When to use": "Reads each change.", ...more };
  return meta(...Object.entries(rows));
};

test("a new role left as every role is says why it was proposed and nothing else", () => {
  const p = part("role.create", role(), [header("Create the role reviewer", "Someone has to run the reviews"), meta(["When to use", "Reads each change."], ["Threads at once", "2"], ["Scope", "Cobalt"])]);
  assert.equal(P.cardKind(native, p), "role");
  assert.equal(P.cardFacts(p, PRJ).why, "Someone has to run the reviews");
  assert.deepEqual(facts(p), []);
});

test("an older hub's row for every field: the ones that say nothing go, whatever words it put them in", () => {
  const p = part("role.create", role(), [header("Create the role reviewer", "Someone has to run the reviews"), olderRows()]);
  assert.equal(P.cardKind(native, p), "role");
  assert.deepEqual(facts(p), []);
  const rule = { id: null, scope, role: null, text: "Two reviewers.", origin: null, kind: { kind: "way" }, private: false, answers: [], replaces: [] };
  const r = part("rule.add", rule, [header("Add a rule", "Billing broke twice"), meta(["Answers", "none"], ["Kind", "way"], ["Private", "off"], ["Replaces", "none"], ["Scope", "project (project Cobalt)"], ["Text", "Two reviewers."])]);
  assert.equal(P.cardKind(native, r), "rule");
  assert.deepEqual(facts(r), []);
  assert.equal(P.cardFacts(r, PRJ).why, "Billing broke twice");
});

test("an older hub's grants stay, each one, by the command and never by its words", () => {
  const given = role({ may_use: { connections: [], places: ["plc_01JD0000000000000000000000"] }, may_decide: ["spends"], reads_only: true, compact: "never", fallbacks: [{ model: "m2" }] });
  const p = part("role.create", given, [olderRows({ "May use": "connections none, places The office", "Can approve": "spends", "Read only": "on", Compact: "never", Fallbacks: "model m2" })]);
  assert.deepEqual(facts(p).map(([l]) => l).sort(), ["Can approve", "Compact", "Fallbacks", "May use", "Read only"]);
  assert.deepEqual(facts(p).find(([l]) => l === "May use"), ["May use", "connections none, places The office", ""]);
  // A grant that reads as nothing is still one: a place of the member's called "none".
  const odd = part("role.create", role({ may_use: { connections: [], places: ["plc_01JD0000000000000000000000"] } }), [olderRows({ "May use": "connections none, places none" })]);
  assert.deepEqual(facts(odd).map(([l]) => l), ["May use"]);
});

test("nothing is confirmed unseen: a grant no row speaks for is read from the command", () => {
  const said = [meta(["When to use", "Reads each change."], ["Scope", "Cobalt"])];
  const cases = [
    [{ reads_only: true }, ["Read only", "On"]],
    [{ drafts_outward: true }, ["Drafts outward messages", "On"]],
    [{ auto_dispatch: false }, ["Auto start tasks", "Off"]],
    [{ may_decide: ["deploy", "spends"] }, ["Can approve", "deploy, spends"]],
    [{ asks_first: "nothing" }, ["Approval level", "nothing"]],
    [{ stuck_if_silent: 30 }, ["Quiet timeout", "30"]],
    [{ compact: "never" }, ["Context compaction", "never"]],
    [{ context_window: "200k" }, ["Context window", "200k"]],
    [{ auto_compact_cold_over: 60000 }, ["Compact when idle over", "60000"]],
    [{ auto_rotate_over: 150000 }, ["Fresh session when idle over", "150000"]],
    [{ prompt_cache_ttl: "1h" }, ["Prompt cache lifetime", "1h"]],
    [{ source: "pill_router" }, ["Source", "pill_router"]],
    [{ fallbacks: [{ model: "m2", harness: "codex" }] }, ["Fallbacks", "m2, codex"]],
    // Named by an id alone, it says that it is set: never the id.
    [{ may_use: { connections: ["con_01JD0000000000000000000000"], places: [] } }, ["Integrations", "Set"]],
    [{ target: "vm:nod_01JD0000000000000000000000" }, ["Where it runs", "Set"]],
    [{ picks_up: { outcomes: ["out_01JD0000000000000000000000"], closes_on: ["check"] } }, ["Picks up", "check"]],
    // A field of a newer hub's this app has never heard of.
    [{ may_deploy_to: "production" }, ["May deploy to", "production"]],
  ];
  for (const [given, [label, value]] of cases) {
    const got = facts(part("role.create", role(given), said));
    assert.deepEqual(got, [[label, value, ""]], JSON.stringify(given));
  }
  // Every field of the command is one the card knows, says or draws itself: none falls between.
  for (const usual of [{ auto_dispatch: true }, { auto_dispatch: null }, { speed: "standard" }, { context_window: "default" }, { reads_only: false }]) assert.deepEqual(facts(part("role.create", role(usual), said)), [], JSON.stringify(usual));
});

test("a role or a rule outside the ask's project says where it belongs; one in it goes without saying", () => {
  const p = (value, s = scope) => part("role.create", role({ scope: s }), [meta(["Scope", value])]);
  assert.deepEqual(facts(p("Cobalt")), []);
  assert.deepEqual(facts(p("Cobalt"), "prj_01JD0000000000000000000009"), [["Scope", "Cobalt", ""]]);
  assert.deepEqual(facts(p("project (project Cobalt)"), null), [["Scope", "Cobalt", ""]], "an older hub's words, cleaned");
  assert.deepEqual(facts(p("workspace", { kind: "workspace" })), [["Scope", "Workspace", ""]]);
});

test("a changed role: what it was beside what it would be, its own fields never said again under them", () => {
  const p = part("role.update", { role: "rol_01JD0000000000000000000000", model: "claude-opus-5-6", harness: "claude-code", effort: "high", at_once: 4, reads_only: true }, [
    meta(["Model", "claude-opus-5-6", "Was: gpt-6-sol"], ["Harness", "claude-code", "Was: codex"], ["Effort", "high", "Was: medium"], ["Threads at once", "4", "Was: No limit"], ["Read only", "On", "Was: Off"]),
  ]);
  const f = P.cardFacts(p, PRJ);
  assert.deepEqual(f.facts.map((x) => [x.label, x.value, x.was]), [["Read only", "On", "Off"]]);
  assert.equal(P.modelWas(f, (m) => m.toUpperCase(), (h) => `<${h}>`), "GPT-6-SOL, <codex>, Medium");
  assert.equal(P.atOnceWas(f), "No limit");
  // From no model of its own, in a new hub's words and an older one's.
  for (const was of ["Default model", "The workspace's default"]) {
    const from = part("role.update", { role: "rol_1", model: "m" }, [meta(["Model", "m", `Was: ${was}`], ["Effort", "Its model's default"], ["Fallbacks", "None: it waits"])]);
    assert.equal(P.modelWas(P.cardFacts(from, PRJ), (m) => m), "Default model");
    assert.deepEqual(facts(from), [], "fallbacks it has neither now nor then");
  }
  // The fallbacks it keeps are part of what it would run on.
  assert.deepEqual(facts(part("role.update", { role: "rol_1", model: "m" }, [meta(["Model", "m", "Was: n"], ["Fallbacks", "careful in codex"])])), [["Fallbacks", "careful in codex", ""]]);
});

test("a role's prompt cache and fresh session: said once, by the hub's row, and what they were in a setting's own words", () => {
  const p = part("role.update", { role: "rol_1", prompt_cache_ttl: "1h", clear: ["auto_rotate_over"] }, [meta(["Fresh session when idle over", "Never", "Was: 150,000 tokens"], ["Prompt cache lifetime", "1 hour", "Was: Default"])]);
  const f = P.cardFacts(p, PRJ).facts;
  assert.deepEqual(f.map((x) => [x.key, x.label, x.value, x.was]), [
    ["auto_rotate_over", "Fresh session when idle over", "Never", "150,000 tokens"],
    ["prompt_cache_ttl", "Prompt cache lifetime", "1 hour", "Default"],
  ]);
  assert.equal(P.wasWords("Never", "auto_rotate_over"), "never");
  assert.equal(P.wasWords("Default", "prompt_cache_ttl"), "default");
  // Emptied by `clear`, with no row for it: named by the hub's own label, never the field's.
  assert.deepEqual(facts(part("role.update", { role: "rol_1", clear: ["prompt_cache_ttl", "auto_rotate_over"] }, [])).map(([l]) => l), ["Prompt cache lifetime", "Fresh session when idle over"]);
});

test("why it was proposed is said once: by the ask where it does, else by the change's own card", () => {
  const why = "Two releases shipped with a failing check";
  const p = part("role.create", role(), [header("Create the role auditor", why)]);
  const ask = (context, n = 1, more = {}) => ({ ...native, project: PRJ, parts: Array(n).fill(p), brief: { context }, ...more });
  // One change, and an ask that says something else of it, however near: the reason is not said, so the card says it.
  assert.equal(P.whySaid(ask("Two releases went out last month with a check still failing."), why), false);
  assert.equal(P.whySaid(ask("Weekly maintenance window."), "Needs read only off to push release tags."), false);
  // One change whose reason the ask holds word for word: once is enough.
  assert.equal(P.whySaid(ask("One reviewer for every change, so nothing merges unread."), "Nothing merges unread"), true);
  // Whole words, never the middle of one: whatever stands beside them.
  assert.equal(P.whySaid(ask("We bought a unit."), "It."), false);
  assert.equal(P.whySaid(ask("It's late."), "It"), false);
  assert.equal(P.whySaid(ask("Un caf\u00e9."), "Caf"), false);
  assert.equal(P.whySaid(ask("A unit, and it (again)."), "It."), true);
  // Its marks are read as they are, never as a pattern.
  assert.equal(P.whySaid(ask("Costs are up (30%+) this week."), "Up (30%+)"), true);
  assert.equal(P.whySaid(ask("Anything at all."), ".*"), false);
  assert.equal(P.whySaid(ask("Anything at all."), " . "), false, "no words are no reason");
  // The ask gives none: the card does.
  for (const none of [undefined, "", "  "]) assert.equal(P.whySaid(ask(none), why), false, String(none));
  assert.equal(P.whySaid(undefined, why), false, "an ask not read yet hides nothing");
  assert.equal(P.whySaid(ask('[via view "Releases" v3] ', 1, { raised: { by: { kind: "page" } } }), why), false, "a View's lead is no reason");
  // Several changes: each keeps the reason that is its alone, and none the ask gave word for word.
  assert.equal(P.whySaid(ask("Reviews have slipped for three weeks.", 2), why), false);
  assert.equal(P.whySaid(ask(`This month,  two releases shipped\nwith a failing check. So: an audit.`, 2), `${why}.`), true);
  // What the card says is still read from the change: only where it is drawn is it left out.
  assert.equal(P.cardFacts(p, PRJ).why, why);
  assert.match(source("asks/ProposalCard.tsx"), /whySaid\(props\.row, f\.why\) \? \{ \.\.\.f, why: "" \} : f/);
  for (const file of ["asks/AskCard.tsx", "asks/Questions.tsx"]) assert.match(source(file), /<ProposalCard [^>]*\brow=\{/, file);
});

test("what a field was reads on after it: a setting's own words in lower case, a name as it is written, a rule's words quoted", () => {
  const cases = [["No limit", "at_once", "no limit"], ["Off", "reads_only", "off"], ["Ask before commands", "asks_first", "ask before commands"], ["Workspace default", "target", "workspace default"], ["None", "may_use", "none"], ["Default model", "model", "default model"], ["GPT-6 Sol, Medium", "model", "GPT-6 Sol, Medium"], ["Studio server", "target", "Studio server"], ["Better Stack", "may_use", "Better Stack"], ["Tester", "name", "Tester"], ["Ads run in the morning paper.", "text", "“Ads run in the morning paper.”"], ["Nothing said", "text", "nothing said"]];
  for (const [was, key, says] of cases) assert.equal(P.wasWords(was, key), says, `${key}: ${was}`);
});

test("a change that only empties a field, or edits nothing here, is a card all the same and says so", () => {
  const cleared = part("role.update", { role: "rol_1", clear: ["may_use"] }, [meta(["Integrations", "None", "Was: GitHub"])]);
  assert.equal(P.cardKind(native, cleared), "role");
  assert.deepEqual(facts(cleared), [["Integrations", "None", "GitHub"]]);
  assert.deepEqual(facts(part("role.update", { role: "rol_1", clear: ["asks_first"] }, [meta(["Name", "x"])])), [["Name", "x", ""], ["Approval level", "None", ""]]);
  // An effort alone is no field of the editor's: it stays a row.
  assert.deepEqual(facts(part("role.update", { role: "rol_1", effort: "high" }, [meta(["Effort", "high", "Was: Default"])])), [["Effort", "high", "Default"]]);
  // A switch turned off is a change of its own.
  assert.deepEqual(facts(part("role.update", { role: "rol_1", reads_only: false }, [meta(["Effort", "high"])])), [["Effort", "high", ""], ["Read only", "Off", ""]]);
});

test("only the record's own rules and roles are cards; a standing approval, and one cut to fit, are read as before", () => {
  const p = part("role.create", role(), [olderRows()]);
  assert.equal(P.cardKind({}, p), null, "an agent's own ask");
  assert.equal(P.cardKind(native, { ...p, blocks: [] }), null, "before blocks");
  assert.equal(P.cardKind(native, part("project.rename", { name: "x" }, [olderRows()])), null);
  assert.equal(P.cardKind(native, part("rule.add", { scope, text: "Approve deploys", kind: { kind: "standing", standing: { gate: "deploy" } } }, [meta(["Text", "x"])])), null);
  assert.equal(P.cardKind(native, part("role.create", role({ may_decide: ["x"] }), [olderRows({ "Can approve": `x ${N.TRUNCATED}` })])), null, "its words are drawn whole");
  // Cut anywhere the card would say it: in a field's own row, in what it was, in a change's lines, in the reason.
  const cut = `Reads ${N.TRUNCATED}`;
  const update = { role: "rol_1", text: "Reads each change, whole." };
  for (const [what, blocks] of [
    ["its field", [olderRows({ "When to use": cut })]],
    ["the reason", [header("Create the role reviewer", cut), olderRows()]],
  ])
    assert.equal(P.cardKind(native, part("role.create", role(), blocks)), null, what);
  for (const [what, blocks] of [
    ["what it was", [meta(["When to use", "Reads each change, whole.", `Was: ${cut}`])]],
    ["the lines after", [{ kind: "diff", title: "When to use", before: "Reads", after: cut }]],
    ["the lines before", [{ kind: "diff", title: "When to use", before: cut, after: "Reads" }]],
  ])
    assert.equal(P.cardKind(native, part("role.update", update, blocks)), null, what);
  assert.equal(P.cardKind(native, part("rule.edit", { rule: "rul_1", text: "x" }, [{ kind: "diff", title: "Text", before: "", after: cut }])), null);
  assert.equal(P.cardKind(native, part("role.update", update, [{ kind: "diff", title: "When to use", before: "Reads", after: "Reads each change, whole." }])), "role", "whole, it is a card");
});

test("long words changed are a diff until they are edited; any other block is kept", () => {
  const diff = { kind: "diff", title: "Text", before: "a\nb", after: "a\nc" };
  const other = { kind: "code", text: "x" };
  const f = P.cardFacts(part("rule.edit", { rule: "rul_1", text: "a\nc" }, [diff, other]), PRJ);
  assert.deepEqual([f.diff, f.rest, f.facts], [diff, [other], []]);
  // A diff of a field the card does not draw is any other block.
  const origin = { kind: "diff", title: "Origin", before: "", after: "long" };
  assert.deepEqual(P.cardFacts(part("rule.add", { scope, text: "x", origin: { said: "long" } }, [origin]), PRJ).rest, [origin]);
});

// ── What a role runs on, where its model's chip does not say it (#59326 P1-1, #59468 P1-1) ─────────────────────────

const upper = (m) => m.toUpperCase();
const update = (args, ...rows) => part("role.update", { role: "rol_1", ...args }, [meta(...rows)]);

test("a new model alone: the harness and the effort the role keeps are rows, and never read as what it was", () => {
  const p = update({ model: "quick", harness: null, effort: null, clear: [] }, ["Model", "quick", "Was: careful"], ["Harness", "opencode"], ["Effort", "high"], ["Speed", "Fast"], ["Fallbacks", "careful in codex"]);
  assert.deepEqual(facts(p), [["Harness", "opencode", ""], ["Effort", "high", ""], ["Speed", "Fast", ""], ["Fallbacks", "careful in codex", ""]]);
  assert.equal(P.modelWas(P.cardFacts(p, PRJ), upper), "CAREFUL", "never as if High were taken away");
  // The mark is the role's own harness's: the catalogue lists another first for a model that two of them run.
  const row = { id: "rol_1", harness: "opencode" };
  assert.equal(E.harnessKept(p, row), "opencode");
  assert.equal(E.harnessKept(p, null), null, "not read yet: not known, never guessed");
  assert.equal(E.harnessKept(update({ model: "quick", harness: "codex" }), row), null, "named by the change");
  assert.equal(E.harnessKept(update({ model: "quick", clear: ["harness"] }), row), null, "emptied by it");
  assert.equal(E.harnessKept(part("role.create", role({ model: "quick" }), []), row), null);
  const card = source("asks/ProposalCard.tsx");
  assert.match(card, /<ModelWords value=\{r\.model\} [^>]*kept=\{kept\(\)\} unread=\{unread\(\)\} \/>/);
  assert.match(card, /<RoleFields [^>]*kept=\{kept\(\)\}/);
  // What it does by itself is no row, whatever words the hub put it in.
  assert.deepEqual(facts(update({ model: "quick" }, ["Model", "quick", "Was: careful"], ["Harness", "The one its model runs in"], ["Effort", "Its model's default"], ["Speed", "Standard"])), []);
});

test("a harness and an effort with no model: both are rows, as both are kept and used", () => {
  const made = part("role.create", role({ harness: "codex", effort: "xhigh" }), [meta(["Harness", "codex"], ["Effort", "xhigh"], ["Threads at once", "2"])]);
  assert.deepEqual(facts(made), [["Harness", "codex", ""], ["Effort", "xhigh", ""]]);
  assert.deepEqual(facts(part("role.create", role({ harness: "codex", effort: "xhigh", speed: "fast" }), [meta(["Threads at once", "2"])])), [["Harness", "codex", ""], ["Effort", "xhigh", ""], ["Speed", "fast", ""]], "with no row, from the command");
  assert.deepEqual(facts(part("role.create", role({ model: "m", harness: "codex", effort: "xhigh", speed: "flex" }), [meta(["Model", "m"], ["Harness", "codex"], ["Effort", "xhigh"], ["Speed", "Flex"])])), [], "with one, its chip says all three");
  assert.equal(P.speedSaid("flex"), "Flex");
  assert.deepEqual([P.speedSaid("fast"), P.speedSaid("ultrafast"), P.speedSaid("standard"), P.speedSaid("")], ["Fast", "Ultra Fast", "", ""]);
  assert.match(source("asks/ProposalCard.tsx"), /const speed = \(\) => \(props\.value\?\.model \? speedSaid\(props\.value\.speed\) : ""\)/, "read, never held to this device's catalogue");
});

test("a model taken away: the effort set with it is a row beside what it was", () => {
  const p = update({ effort: "xhigh", clear: ["model"] }, ["Model", "Default model", "Was: careful"], ["Harness", "opencode"], ["Effort", "xhigh", "Was: high"]);
  assert.deepEqual(facts(p), [["Harness", "opencode", ""], ["Effort", "xhigh", "high"]]);
  assert.equal(P.modelWas(P.cardFacts(p, PRJ), upper), "CAREFUL");
});

test("what a model was says the harness that changes, and only what changes", () => {
  const was = (p) => P.modelWas(P.cardFacts(p, PRJ), upper, (h) => `<${h}>`);
  assert.equal(was(update({ model: "b", harness: "opencode" }, ["Model", "b", "Was: a"], ["Harness", "opencode", "Was: codex"])), "A, <codex>");
  assert.equal(was(update({ model: "b", clear: ["harness", "effort"] }, ["Model", "b", "Was: a"], ["Harness", "Default", "Was: codex"], ["Effort", "Default", "Was: high"], ["Speed", "Standard", "Was: Fast"])), "A, <codex>, High, Fast");
  // The very model it has, on another effort: the hub draws no row for the model, and it is not said to have had none.
  assert.equal(was(update({ model: "b", effort: "high" }, ["Effort", "high", "Was: medium"])), "Medium");
  // A role with none of its own had a harness and an effort all the same.
  assert.equal(was(update({ model: "b", harness: "opencode", effort: "high" }, ["Model", "b", "Was: Default model"], ["Harness", "opencode", "Was: codex"], ["Effort", "high", "Was: low"])), "Default model, <codex>, Low");
  assert.equal(was(update({ model: "b" }, ["Model", "b", "Was: None"])), "No model", "a built-in role's job was off");
});

test("edited, a role's rows are the hub's own again; while it is edited, what its open field leaves standing", () => {
  // As `ask.edit` leaves a new model for a role on High (its words made anew): the pick's own effort, by its chip.
  const picked = update({ model: "b", harness: "codex", effort: "medium", clear: [] }, ["Model", "b", "Was: a"], ["Harness", "codex", "Was: opencode"], ["Effort", "medium", "Was: high"]);
  assert.deepEqual(facts(picked), []);
  assert.equal(P.modelWas(P.cardFacts(picked, PRJ), upper), "A, opencode, High");
  // None picked: its harness, its effort and its speed go too, with a row each or none.
  const none = { model: null, harness: null, effort: null, speed: "", clear: ["model", "harness", "effort"] };
  const emptied = update(none, ["Model", "Default model", "Was: a"], ["Harness", "Default", "Was: opencode"], ["Effort", "Default", "Was: high"]);
  assert.deepEqual(facts(emptied), []);
  assert.equal(P.modelWas(P.cardFacts(emptied, PRJ), upper), "A, opencode, High");
  assert.deepEqual(facts(update(none, ["Model", "Default model", "Was: a"])), [], "nothing said for what it never had");

  const pick = (model, more = {}) => ({ model, harness: null, effort: null, ...more });
  const kept = P.cardFacts(update({ model: "b" }, ["Model", "b", "Was: a"], ["Harness", "opencode"], ["Effort", "high"], ["Fallbacks", "c"]), PRJ).facts;
  const left = (to, from = pick("b"), all = kept) => P.factsEdited(all, from, to).map((f) => [f.label, f.value, f.was]);
  assert.deepEqual(left(pick("b")).map(([l]) => l), ["Harness", "Effort", "Fallbacks"], "untouched");
  assert.deepEqual(left(pick("b", { harness: "codex", effort: "low" })), [["Fallbacks", "c", ""]], "the chip says both");
  assert.deepEqual(left(pick("b", { harness: "codex" })), [["Fallbacks", "c", ""]], "no effort picked: the role's goes too");
  assert.deepEqual(left(null), [["Fallbacks", "c", ""]], "none picked empties all three");
  // An effort the change itself set goes with the model it came with, and the role's own is not back.
  const set = [{ key: "effort", label: "Effort", value: "xhigh", was: "high" }];
  assert.deepEqual(left(pick("c", { harness: "codex" }), null, set), []);
  // A hub from before a pick was taken whole keeps the role's effort: said until another is picked, never confirmed unseen.
  const older = (to, all = kept, had = "", from = pick("b")) => P.factsEdited(all, from, to, { had }).map((f) => [f.label, f.value, f.was]);
  assert.deepEqual(older(pick("b", { harness: "codex" })), [["Effort", "high", ""], ["Fallbacks", "c", ""]], "the role's stays");
  assert.deepEqual(older(pick("b", { harness: "codex", effort: "low" })), [["Fallbacks", "c", ""]], "another picked: the chip says it");
  assert.deepEqual(older(null), [["Fallbacks", "c", ""]], "none picked empties it there too");
  assert.deepEqual(older(pick("c"), set), [["Effort", "high", ""]], "the change's own goes, the role's is back");
  assert.deepEqual(older(pick("c"), [{ ...set[0], was: "Default" }]), [], "the role had none");
  // The proposal's effort was the chip's to say, so it had no row: what the role had is read from what it was.
  assert.deepEqual(older(pick("c"), [], "high", pick("b", { effort: "low" })), [["Effort", "high", ""]]);
  assert.deepEqual(older(pick("c"), [], "Default", pick("b", { effort: "low" })), []);
  // Which of the two is the welcome's to say, by the name both sides say.
  assert.match(source("asks/ProposalCard.tsx"), /changes\(\) && !status\(\)\?\.features\?\.includes\(ROLE_PICK_WHOLE_FEATURE\) \? \{ had: facts\(\)\.was\.Effort \?\? "" \} : null/);
  assert.equal(P.ROLE_PICK_WHOLE_FEATURE, "role_pick_whole");
  assert.match(source("../../sync/src/frames.ts"), /ROLE_PICK_WHOLE = "role_pick_whole"/);
});

test("a rule's long words left as they are, beside another change, are drawn once: by the card", () => {
  const words = "Cite every source, with its date and its author. ".repeat(8).trim();
  const quote = { kind: "quote", title: "Text", text: words };
  const p = part("rule.edit", { rule: "rul_1", text: words, private: true }, [meta(["Private", "on"]), quote]);
  const f = P.cardFacts(p, PRJ);
  assert.equal(P.cardKind(native, p), "rule");
  assert.deepEqual([f.rest, f.diff, f.was.Text ?? ""], [[], null, ""], "no second copy, no change drawn, nothing it was");
  assert.deepEqual(f.facts.map((x) => [x.label, x.value]), [["Private", "on"]], "what does change is said");
  // A long list of fallbacks is a row beside the model; any other quote keeps its block. Neither is said again as Set.
  const grants = { kind: "quote", title: "Can approve", text: words };
  const other = P.cardFacts(part("role.update", { role: "rol_1", may_decide: ["deploy"] }, [grants]), PRJ);
  assert.deepEqual([other.rest, other.facts], [[grants], []]);
  const list = { kind: "quote", title: "Fallbacks", text: words };
  const kept = P.cardFacts(part("role.update", { role: "rol_1", model: "b", fallbacks: [{ model: "c" }] }, [meta(["Model", "b", "Was: a"]), list]), PRJ);
  assert.deepEqual([kept.rest, kept.facts], [[], [{ key: "fallbacks", label: "Fallbacks", value: words, was: "" }]]);
});

test("fallbacks that stay are the role's own rows only while they are what the hub said", () => {
  const list = [
    { model: "Opus 5.5", harness: "claude-code", effort: "High", speed: null },
    { model: "Haiku 5.5", harness: null, effort: null, speed: "fast" },
    { model: "Sonnet 5.5", harness: "opencode", effort: " Low ", speed: "standard" },
    { model: "GPT-6 Sol" },
  ];
  // Word for word as `plain.rs` `fallback_words` puts them.
  const said = "Opus 5.5 in claude-code, High effort, Haiku 5.5, fast speed, Sonnet 5.5 in opencode, Low effort, GPT-6 Sol";
  assert.deepEqual(P.keptFallbacks(said, { fallbacks: list }), list);
  // The role changed since, in what it holds or in its order; not read yet; or with none.
  for (const now of [list.slice(1), [...list].reverse(), [{ ...list[0], effort: "Low" }, ...list.slice(1)], []]) assert.deepEqual(P.keptFallbacks(said, { fallbacks: now }), []);
  for (const none of [null, undefined, {}]) assert.deepEqual(P.keptFallbacks(said, none), []);
  assert.deepEqual(P.keptFallbacks("None", { fallbacks: [] }), []);
  assert.match(source("asks/ProposalCard.tsx"), /Array\.isArray\(args\(\)\.fallbacks\) \? \(args\(\)\.fallbacks as Row\[\]\) : keptFallbacks\(p\.fact\.value, target\(\)\)/, "the change's own where it sets them");
});

test("a harness is named, never told by a picture alone", () => {
  const s = source("asks/ProposalCard.tsx");
  assert.match(s, /<bdi class=\{marked\(harness\(\), props\.data\) \? "sr" : "aki-m-q"\}>\{harnessName\(harness\(\)\)\}<\/bdi>/, "to a screen reader; in sight where it has no mark of its own");
  assert.match(s, /markOf\(harness\) !== "i-server" \|\| !!data\.iconOf\(harness\)/);
  assert.equal((s.match(/<HarnessMark /g) ?? []).length, 1, "the role's model and each fallback, drawn by one part");
  assert.match(source("asks/ProposalEditor.tsx"), /label=\{\(v, r\) => labelled\([^\n]*inHarness\(v, r\)/, "the open field's chip too");
});

// ── Whose rule or role it is (#59468 P1-2) ──────────────────────────────────────────────────────────────────────

test("a bundle's change to another project's role or rule says whose it is; one of its own project does not", () => {
  const OTHER = "prj_01JD0000000000000000000009";
  const names = { [OTHER]: "The office move" };
  const nameOf = (id) => names[id] ?? "";
  const grant = part("role.update", { role: "rol_1", may_decide: ["spends"] }, [header("Change the role Movers in The office move: can approve", "Vans are paid on the day"), meta(["Can approve", "Spending money", "Was: None"])]);
  const words = part("rule.edit", { rule: "rul_1", text: "Book the lift and the van." }, [header("Change a rule in The office move", "The van was missed"), meta(["Text", "Book the lift and the van."])]);
  for (const [p, what] of [[grant, "Change the role Movers in The office move: can approve"], [words, "Change a rule in The office move"]]) {
    const f = P.cardFacts(p, PRJ);
    assert.equal(f.what, what);
    const by = (scope) => P.whose(f, scope && { id: "x", scope }, PRJ, nameOf);
    assert.deepEqual(by({ kind: "project", project: PRJ }), { scope: "", what: "" }, "its own project goes without saying");
    assert.deepEqual(by({ kind: "project", project: OTHER }), { scope: "The office move", what: "" });
    assert.deepEqual(by({ kind: "workspace" }), { scope: "Workspace", what: "" });
    // Its row not read here, or its project of no name here: the hub's own line, which names both.
    assert.deepEqual(by(null), { scope: "", what });
    assert.deepEqual(P.whose(f, undefined, PRJ, nameOf), { scope: "", what });
    assert.deepEqual(by({ kind: "project", project: "prj_01JD0000000000000000000008" }), { scope: "", what });
    assert.deepEqual(P.whose(f, { scope: { kind: "project", project: OTHER } }, null, nameOf), { scope: "The office move", what: "" }, "an ask from Home");
  }
  const s = source("asks/ProposalCard.tsx");
  assert.doesNotMatch(s, /\|\| "Role"/, "a role not read yet is called what the ask calls it, never Role");
  assert.match(s, /useRow\("rule", /);
});

// ── What a role may use (#59326 P1-2, #59468 P3-2 and P3-3) ─────────────────────────────────────────────────────

test("what a role may use is two rows: one said never stands for the other", () => {
  const may_use = { connections: ["con_01JD0000000000000000000000"], places: ["plc_01JD0000000000000000000000"] };
  assert.deepEqual(facts(part("role.create", role({ may_use }), [meta(["Integrations", "GitHub"])])), [["Integrations", "GitHub", ""], ["Places", "Set", ""]]);
  assert.deepEqual(facts(update({ may_use }, ["Places", "Studio server", "Was: None"])), [["Places", "Studio server", "None"], ["Integrations", "Set", ""]]);
  assert.deepEqual(facts(part("role.create", role({ may_use }), [olderRows({ "May use": "connections GitHub, places Studio server" })])).map(([l]) => l), ["May use"], "an older hub's one row says both");
  // The half that gives nothing goes without saying beside the one the hub said.
  assert.deepEqual(facts(update({ may_use: { ...may_use, places: [] } }, ["Integrations", "GitHub", "Was: None"])), [["Integrations", "GitHub", "None"]]);
  // A half a newer hub has: never dropped.
  assert.deepEqual(facts(part("role.create", role({ may_use: { ...may_use, skills: ["deploys"] } }), [meta(["Integrations", "GitHub"], ["Places", "Studio server"])])).at(-1), ["Skills", "deploys", ""]);
});

test("every grant taken away is said, with or without what it was", () => {
  const none = { connections: [], places: [] };
  assert.deepEqual(facts(update({ may_use: none }, ["May use", "None"])), [["May use", "None", ""]]);
  assert.deepEqual(facts(update({ may_use: none }, ["Integrations", "None", "Was: GitHub"])), [["Integrations", "None", "GitHub"]]);
  assert.deepEqual(facts(update({ may_use: none }, ["Name", "x"])), [["Name", "x", ""], ["Integrations", "None", ""], ["Places", "None", ""]]);
  assert.deepEqual(facts(update({ fallbacks: [] }, ["Fallbacks", "None: it waits"])), [["Fallbacks", "None: it waits", ""]]);
  // A command the hub writes with every field, set or not: null is a field it leaves alone.
  assert.deepEqual(facts(update({ model: "b", may_use: null, fallbacks: null }, ["Model", "b", "Was: a"], ["Fallbacks", "None"])), []);
});

test("a long list of grants is a block of its own, and never said again as Set", () => {
  const long = Array.from({ length: 30 }, (_, i) => `Integration ${i}`).join(", ");
  const diff = { kind: "diff", title: "Integrations", before: "", after: long };
  const may_use = { connections: ["con_01JD0000000000000000000000"], places: ["plc_01JD0000000000000000000000"] };
  const f = P.cardFacts(part("role.create", role({ may_use }), [meta(["Places", "Studio server"]), diff]), PRJ);
  assert.deepEqual([f.rest, f.facts.map((x) => [x.label, x.value])], [[diff], [["Places", "Studio server"]]]);
});

test("a place or an integration called None is a grant like any other", () => {
  const may_use = { connections: [], places: ["plc_01JD0000000000000000000000"] };
  assert.deepEqual(facts(part("role.create", role({ may_use }), [meta(["Places", "None"])])), [["Places", "None", ""]]);
  assert.deepEqual(facts(update({ may_use }, ["Places", "None"])), [["Places", "None", ""]]);
});

test("each part of a bundle asks what it is, and its header is a lead, never a list", () => {
  const asks = (name) => N.changeQuestion(part(name, {}, []));
  assert.deepEqual(["rule.add", "rule.edit", "role.create", "role.update"].map(asks), ["Add this rule?", "Update this rule?", "Create this role?", "Update this role?"]);
  assert.deepEqual(P.bundleLead(header("Every 30 minutes", "Research moves slowly")), { what: "Every 30 minutes", why: "Research moves slowly" });
  assert.equal(P.bundleLead(meta(["What", "x"])), null);
  assert.match(source("asks/ReviewBlocks.tsx"), /<Match when=\{bundleLead\(b\(\)\)\}>/);
});

test("a yes says what it does wherever it is picked, and a bundle of several kinds is about none of them alone", async () => {
  const Q = await load("asks/quick");
  const yes = (p) => Q.choicesOf(p).map((c) => c.label);
  assert.deepEqual(yes(part("role.create", role(), [])), ["Create role", "Not now"]);
  assert.deepEqual(yes(part("rule.add", { text: "x" }, [])), ["Add rule", "Not now"]);
  assert.deepEqual(yes({ id: "p", spec: { kind: "change", after: "x" } }), ["Make it", "Not now"], "an agent's own change, as it was");
  const about = (...names) => N.categoryOf({ record_raised: true, parts: names.map((n) => part(n, {}, [])) });
  assert.deepEqual([about("role.create"), about("rule.add", "rule.edit"), about("rule.add", "role.create")], ["Role", "Rule", "Settings"]);
});

test("Edit has a way back before anything is changed: Cancel, then Edited and Reset", () => {
  const s = source("asks/ProposalCard.tsx");
  assert.match(s, /when=\{dirty\(\) \|\| props\.part\.edited_by_member\}/);
  assert.match(s, /class="lk aki-cancel"[^>]*onClick=\{put\}/);
  assert.match(s, /<EditedMark edited dirty=\{dirty\(\)\}[^>]*onReset=\{put\}/);
});

test("Edit puts the keyboard in the first field, a model's chip too; what each field was is said by its name", () => {
  const editor = source("asks/ProposalEditor.tsx");
  assert.match(editor, /find\(":is\(input, textarea, \.aki-f-model button\)"\) \?\? find\("button"\)\)\?\.focus\(\)/);
  const card = source("asks/ProposalCard.tsx");
  for (const label of ["Name", "When to use", "Model", "At once"]) assert.match(card, new RegExp(`\\{ label: "${label}", was: `), label);
  assert.match(card, /<span class="aki-was">\{factLabel\(w\.label\)\}<\/span>/);
});

test("a name and what a field was keep their own direction beside the page's", () => {
  const s = source("asks/ProposalCard.tsx");
  for (const kept of ["<bdi>{name()}</bdi>", "<bdi>{factValue(theirs().scope)}</bdi>", "<bdi>{theirs().what}</bdi>", "<bdi>{factValue(w.was)}</bdi>", "was <bdi>{factValue(wasWords(", 'was <bdi>{wasWords(facts().was.Text ?? "", "text")}</bdi>', '<bdi class="aki-m-n">{face().name}</bdi>']) assert.ok(s.includes(kept), kept);
});

test("every surface draws the card once, in place of the blocks, the words and Edit under them", () => {
  for (const [file, level] of [["asks/AskCard.tsx", 4]]) {
    const s = source(file);
    assert.equal((s.match(/<ProposalCard /g) ?? []).length, 1, file);
    assert.match(s, new RegExp(`<ProposalCard [^>]*head=\\{${level}\\}`), `${file}: it heads itself`);
  }
  const q = source("asks/Questions.tsx");
  assert.equal((q.match(/<ProposalCard /g) ?? []).length, 1);
  assert.doesNotMatch(q, /<ProposalCard [^>]*head=/, "on Inbox's page the question is its head");
  assert.match(q, /<ProposalActions class="akq-act"/, "and Edit stands on the question's line");
  for (const file of ["asks/AskCard.tsx", "asks/Questions.tsx"]) {
    const s = source(file);
    for (const drawn of ["<ReviewBlocks blocks={props.part.blocks}", "<FullWords part={props.part}"]) {
      for (let at = s.indexOf(drawn); at >= 0; at = s.indexOf(drawn, at + 1)) {
        const before = s.slice(0, at);
        const when = before.slice(before.lastIndexOf("<Show when="));
        assert.ok(/!card\(\)/.test(when), `${file}: ${drawn} beside the card`);
      }
    }
  }
  assert.match(source("asks/AskView.tsx"), /<Show when=\{!cardKind\(props\.ask, props\.part\)\}>\s*<ReviewBlocks/);
});

test("the card's words: labels and values, no sentence, no mid-dot, no Node", () => {
  const s = ["asks/ProposalCard.tsx", "asks/proposalFacts.ts"].map(source).join("\n");
  assert.doesNotMatch(s, /\u00b7/);
  assert.doesNotMatch(s, />[^<{]*\bNodes?\b[^<]*</);
  assert.match(s, /<RoleBotAvatar [^>]*size=\{44\} edge/, "a small cut pal");
  assert.doesNotMatch(s, /<RoleBotAvatar [^>]*\blive\b/, "never a live stage");
  assert.doesNotMatch(s, /This change<|"What it does"|Full change/);
});
