// A bundle of proposed settings over several projects and the workspace (`asks/bundleScope.ts`, `asks/BundleReview.tsx`),
// as rules: where each change is, however much of it is read here; the groups and their numbers down the page; a name for
// each change that says what it does and tells it from every other; what is picked, and how it ended; a card that never
// leaves its place unsaid; what a row's tick sends for all of them; why none were made when one could not be; and the
// sheet, drawn flat. On a real hub, in Chrome: asks-cross-project-bundle-browser.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const source = (p) => asEnglish(readFileSync(resolve(HERE, "../src", p), "utf8"));
const [B, P, R, F] = await loadMany(["asks/bundleScope", "asks/proposalFacts", "asks/rowAnswer", "asks/refusal"]);

const id = (kind, n) => `${kind}_01JD00000000000000000000${String(n).padStart(2, "0")}`;
const prj = (n) => id("prj", n);
const names = ["Pill", "Books", "Harbor launch", "Atlas"];
const projects = names.map((name, n) => ({ id: prj(n), name }));
const inProject = (n) => ({ kind: "project", project: prj(n) });
const workspace = { kind: "workspace" };
const auditors = names.map((_, n) => ({ id: id("rol", n), name: "gate-auditor", scope: inProject(n) }));
const rules = [{ id: id("rul", 1), scope: inProject(1), text: "Close by the 5th." }];
const look = { projects, role: (x) => auditors.find((r) => r.id === x), rule: (x) => rules.find((r) => r.id === x) };
const unread = { projects, role: () => undefined, rule: () => undefined };

const header = (what) => ({ kind: "meta", title: "This change", items: [{ label: "What", value: what, note: "" }] });
let n = 0;
const part = (of, what, more = []) => ({ id: `c${++n}`, required: true, recommended: null, blocks: [header(what), ...more], spec: { kind: "change", before: "", after: "words", of } });
const setting = (name, args, what, more) => part({ kind: "setting", command: { name, args } }, what, more);
const audit = (p) => setting("role.update", { role: auditors[p].id, model: "gemini-4-neon" }, `Change the role gate-auditor in ${names[p]}: model`, [{ kind: "meta", title: "", items: [{ label: "Model", value: "gemini-4-neon", note: "Was: gpt-6-sol" }] }]);
const rule = (scope, where, text = "Audits read the exact commit.") => setting("rule.add", { scope, text }, `Add a rule in ${where}`, [{ kind: "meta", title: "", items: [{ label: "Text", value: text, note: "" }, { label: "Scope", value: where, note: "" }] }]);
const ask = (parts, more = {}) => ({ id: id("ask", 1), record_raised: true, state: "open", project: prj(0), together: true, parts, ...more });
const placed = (p, l = look, own = prj(0)) => B.scopeOf(p, l, own);

test("a bundle is the record's own ask of several changes, and no other ask is taken for one", () => {
  const two = [audit(0), audit(1)];
  assert.equal(B.isBundledSettingsAsk(ask(two)), true);
  assert.equal(B.isBundledSettingsAsk(ask(two, { record_raised: false })), false, "an agent's own");
  assert.equal(B.isBundledSettingsAsk(ask([two[0]])), false, "one change");
  // A setting asked with the key it needs is answered part by part, by its own controls.
  assert.equal(B.isBundledSettingsAsk(ask([two[0], { id: "k", spec: { kind: "secret", name: "KEY" } }])), false);
  assert.equal(B.isBundledSettingsAsk(ask([part({ kind: "project_setup", setup: {} }, "x"), two[0]])), false);
  for (const none of [null, undefined, {}, { record_raised: true }]) assert.equal(B.isBundledSettingsAsk(none), false);
});

test("where a change is: by what its command names, then by the rule or role it is about", () => {
  assert.deepEqual(placed(audit(1)), { key: `project:${prj(1)}`, kind: "project", id: prj(1), name: "Books" });
  assert.equal(placed(rule(workspace, "Workspace")).kind, "workspace");
  assert.equal(placed(rule(inProject(2), "Harbor launch")).name, "Harbor launch");
  assert.equal(placed(setting("rule.edit", { rule: rules[0].id, text: "x" }, "Change a rule in Books")).id, prj(1));
  assert.equal(placed(setting("project.set_hive_heartbeat", { project: prj(3), minutes: 30 }, "Change how often Atlas's Hive checks in")).id, prj(3));
  assert.equal(placed(part({ kind: "routine", routine: { name: "Digest", scope: workspace } }, "A new routine: Digest in Workspace")).kind, "workspace");
  assert.equal(placed(part({ kind: "memory", project: prj(1), on: true }, "Memory on for Books?")).id, prj(1));
  assert.equal(placed(part({ kind: "outcome", title: "Audits on time" }, "A new outcome: Audits on time in Pill")).id, prj(0), "always the asking thread's own");
});

test("where a change is while its role is not read here: by the hub's own line, never by a guess", () => {
  assert.equal(placed(audit(2), unread).id, prj(2));
  assert.equal(placed(setting("role.update", { role: id("rol", 9) }, "Change the role Reader in Workspace: model"), unread).kind, "workspace");
  // A role or a rule whose line names no place, not read yet or gone: never taken for the asker's own.
  for (const own of [prj(0), null]) {
    assert.equal(placed(setting("role.update", { role: id("rol", 9) }, "Change the role gate-auditor: model"), unread, own).kind, "unknown");
    assert.equal(placed(setting("rule.edit", { rule: id("rul", 9), text: "x" }, "Change a rule"), unread, own).kind, "unknown");
  }
  // Any other the hub names no place for is the asker's own.
  assert.equal(placed(setting("project.set_x", {}, "Change how it checks in"), unread).id, prj(0));
  // A project not read here, two of one name, or no line at all: not known, and said so.
  assert.equal(placed(setting("role.update", { role: id("rol", 9) }, "Change the role gate-auditor in Elsewhere: model"), unread).kind, "unknown");
  const twins = { ...unread, projects: [...projects, { id: prj(9), name: "Books" }] };
  assert.equal(placed(audit(1), twins).kind, "unknown");
  assert.equal(placed({ ...audit(1), blocks: [] }, unread).kind, "unknown");
  // The longest name that fits, not the end of another.
  const nested = { ...unread, projects: [{ id: prj(7), name: "Books" }, { id: prj(8), name: "Year in Books" }] };
  assert.equal(placed(setting("role.update", { role: id("rol", 9) }, "Change the role x in Year in Books: model"), nested).id, prj(8));
  // A new rule's project not read here is named as the hub's row names it.
  assert.equal(placed(rule(inProject(8), "Quiet Studio")).name, "Quiet Studio");
});

test("the workspace's changes come first, then each project's as first named; numbered as they are read", () => {
  const parts = [audit(1), rule(inProject(0), "Pill"), audit(3), rule(workspace, "Workspace"), rule(inProject(1), "Books")];
  const b = B.bundleOf(parts, look, prj(0));
  assert.deepEqual(b.groups.map((g) => [g.scope.name, g.parts.map((x) => x.n)]), [["Workspace", [1]], ["Books", [2, 3]], ["Pill", [4]], ["Atlas", [5]]]);
  assert.deepEqual([b.crossScope, b.changes, b.projects], [true, 5, 3]);
  assert.deepEqual(b.laidOut.map((p) => p.id), [parts[3], parts[0], parts[4], parts[1], parts[2]].map((p) => p.id), "none left out, none twice");
  const one = B.bundleOf([audit(1), rule(inProject(1), "Books")], look, prj(0));
  assert.deepEqual([one.crossScope, one.groups.length], [false, 1]);
});

test("a place not known is last and apart, and never makes an ask one of several places", () => {
  const lost = setting("role.update", { role: "x" }, "Change the role y in Elsewhere: model");
  const b = B.bundleOf([lost, audit(0), audit(1)], look, prj(0));
  assert.deepEqual([b.crossScope, b.groups.map((g) => g.scope.kind)], [true, ["project", "project", "unknown"]]);
  assert.deepEqual(b.laidOut.map((p) => p.id).at(-1), lost.id);
  const one = B.bundleOf([lost, audit(0)], look, prj(0));
  assert.deepEqual([one.crossScope, one.laidOut.map((p) => p.id)[0]], [false, lost.id], "read in the order asked");
  // The workspace's alone, asked from a project, while its role is still on its way here: never "Workspace" and "Pill".
  const shared = [setting("role.update", { role: id("rol", 9), at_once: 2 }, "Change the role Reader: threads at once"), rule(workspace, "Workspace")];
  assert.equal(B.bundleOf(shared, unread, prj(0)).crossScope, false);
  const said = [setting("role.update", { role: id("rol", 9), at_once: 2 }, "Change the role Reader in Workspace: threads at once"), rule(workspace, "Workspace")];
  assert.deepEqual(B.bundleOf(said, unread, prj(0)).groups.map((g) => g.scope.kind), ["workspace"]);
});

const answered = (p, kind, lapsed) => ({ ...p, answer: { value: { kind, ...(kind === "text" ? { text: "Ask Sam first" } : {}) }, ...(lapsed ? { lapsed: "It changed." } : {}) } });

test("what it holds, in counts alone: while it is open, once it is answered, and taken back", () => {
  const facts = (parts, more = {}) => B.bundleFacts(B.bundleOf(parts, look, prj(0)), { state: "open", together: true, ...more });
  const roll = [...names.keys()].map(audit);
  const all = [...roll, rule(workspace, "Workspace")];
  assert.deepEqual(facts(all), ["5 changes", "4 projects", "Applied together"]);
  assert.deepEqual(facts([audit(0), rule(workspace, "Workspace")], { together: false }), ["2 changes", "1 project"]);
  assert.deepEqual(facts([audit(0), rule(inProject(0), "Pill")]), ["2 changes", "Applied together"]);
  const ended = [answered(all[0], "yes"), answered(all[1], "yes"), answered(all[2], "no"), answered(all[3], "text"), answered(all[4], "yes", true)];
  assert.deepEqual(facts(ended, { state: "answered" }), ["5 changes", "4 projects", "2 approved", "1 not now", "1 in words", "1 not made"]);
  assert.deepEqual(facts(all.map((p) => answered(p, "yes")), { state: "withdrawn" }), ["5 changes", "4 projects"], "its yeses made nothing");
  assert.deepEqual([[{ kind: "project" }, { kind: "project" }], [{ kind: "project" }], [{ kind: "project" }, { kind: "workspace" }], [null, null]].map(B.morePlaces), ["2 more projects", "1 more project", "2 more", "2 more"]);
});

test("how a place's changes ended: one that lapsed was not made, words are words, and nothing is said of an ask taken back", () => {
  const [a, b] = [audit(0), audit(1)];
  const said = (parts, state = "answered") => B.endedWords(parts, state);
  assert.deepEqual([said([answered(a, "yes")]), said([answered(a, "no")]), said([answered(a, "text")]), said([answered(a, "yes", true)])], ["Approved", "Not now", "In words", "Not made"]);
  assert.equal(said([answered(a, "yes"), answered(b, "yes")]), "Approved");
  assert.equal(said([answered(a, "yes"), answered(b, "yes", true)]), "1 approved, 1 not made");
  for (const state of ["withdrawn", "open"]) assert.equal(said([answered(a, "yes")], state), "", state);
  assert.equal(said([answered(a, "yes"), b]), "", "one still open");
  // The ask's own page and its card say it of the part itself.
  assert.match(source("asks/AskCard.tsx"), /\(kind === "yes" \|\| kind === "always"\) && \(p\.answer as Row \| undefined\)\?\.lapsed\) return \{ line: "Not made"/);
  // Nor does its line in the thread have a tick.
  assert.match(source("asks/AskReceipt.tsx"), /=== "no" \|\| !!a\.lapsed/);
});

test("what is picked: words apart from a yes, and a blank Answer in words is the member's own, never filled", () => {
  const q = (kind, more = {}) => ({ value: kind ? { kind } : null, skipped: false, words: false, ...more });
  const words = q("text", { words: true });
  const blank = q(null, { words: true });
  assert.deepEqual(B.picksOf([q(), q()]), { state: "none", left: 2, yes: 0, no: 0, words: 0 });
  assert.deepEqual(B.picksOf([q("yes"), q()]), { state: "some", left: 1, yes: 1, no: 0, words: 0 });
  assert.deepEqual(B.picksOf([q("yes"), q("yes")]), { state: "yes", left: 0, yes: 2, no: 0, words: 0 });
  assert.deepEqual(B.picksOf([...Array(12).fill(q("yes")), q("no"), words]), { state: "mix", left: 0, yes: 12, no: 1, words: 1 });
  assert.deepEqual(B.picksOf([q("yes"), blank]), { state: "mix", left: 0, yes: 1, no: 0, words: 1 });
  assert.deepEqual([q(), q("no"), blank, q(null, { skipped: true })].map(B.pickedAny), [false, true, true, true]);
  // Sending the rest as yeses leaves it alone too, and Send stops at it.
  assert.match(source("asks/AskView.tsx"), /qs\(\)\.flatMap\(\(q\) => \(pickedAny\(q\) \? \[\] : \[q\.part\]\)\),\s*"yes",/);
});

test("one change that could not be made: said on it alone, by the part the hub names, whatever its project is called", () => {
  // The hub's own words (`setting.rs` `answered`): a role refused, one sealed away since, any other setting.
  const tail = " Nothing in this ask was changed: say no to that part, or ask the thread to propose it anew.";
  for (const why of [
    "The change to the role gate-auditor in Networking can no longer be made as asked, so it was not made. The thread will propose it again if it still applies.",
    "The change to the role can no longer be made as asked, so it was not made.",
    "\u201cChange a rule in Networking\u201d can no longer be done as it was asked, so it was not done. The thread will ask again if it still applies.",
    "\u201cChange a rule in Offline connection\u201d could not be made (the rule was removed).",
    "The programs of the routine Digest changed after this was asked, so the change was not made. The thread will propose it again if it still applies.",
  ]) {
    const words = F.refusalWords(why + tail);
    assert.equal(words, F.ONE_STOPPED(), why);
    assert.equal(F.faultKindOf(words), "refused", "never offered as Retry");
    assert.equal(F.isRewrittenRefusal(why + tail), false);
  }
  for (const words of [F.ONE_STOPPED(), F.THIS_STOPPED()]) assert.doesNotMatch(words, /try again|connection/i);
  assert.equal(F.stoppedPart({ why: "ask_part", part: "c2", reason: "x" }), "c2");
  for (const other of [null, undefined, {}, { why: "conflict", part: "c2" }, { why: "ask_part" }, { why: "ask_part", part: 2 }]) assert.equal(F.stoppedPart(other), null);
  // A line lost is still one.
  assert.equal(F.refusalWords("network error"), F.NO_CONNECTION());
  // Every way a bundle's answers go reads the part, and says why on it before it would on them all.
  assert.equal(source("asks/sendRow.ts").match(/stoppedPart\(res\.rejected\)/g).length, 2);
  assert.match(source("asks/AskView.tsx"), /if \(stopped && answers\.some\(\(a\) => a\.part === stopped\)\) stopAt\(props\.id, stopped\);\s*else setRefused\(why\);/);
});

test("each change is named by what it does, told from every other, its place before it", () => {
  const label = (p, cross = true, l = look) => B.partIndexLabel(p, l, placed(p, l), cross);
  const all = names.map((_, p) => label(audit(p)).text);
  assert.deepEqual(all, names.map((x) => `${x}, gate-auditor, gemini-4-neon`));
  assert.equal(new Set(all).size, names.length);
  assert.deepEqual(label(audit(1), true, unread), { name: "gate-auditor", model: "gemini-4-neon", scope: "Books", text: "Books, gate-auditor, gemini-4-neon" }, "read off the hub's line");
  assert.deepEqual(label(audit(0), false), { name: "gate-auditor", model: "gemini-4-neon", scope: "", text: "gate-auditor, gemini-4-neon" }, "in one place, no place");
  const role = (args, what) => label(setting("role.update", { role: auditors[1].id, ...args }, what));
  assert.equal(role({ model: "Opus 5.5", effort: "High" }, "Change the role gate-auditor in Books: model").model, "Opus 5.5, High");
  // One that changes no model says what it does change; one that changes more than its model says that too.
  assert.deepEqual([role({ asks_first: "never" }, "Change the role gate-auditor in Books: approval level")].map((l) => [l.name, l.model])[0], ["gate-auditor: approval level", ""]);
  assert.deepEqual([role({ model: "Opus 5.5", may_use: {} }, "Change the role gate-auditor in Books: model, can approve and may use")].map((l) => [l.name, l.model])[0], ["gate-auditor: can approve, may use", "Opus 5.5"]);
  assert.equal(role({ at_once: 2, reads_only: true }, "Change the role gate-auditor in Books: threads at once and read only").name, "gate-auditor: threads at once and read only");
  assert.equal(label(setting("role.update", { role: "x", at_once: 2 }, "Change the role Lead: night in Books: threads at once"), true, unread).name, "Lead: night: threads at once");
  assert.equal(label(rule(workspace, "Workspace")).text, "Workspace, Audits read the exact commit.");
  assert.equal(label(rule(workspace, "Workspace", `${"long ".repeat(40)}\nmore`)).name.length, 80);
  assert.equal(label(setting("role.create", { scope: inProject(1), name: "Closer" }, "Create the role Closer in Books")).text, "Books, New role: Closer");
  assert.equal(label(part({ kind: "routine", routine: { name: "Digest", scope: inProject(0) } }, "A new routine: Digest in Pill")).name, "New routine: Digest");
  assert.equal(label(part({ kind: "outcome", title: "Audits on time" }, "A new outcome: Audits on time in Pill")).name, "New outcome: Audits on time");
  assert.equal(label(setting("project.rename", { project: prj(1), name: "Ledger" }, "Rename Books")).name, "Rename Books");
  assert.equal(label({ ...setting("rule.edit", { rule: "x" }, ""), blocks: [] }).name, "Update this rule", "never an id, never empty");
});

test("over several places a card always says whose it is, the ask's own project and the workspace too; under its place's name, never twice", () => {
  const scopeRow = (p, placing) => P.cardFacts(p, prj(0), placing).facts.filter((f) => f.key === "scope").map((f) => f.value);
  const ours = rule(inProject(0), "Pill");
  assert.deepEqual([scopeRow(ours), scopeRow(ours, "always"), scopeRow(ours, "headed")], [[], ["Pill"], []]);
  const shared = rule(workspace, "Workspace");
  assert.deepEqual([scopeRow(shared), scopeRow(shared, "always"), scopeRow(shared, "headed")], [["Workspace"], ["Workspace"], []]);
  const whose = (role, placing, what = "the hub's line") => P.whose({ what }, role, prj(0), (x) => projects.find((p) => p.id === x)?.name ?? "", placing);
  assert.deepEqual([whose(auditors[0]).scope, whose(auditors[0], "always").scope, whose(auditors[0], "headed").scope], ["", "Pill", ""]);
  assert.deepEqual([whose(auditors[1]).scope, whose(auditors[1], "always").scope, whose(auditors[1], "headed").scope], ["Books", "Books", ""]);
  assert.equal(whose({ scope: workspace }, "always").scope, "Workspace");
  // Not read yet: the hub's line, which names both, wherever it stands.
  for (const placing of ["foreign", "always", "headed"]) assert.deepEqual(whose(undefined, placing), { scope: "", what: "the hub's line" }, placing);
});

test("a row's tick approves every change of a long bundle in one step, and prints one line", () => {
  for (const many of [14, 32]) {
    const parts = Array.from({ length: many }, (_, i) => ({ ...audit(i % names.length), id: `c${i + 1}` }));
    const r = R.rowAnswer(ask(parts), () => ({}));
    assert.equal(r.ok, true);
    assert.deepEqual([r.parts.length, R.approves(r.parts), r.label], [many, true, `Send ${many} answers`]);
    assert.ok(r.parts.every((p) => p.step.how === "answer" && p.step.value.kind === "yes" && p.mine === null));
    // Printed as the first and "+N" (`NeedsYou.tsx`), so its length never grows with the bundle.
    assert.equal(r.says[0], "Update role");
    // One the member said no to, and the tick no longer approves them all.
    const mixed = R.rowAnswer(ask(parts), (p) => (p === "c2" ? { picked: ["no"] } : {}));
    assert.equal(R.approves(mixed.parts), false);
    // A comment beside one goes with it: said on the row, so the thread's card leaves it to the ask's page.
    assert.equal(r.own, "");
    assert.notEqual(R.rowAnswer(ask(parts), (p) => (p === "c2" ? { note: "Only until June" } : {})).own, "");
  }
  assert.match(source("asks/AskCard.tsx"), /return r\.ok && !r\.own && /);
});

test("offered by the hub, or drawn for changes in several places all the same", () => {
  const review = source("asks/BundleReview.tsx");
  assert.match(review, /return b\.crossScope \|\| hasFeature\("cross_project_settings_propose"\) \? b : null;/);
  // Each surface asks that one place, never the feature by itself.
  for (const f of ["asks/AskView.tsx", "asks/AskCard.tsx", "asks/Questions.tsx", "asks/Ledger.tsx"]) assert.doesNotMatch(source(f), /cross_project_settings_propose/, f);
  assert.match(source("asks/AskCard.tsx"), /placing=\{bundled\.grouped\(\) \? "always" : undefined\}/);
});

test("drawn flat: pills alone, no box's line or shadow, one hairline between two places, and a finger's 44px", () => {
  const css = source("asks/ask-bundle.css").replace(/\/\*[\s\S]*?\*\//g, "");
  const rest = css.replace(/@media \(forced-colors: active\) \{[\s\S]*?\n\}/, "");
  const rulesOf = [...rest.matchAll(/([^{}@;]+)\{([^{}]*)\}/g)].map((m) => [m[1].trim(), m[2]]);
  const lines = rulesOf.flatMap(([sel, body]) => [...body.matchAll(/(?:^|[\s;])((?:border(?!-radius)|box-shadow)[\w-]*)\s*:\s*([^;]+)/g)].filter((m) => m[2].trim() !== "0").map((m) => [sel, m[1], m[2].trim()]));
  assert.deepEqual(lines, [[".bd .akv-parts > .akq ~ .abn-h", "border-top", "1px solid var(--u-rule)"]]);
  // What it holds is plain text; only what is pressed is a pill, and those are the app's own buttons.
  assert.deepEqual(rulesOf.filter(([, body]) => /background/.test(body)).map(([sel]) => sel), []);
  assert.match(rulesOf.find(([sel]) => sel === ".abn-acts > .btn")[1], /min-height: 44px;[\s\S]*border-radius: var\(--u-r-pill\)/);
  const coarse = /@media \(any-hover: none\), \(pointer: coarse\) \{([\s\S]*?)\n\}/.exec(rest)[1];
  assert.match(coarse, /\.abn-ix > summary,\s*\.bd \.akv-parts\[data-bundle\] \.abn-cm \{\s*min-height: 44px;/);
  assert.match(rest, /\.phn \.abn-ix > summary,\s*\.bd \.phn \.akv-parts\[data-bundle\] \.abn-cm \{\s*min-height: 44px;/);
  // How a question, its answers and its card are drawn changes for a bundle's page alone.
  for (const [sel] of rulesOf) if (/\.(?:aop|aki|akq)/.test(sel) && !/\.abn-h ~ \.akq/.test(sel)) assert.match(sel, /\[data-bundle\]|^\.bd \.akv-parts > \.akq ~ \.abn-h$/, sel);
  assert.doesNotMatch(rest, /:has\(/);
  // No mid-dot, and no sentence for a count.
  for (const f of ["asks/BundleReview.tsx", "asks/bundleScope.ts"]) assert.doesNotMatch(source(f), /\u00b7/, f);
});
