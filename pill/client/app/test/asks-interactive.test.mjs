// Interactive asks, slice 2 (itm_01M9NWT7FSTXS59EDVCD46JNQ3; spec pag_01M9TMXXNH6JHES2RV9YGN1N8T): a `model` part answered
// with the unified picker, a `text` part's editable proposal (`initial`), a `change` part's proposal edited in place, and
// a whole new project's setup (`project.propose`) edited and created in one press. Pure: what each proposes, the patch an
// edit sends, what a row of Inbox prints and ticks, the conditions' parity with `@pill/sync`, and, read from the source,
// that every way an answer goes out sends the member's edit first.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const source = (p) => asEnglish(readFileSync(resolve(HERE, "../src", p), "utf8"));

const E = await load("asks/askEdits");
const R = await load("asks/rowAnswer");
const Q = await load("asks/quick");
const N = await load("asks/native");
const W = await load("asks/when");
const SW = await load("../../sync/src/when");

const change = (of, more = {}) => ({ id: "p", required: true, spec: { kind: "change", of, before: "", after: more.after ?? "" }, ...more.part });
const setting = (name, args, after = "") => change({ kind: "setting", command: { name, args } }, { after });
const setup = (s, sealed = false) => change({ kind: "project_setup", setup: s, ...(sealed ? { sealed_origin: true } : {}) }, { after: `Project: ${s.name}` });
const ask = (parts) => ({ id: "ask_1", parts });
const none = () => ({});

// ── What a part proposes ───────────────────────────────────────────────────────────────────────────────────────

test("proposalOf: every kind Inbox edits, and none it never does", () => {
  assert.deepEqual(E.proposalOf(change({ kind: "rule", rule: null }, { after: "Ship on Fridays" })), { kind: "rule", text: "Ship on Fridays" });
  assert.deepEqual(E.proposalOf(change({ kind: "outcome", title: "Launch", statement: "Live" })), { kind: "outcome", title: "Launch", statement: "Live" });
  assert.equal(E.proposalOf(setting("rule.add", { text: "Be kind" })).text, "Be kind");
  const role = E.proposalOf(setting("role.create", { name: "writer", text: "Notes", model: "m1", harness: "h", effort: "high", at_once: 2 }));
  assert.deepEqual(role, { kind: "role", create: true, fields: ["name", "text", "model", "at_once"], name: "writer", text: "Notes", model: { model: "m1", harness: "h", effort: "high" }, at_once: 2 });
  // A role's change: only the fields it touches.
  assert.deepEqual(E.proposalOf(setting("role.update", { role: "rol_1", model: "m2" })).fields, ["model"]);
  assert.equal(E.proposalOf(setting("role.update", { role: "rol_1", reads_only: true })), null, "nothing a person edits");
  // A routine: never its program; a project's routine never its model.
  const turn = E.proposalOf(change({ kind: "routine", routine: { name: "Digest", scope: { kind: "workspace" }, does: { kind: "turn", text: "Sum up", model: "m" } } }));
  assert.equal(turn.prompt, "Sum up");
  assert.equal(turn.modelEditable, true);
  assert.equal(turn.program, false);
  const inProject = E.proposalOf(change({ kind: "routine", routine: { name: "D", scope: { kind: "project", project: "prj_1" }, does: { kind: "turn", text: "x" } } }));
  assert.equal(inProject.modelEditable, false);
  const script = E.proposalOf(change({ kind: "routine", routine: { name: "Backup", scope: { kind: "workspace" }, does: { kind: "script", script: {} } } }));
  assert.equal(script.prompt, null);
  assert.equal(script.program, true);
  assert.equal(E.proposalOf(setting("project.create", { name: "Atlas", hive: { model: "m" } })).kind, "project_create");
  assert.equal(E.proposalOf(setup({ name: "Books" })).kind, "project_setup");
  for (const p of [change({ kind: "memory", project: "prj_1", on: false }), change({ kind: "role", role: "rol_1" }), setting("job.start", { command: "ls" }), { id: "x", spec: { kind: "approve" } }]) assert.equal(E.proposalOf(p), null);
});

// ── The patch an edit sends ────────────────────────────────────────────────────────────────────────────────────

test("patchOf: only what changed, as ask.edit takes it; nothing when nothing did", () => {
  const rule = E.proposalOf(setting("rule.add", { text: "Be kind" }));
  assert.equal(E.patchOf(rule, { ...E.draftOf(rule), text: "  Be kind " }), null, "trimmed the same");
  assert.deepEqual(E.patchOf(rule, { ...E.draftOf(rule), text: "Be kinder " }), { kind: "rule", text: "Be kinder" });

  const role = E.proposalOf(setting("role.create", { name: "writer", text: "", model: "m1", at_once: 2 }));
  assert.deepEqual(E.patchOf(role, { ...E.draftOf(role), model: null, at_once: null }), { kind: "role", clear_model: true, clear_at_once: true });
  assert.deepEqual(E.patchOf(role, { ...E.draftOf(role), model: { model: "m2", harness: null, effort: "low" }, at_once: 4 }), { kind: "role", model: { model: "m2", effort: "low" }, at_once: 4 });

  const routine = E.proposalOf(change({ kind: "routine", routine: { name: "B", scope: { kind: "workspace" }, does: { kind: "script" } } }));
  assert.deepEqual(E.patchOf(routine, { ...E.draftOf(routine), name: "Nightly", prompt: "never sent" }), { kind: "routine", name: "Nightly" }, "a program's routine: its name alone");

  const created = E.proposalOf(setting("project.create", { name: "Atlas", hive: { model: "m" } }));
  assert.deepEqual(E.patchOf(created, { ...E.draftOf(created), icon: { kind: "glyph", glyph: "book" }, hive: null }), { kind: "project_create", icon: { kind: "glyph", glyph: "book" } }, "a team model is never cleared");
});

test("a project's setup: its name, icon and team, each sent only when changed", () => {
  const s = { name: "Books", icon: { kind: "glyph", glyph: "book" }, hive: { model: { model: "m" }, why: "Plans well" }, metadata: { goals: ["Close November"] } };
  const p = E.proposalOf(setup(s));
  const d = E.draftOf(p);
  assert.equal(E.patchOf(p, d), null);
  const edited = { kind: "project_setup", draft: { setup: { ...s, name: " Bookkeeping ", icon: null, workhorse: { model: { model: "w" }, at_once: 5 } } } };
  assert.deepEqual(E.patchOf(p, edited), { kind: "project_setup", name: "Bookkeeping", icon: null, workhorse: { model: { model: "w" }, at_once: 5 } });
  // A role's model taken away: the workspace's default.
  assert.deepEqual(E.patchOf(p, { kind: "project_setup", draft: { setup: { ...s, hive: null } } }), { kind: "project_setup", hive: null });
  // What the agent hands over is never the member's to edit, nor is a section an older hub still keeps on the ask.
  assert.equal(E.patchOf(p, { kind: "project_setup", draft: { setup: { ...s, metadata: "other", rules: ["x"], summary: "y" } } }), null);
  // A draft held from before the editor was a name and a team still reads.
  assert.deepEqual(E.patchOf(p, { kind: "project_setup", draft: { setup: { ...s, name: "Ledger" }, off: { rules: [0] }, drop: { places: true } } }), { kind: "project_setup", name: "Ledger" });
  // The hub's `ask.edit` patch around it, and whether the part says Edited.
  const part = setup(s);
  assert.deepEqual(E.askEditPatch(part, { draft: edited }).kind, "change");
  assert.equal(E.editDirty(part, { draft: edited }), true);
  assert.equal(E.editDirty(part, { draft: d }), false);
  assert.equal(E.editedByMember({ ...part, edited_by_member: true }, undefined), true, "kept by the hub");
  assert.equal(E.createProjectLabel(true), "Create project (edited)");
});

// ── A row of Inbox ─────────────────────────────────────────────────────────────────────────────────────────────

test("a model part's row prints the model and ticks; Use default; with neither, no tick", () => {
  const part = { id: "m", required: true, spec: { kind: "model", question: "Which model for the writer?", suggested: { model: "claude-opus-5-5", effort: "high" }, why: "Long drafts", allow_clear: true } };
  const r = R.rowAnswer(ask([part]), none);
  assert.equal(r.ok, true);
  assert.deepEqual(r.says, ["claude-opus-5-5, high"]);
  assert.deepEqual(r.parts[0].step.value, { kind: "model", model: { model: "claude-opus-5-5", effort: "high" } });
  assert.equal(r.label, "Choose");
  const picked = R.rowAnswer(ask([part]), () => ({ model: { model: "gpt-6.1-terra", harness: "codex", effort: null } }));
  assert.deepEqual(picked.says, ["gpt-6.1-terra"]);
  assert.deepEqual([picked.own, picked.parts[0].mine], ["", "pick"]);
  const dflt = R.rowAnswer(ask([part]), () => ({ model: null }));
  assert.deepEqual(dflt.says, ["Use default"]);
  assert.deepEqual(dflt.parts[0].step.value, { kind: "model" });
  const bare = { id: "m", required: true, spec: { kind: "model", question: "Which?" } };
  assert.deepEqual(R.rowAnswer(ask([bare]), none), { ok: false, why: "No recommendation" });
  // Use default where the part does not allow it: no answer.
  assert.equal(E.modelAnswer(bare, null), null);
});

test("a text part's proposal ticks as proposed, or as the member edited it", () => {
  const part = { id: "t", required: true, spec: { kind: "text", question: "The release note?", multiline: true, initial: "Faster sync." } };
  const r = R.rowAnswer(ask([part]), none);
  assert.deepEqual(r.says, ["Faster sync."]);
  assert.equal(r.own, "");
  const mine = R.rowAnswer(ask([part]), () => ({ words: "Much faster sync." }));
  assert.deepEqual(mine.says, ["Much faster sync."]);
  assert.deepEqual([mine.own, mine.parts[0].mine], ["", "words"], "the row prints the words themselves");
  assert.equal(E.textEdited(part, "Faster sync. "), false);
  assert.equal(E.textEdited(part, "Other"), true);
  assert.equal(Q.recommendationOf(part).label, "Faster sync.");
});

test("a proposed project's row: Create project <Name>; never ticked from a sealed side", () => {
  const plain = setup({ name: "Campaigns" });
  const r = R.rowAnswer(ask([plain]), none);
  assert.equal(r.ok, true);
  assert.deepEqual(r.says, ["Create project Campaigns"]);
  assert.deepEqual(r.parts[0].step.value, { kind: "yes" });
  // What it hands its setup discussion never holds the tick back.
  assert.equal(R.rowAnswer(ask([setup({ name: "Books", metadata: { goals: ["Close"] } })]), none).ok, true);
  assert.deepEqual(R.rowAnswer(ask([setup({ name: "Vault" }, true)]), none), { ok: false, why: "Create project Vault" });
  // Nor by the A key or a quick plan.
  assert.equal(Q.approvablePart(ask([setup({ name: "Vault" }, true)])), null);
  assert.equal(Q.quickPlan(ask([setup({ name: "Vault" }, true)])), null);
  assert.ok(Q.approvablePart(ask([plain])));
  // Edited and not sent yet: the row says the member's edits go with it.
  const edited = { edit: { draft: { kind: "project_setup", draft: { setup: { name: "Growth" } } } } };
  assert.equal(R.rowAnswer(ask([plain]), () => edited).own, "Your edits");
});

test("an app newer than its hub never confirms unseen what that hub still makes; an upgraded hub's leftovers hold nothing back", async () => {
  const [A, Rows, Quick] = await loadMany(["asks/askEdits", "asks/rowAnswer", "asks/quick"]);
  const held = [{ folders: ["~/"] }, { gates: [{ name: "deploy", decides: "auto" }] }, { rules: ["Ship daily"] }, { memory: false }, { places: { placement_rule: "Studio" } }, { summary: "Monthly close" }];
  // An older hub, or one not heard from yet: its blocks are shown, and neither a row nor the A key says yes.
  for (const more of held) {
    const part = setup({ name: "Books", ...more });
    assert.equal(A.unseenSections(part), true, JSON.stringify(more));
    assert.deepEqual(Rows.rowAnswer(ask([part]), none), { ok: false, why: "Create project Books" });
    assert.equal(Quick.approvablePart(ask([part])), null);
    assert.equal(Quick.quickPlan(ask([part])), null);
  }
  // Nothing more proposed: as ever, on any hub.
  for (const plain of [{ name: "Books" }, { name: "Books", roles: [], folders: [], places: null, summary: "" }]) assert.equal(A.unseenSections(setup(plain)), false);
  // A hub that makes the team alone: what an ask from before still holds is never made, so it holds nothing back.
  A.readTeamAloneWith(() => true);
  for (const more of held) {
    assert.equal(A.unseenSections(setup({ name: "Books", ...more })), false);
    assert.equal(Rows.rowAnswer(ask([setup({ name: "Books", ...more })]), none).ok, true);
  }
  assert.equal(A.setupTicks(setup({ name: "Vault" }, true)), false, "a sealed side's still waits to be read");
  // Read from the line's welcome, by the name both sides say; the blocks stand beside the editor on every surface.
  assert.match(source("asks/setupPush.ts"), /readTeamAloneWith\(\(\) => status\(\)\?\.features\?\.includes\(TEAM_ALONE_FEATURE\) === true\);/);
  assert.match(source("asks/setupPush.ts"), /TEAM_ALONE_FEATURE = "project_propose_team"/);
  assert.match(asEnglish(readFileSync(resolve(HERE, "../../sync/src/frames.ts"), "utf8")), /PROJECT_PROPOSE_TEAM = "project_propose_team"/);
  assert.match(source("asks/ProposalEditor.tsx"), /return keepsBlocks\(proposalOf\(part\)\) \|\| unseenSections\(part\);/);
});

test("an edited change's row says Your edits; a no never sends the edit", () => {
  const part = setting("rule.add", { text: "Be kind" });
  const held = { edit: { draft: { kind: "rule", text: "Be kinder" } } };
  const r = R.rowAnswer(ask([part]), () => held);
  assert.equal(r.own, "Your edits");
  assert.equal(R.ownWords(true, true, false), "Your edits and comment");
  // Edits to a later part count too: a tick never sends an edit the row does not say.
  const later = { id: "a", required: true, spec: { kind: "approve", action: "Ship it" } };
  assert.equal(R.rowAnswer(ask([later, part]), (p) => (p === "a" ? { picked: ["no"] } : held)).own, "Your edits");
  const no = R.rowAnswer(ask([part]), () => ({ ...held, picked: ["no"] }));
  assert.equal(no.own, "");
});

test("labels and categories: Create project, Project", () => {
  assert.equal(N.primaryLabel(setup({ name: "x" }), "Make it"), "Create project");
  assert.equal(N.primaryLabel(setting("project.create", { name: "x" }), "Make it"), "Create project");
  assert.equal(N.categoryOf({ record_raised: true, parts: [setup({ name: "x" })] }), "Project");
});

// ── Conditions: the app's and the sync package's read a model the same ────────────────────────────────────────

test("when: a model reads as its name, Use default as `default`; parity with @pill/sync", () => {
  const parts = [
    { id: "m", answer: { value: { kind: "model", model: { model: " opus " } } } },
    { id: "d", answer: { value: { kind: "model" } } },
  ];
  const look = (id) => parts.find((p) => p.id === id)?.answer.value ?? null;
  const cases = [
    [{ equals: { part: "m", value: "opus" } }, true],
    [{ equals: { part: "d", value: "default" } }, true],
    [{ non_empty: { part: "m" } }, true],
    [{ non_empty: { part: "d" } }, false],
    [{ answered: { part: "d" } }, true],
    [{ any_of: { part: "m", values: ["sonnet", "opus"] } }, true],
  ];
  for (const [when, want] of cases) {
    assert.equal(W.evalWhen(when, look), want, JSON.stringify(when));
    assert.equal(SW.evalWhen(when, look), want, `sync: ${JSON.stringify(when)}`);
  }
  // The app's copy says the same as the sync package's, word for word where it reads a model.
  const app = source("asks/when.ts");
  const sync = asEnglish(readFileSync(resolve(HERE, "../../sync/src/when.ts"), "utf8"));
  for (const line of ['return v.model === undefined || v.model === null ? "default" : modelName(v);', 'if (v.kind === "model") return (modelName(v) ?? "") !== "";']) {
    assert.ok(app.includes(line), `app: ${line}`);
    assert.ok(sync.includes(line), `sync: ${line}`);
  }
});

// ── Every way an answer goes out sends the edit first ─────────────────────────────────────────────────────────

test("the member's edit goes before the yes: one answer, a batch, a row's tick", () => {
  const card = source("asks/answerSend.ts");
  const at = (s, a, b) => {
    const i = s.indexOf(a);
    const j = s.indexOf(b, i);
    assert.ok(i >= 0 && j > i, `${a} before ${b}`);
  };
  // A yes with an edit held waits for its edit (`flushEdits`), and only then answers (`go`); with none held it goes at once.
  at(card, "export function answerStart(", "if (confirms(value) && heldNow(ask, part).edit) {");
  assert.match(card, /const settle = flushEdits\(ask, \[part\]\)\.then\(\s*\(edited\) => \{\s*if \(!edited\) return go\(\);/, "the yes only once its edit was taken");
  const view = source("asks/AskView.tsx");
  at(view, "const edited = await flushEdits(props.id,", 'send("ask.answer_many"');
  const row = source("asks/sendRow.ts");
  at(row, "const edited = await flushEdits(ask,", 'send("ask.answer_many"');
  // What goes at once never holds an edit a yes would send first (`goesAtOnce`).
  assert.match(row, /if \(h\.edit && confirms\(a\.value as \{ kind\?: unknown \}\)\) return false;/);
  const flush = source("asks/askEditSend.ts");
  // With the revision it was read at: the copy's (expectRev), else the one read fresh from the hub.
  assert.match(flush, /let rev = expectRev\(ask, part\);/);
  assert.match(flush, /send\("ask\.edit", \{ ask, part, patch, \.\.\.rev \}\)/, "with the revision it was read at");
  // Only a yes carries the edit.
  assert.match(flush, /value\?\.kind === "yes" \|\| value\?\.kind === "always"/);
});

test("the editors: locked words, no Node, no mid-dot; a setup is a name, an icon and a team", () => {
  const files = ["asks/ModelPart.tsx", "asks/ProposalEditor.tsx", "asks/ProjectSetupEditor.tsx", "design/asks-interactive.css"].map(source).join("\n");
  assert.doesNotMatch(files, /\u00b7/, "no mid-dot");
  assert.doesNotMatch(files, />[^<]*\bNodes?\b[^<]*</, "never Node in what is drawn");
  assert.doesNotMatch(files, /Needs you/);
  // Nothing orange: no warm accent among the colours the sheet sets (its words may say "orange", never a value).
  assert.doesNotMatch(source("design/asks-interactive.css").replace(/\/\*[\s\S]*?\*\//g, ""), /orange|#f[0-9a-f]{1,2}[0-9a-f]0{1,2}\b|--pd-orange|--u-accent/i, "nothing orange");
  const ps = source("asks/ProjectSetupEditor.tsx");
  // Its icon and name, its team, and nothing else to fill in or take out.
  assert.deepEqual([...new Set([...ps.matchAll(/setField\("(\w+)"/g)].map((m) => m[1]))].sort(), ["icon", "name"]);
  assert.match(ps, /const TEAM = \[\s*\{ key: "hive", name: "Hive",[^\n]*\},\s*\{ key: "workhorse", name: "Workhorse",[^\n]*\},\s*\] as const;/);
  assert.equal((ps.match(/<LineField /g) ?? []).length, 1, "the name alone");
  const code = ps.replace(/\/\*[\s\S]*?\*\/|\/\/.*$/gm, "");
  assert.doesNotMatch(code, /AreaField|What it is for|Take out|summary|\broles\b(?!")|folders|repos|gates|memory|rules|outcomes|first_discussion/);
  assert.match(ps, /<RoleBotAvatar [^>]*size=\{44\}/, "small cut pals, as tall as a name and its help");
  assert.doesNotMatch(ps, /<RoleBotAvatar [^>]*\blive\b/, "never a live stage per role (MAX_STAGES)");
  assert.match(source("design/asks-interactive.css"), /@media \(pointer: coarse\)[\s\S]*min-height: 44px/);
});

test("a sealed side's note is the record's own words", () => {
  assert.equal(E.NEW_PROJECT_IS_OPEN(), "An open project, outside any sealed compartment: every open thread can read its name.");
});

test("a made setup names its project and its setup discussion; an older hub's, the project alone", () => {
  const made = (more) => change({ kind: "project_setup", setup: { name: "Books" }, ...more });
  assert.equal(E.setupMade(setup({ name: "Books" })), null, "nothing made yet");
  assert.deepEqual(E.setupMade(made({ made: "prj_1", setup_thread: "thr_1" })), { project: "prj_1", thread: "thr_1" });
  assert.deepEqual(E.setupMade(made({ made: "prj_1" })), { project: "prj_1", thread: null });
  assert.equal(E.setupMade(setting("project.create", { name: "x" })), null);
});

test("a proposal reads as the record drew it until the member opens it: Edit; a project's setup is its fields at once", () => {
  const pe = source("asks/ProposalEditor.tsx");
  assert.match(pe, /return isProjectSetup\(part\) \|\| !!part\.edited_by_member \|\| !!heldOf\(ask, pid\)\.edit \|\| editorOpened\(ask, pid\);/);
  assert.match(pe, /aria-label=\{`Edit \$\{name\(\)\}`\}/);
  // Every place a part is answered keeps the record's blocks and words until then, with Edit under them.
  for (const f of ["asks/AskCard.tsx", "asks/Questions.tsx"]) {
    const src = source(f);
    assert.match(src, /editsInPlace\(props\.part\) && !editorShown\(/, `${f}: Edit under the proposal`);
    assert.match(src, /blocksBeside\((props\.ask|askId\(\)), props\.part\)/, `${f}: the blocks kept while it reads as drawn`);
  }
  // Put back as proposed, the fields go away too.
  assert.match(source("asks/askEditSend.ts"), /export function resetDraft[\s\S]*?closeEditor\(ask, part\);/);
});

// ── Step 4: a held edit is never let past unsent (P1-1), taken it is let go (P2-4), refused it says why (P2-5) ──────

test("a held edit is never let past unsent: an ask not in the copy is read fresh, else the yes waits", async () => {
  const [H, S] = await loadMany(["asks/held", "asks/askEditSend"], {
    "../sync":
      "const the = () => ({ row: (_k, id) => globalThis.__copy?.[id] ?? null, watchRow: () => () => undefined }); const send = (name, args) => { globalThis.__sent.push([name, args]); return { answer: Promise.resolve(globalThis.__reply ? globalThis.__reply(name, args) : { ok: true, output: {} }) }; };",
    "./askRow": "const fetchAsk = (id, how) => { globalThis.__reads.push([id, how]); return Promise.resolve(globalThis.__fetched?.[id] ?? null); };",
  });
  const ask = "ask-opened-from-a-link";
  const part = setting("rule.add", { text: "Be kind" });
  const draft = { kind: "rule", text: "Be kinder" };
  globalThis.__copy = {};
  globalThis.__sent = [];
  globalThis.__reads = [];
  globalThis.__fetched = {};
  globalThis.__reply = null;
  try {
    // Not in the copy, and the hub's record can't be read: refused, nothing sent, the draft kept.
    H.hold(ask, "p", { edit: { draft } });
    assert.equal(await S.flushEdits(ask, ["p"]), S.EDIT_UNREAD());
    assert.deepEqual(globalThis.__sent, [], "no ask.edit, and so no yes after it");
    assert.deepEqual(globalThis.__reads, [[ask, "fresh"]], "read fresh from the hub");
    assert.deepEqual(H.heldNow(ask, "p").edit, { draft }, "the draft stays");
    assert.equal(H.heldNow(ask, "p").why, S.EDIT_UNREAD());
    // Read from the hub: the edit goes with the revision read there, and taken, the draft is let go.
    globalThis.__fetched = { [ask]: { id: ask, state: "open", rev: 7, parts: [part] } };
    assert.equal(await S.flushEdits(ask, ["p"]), null);
    assert.deepEqual(globalThis.__sent, [["ask.edit", { ask, part: "p", patch: { kind: "change", proposal: { kind: "rule", text: "Be kinder" } }, expect_rev: 7 }]]);
    assert.equal(H.heldNow(ask, "p").edit, undefined, "taken: the hub's proposal is the member's now");
    assert.equal(S.editorOpened(ask, "p"), true, "its fields stay open on the hub's");
    // Refused for a reason the same edit meets again: said in words, never Try again, and the draft kept.
    globalThis.__sent = [];
    globalThis.__copy = { [ask]: { id: ask, state: "open", rev: 8, parts: [part] } };
    globalThis.__reply = () => ({ ok: false, reason: "a rule's text cannot be empty" });
    H.hold(ask, "p", { edit: { draft: { kind: "rule", text: "Be kindest" } } });
    assert.equal(await S.flushEdits(ask, ["p"]), "A rule can't be empty.");
    assert.equal(globalThis.__sent[0][1].expect_rev, 8, "the copy's revision when it holds the ask");
    assert.ok(H.heldNow(ask, "p").edit, "refused: the draft stays");
  } finally {
    delete globalThis.__copy;
    delete globalThis.__reply;
  }
});

test("an edit refused says what to change; only a lost connection says try again", () => {
  assert.equal(E.editRefusalWords("a project's name cannot be empty"), "Name the project.");
  assert.equal(E.editRefusalWords("pick a model: name one"), "Pick a model from the list.");
  assert.equal(E.editRefusalWords("connection lost"), E.EDIT_NOT_SENT());
  for (const r of ["a project's name cannot be empty", "a project's name holds at most 400 characters"]) assert.doesNotMatch(E.editRefusalWords(r), /try again/i, r);
});

test("minors: rule.edit without words is not edited; only a script is a read-only program", () => {
  assert.equal(E.proposalOf(setting("rule.edit", { rule: "rul_1", standing: "on" })), null);
  assert.equal(E.proposalOf(setting("rule.edit", { rule: "rul_1", text: "New words" })).text, "New words");
  const files = E.proposalOf(change({ kind: "routine", routine: { name: "File it", scope: { kind: "workspace" }, does: { kind: "file" } } }));
  assert.equal(files.program, false);
  assert.equal(files.prompt, null);
});

test("a row prints a text answer's first line, cut at 120 characters; the answer goes whole", () => {
  assert.equal(R.rowWords("One line"), "One line");
  assert.equal(R.rowWords("First line\nSecond line"), "First line …");
  const long = "x".repeat(200);
  assert.equal(R.rowWords(long).length, R.ROW_WORDS_MOST);
  assert.ok(R.rowWords(long).endsWith("…"));
  const part = { id: "t", required: true, spec: { kind: "text", question: "Q", multiline: true, initial: "Faster sync.\nAnd more." } };
  const r = R.rowAnswer(ask([part]), none);
  assert.deepEqual(r.says, ["Faster sync. …"]);
  assert.equal(r.parts[0].step.value.text, "Faster sync.\nAnd more.", "sent whole");
});

test("an answered model reads back its model, never Given; the workhorse's limit has a floor of 1", () => {
  assert.equal(E.modelAnswerWords({ kind: "model", model: { model: "claude-opus-5-5", effort: "high" } }), "claude-opus-5-5, high");
  assert.equal(E.modelAnswerWords({ kind: "model" }), "Use default");
  assert.match(source("asks/AskCard.tsx"), /if \(kind === "model"\) return \{ line: modelAnswerWords\(v\) \|\| "Use default", rest: \[\] \};/);
  const stepper = source("kit/AtOnceStepper.tsx");
  assert.match(stepper, /floor\?: 1;/);
  assert.match(stepper, /\(!!props\.floor && \(shown\(\) \?\? 0\) <= props\.floor\)/, "− off at the floor");
  assert.match(source("asks/ProjectSetupEditor.tsx"), /floor=\{x\.usual === null \? undefined : 1\}/, "the workhorse alone");
});

test("the text proposal is gated on Answer in words opened, never on words held (P1-2)", () => {
  const q = source("asks/Questions.tsx");
  assert.match(q, /<Show when=\{k\(\) === "text" && initialOf\(props\.part\) && !h\(\)\.open\}>/);
  assert.match(q, /if \(k\(\) === "text" && initialOf\(props\.part\) && !h\(\)\.open\) return null;/);
  assert.match(q, /const proposalAbove = \(\) => k\(\) === "text" && !!initialOf\(q\(\)\.part\) && !heldOf\(askId\(\), pid\(\)\)\.open;/);
  assert.doesNotMatch(q, /initialOf\([^)]*\) && !st\(\)\.words/, "never on words held");
});

test("Step 4b: a role's or a routine's blocks stay beside its open editor; an unnamed refusal never shows the hub's words", () => {
  const role = E.proposalOf(setting("role.update", { role: "rol_1", model: "m2", may_use: { kind: "all" } }));
  const create = E.proposalOf(setting("role.create", { name: "writer", text: "Notes" }));
  const turn = E.proposalOf(change({ kind: "routine", routine: { name: "Digest", scope: { kind: "workspace" }, does: { kind: "turn", text: "Sum up" } } }));
  const script = E.proposalOf(change({ kind: "routine", routine: { name: "Backup", scope: { kind: "workspace" }, does: { kind: "script" } } }));
  for (const p of [role, create, turn, script]) assert.equal(E.keepsBlocks(p), true, `${p.kind}: its grants, schedule or programs read beside the fields`);
  for (const p of [E.proposalOf(setting("rule.add", { text: "x" })), E.proposalOf(setting("project.create", { name: "Atlas" })), E.proposalOf(setup({ name: "Books" }))]) assert.equal(E.keepsBlocks(p), false, p.kind);
  assert.match(source("asks/ProposalEditor.tsx"), /return keepsBlocks\(proposalOf\(part\)\) \|\| unseenSections\(part\);/);
  assert.equal(E.editRefusalWords("`may_use` names an integration `x` the role cannot reach"), E.EDIT_NOT_TAKEN());
  assert.equal(E.editRefusalWords("bad `field` in ProposalPatch"), E.EDIT_NOT_TAKEN(), "never a command's or a field's names");
});

test("Step 4c: a standing approval is never edited as words; an edit refused for the ask itself says so as an answer's would", () => {
  assert.equal(E.proposalOf(setting("rule.add", { text: "Approve deploys", kind: { kind: "standing", standing: { gate: "deploy" } } })), null);
  assert.equal(E.proposalOf(setting("rule.add", { text: "Be kind", kind: { kind: "way" } })).text, "Be kind");
  assert.equal(E.proposalOf(setting("rule.edit", { rule: "rul_1", text: "x", standing: { gate: "deploy" } })), null);
  for (const r of ["the ask is answered or withdrawn", "that part is answered already: take the answer back first", "this ask is for another member", "this ask is for Hive, in thr_x"]) {
    assert.notEqual(E.editRefusalWords(r), E.EDIT_NOT_TAKEN(), r);
    assert.doesNotMatch(E.editRefusalWords(r), /`|thr_/, r);
  }
  assert.equal(E.editRefusalWords("this ask is for another member"), "This ask is for someone else.");
  assert.doesNotMatch(source("asks/askEditSend.ts"), /if \(fetched\)/, "no read made only to be thrown away");
});

// ── S2 residuals and the compact answer bar (itm_01MA6KNXBHR8H8844HHZ0FP6WR) ─────────────────────────────────────

test("a part answered already is said as any answer's conflict, never the generic not-sent", async () => {
  const F = await load("asks/refusal");
  assert.equal(F.refusalWords("that part is answered already: take the answer back first"), F.ALREADY_ANSWERED());
  assert.equal(F.refusalWords("the ask is already answered"), F.ALREADY_ANSWERED());
  // A draft's two phrasings (`edit_draft`, `answer_draft`).
  assert.equal(F.refusalWords("that draft is answered already: take the answer back first"), F.ALREADY_ANSWERED());
  assert.equal(F.refusalWords("a draft of it is answered already"), F.ALREADY_ANSWERED());
  assert.equal(F.faultKindOf(F.refusalWords("that part is answered already: take the answer back first")), "conflict");
  assert.notEqual(F.refusalWords("that part is answered already"), F.ANSWER_NOT_SENT());
});

test("the comment folds only while it holds nothing: words, a file, a reference or an upload keep it open", async () => {
  const C = await load("asks/commentFold", { "../sync": "const the = () => ({ row: () => null, watchRow: () => () => undefined });" });
  assert.equal(C.commentHeld({}), false);
  assert.equal(C.commentHeld({ note: "" }), false, "opened and emptied: it may fold again");
  assert.equal(C.commentHeld({ note: "   \n" }), false);
  assert.equal(C.commentHeld({ note: "Ship it Friday" }), true);
  assert.equal(C.commentHeld({ noteFiles: [{ id: "att_1", name: "a.png", media_type: "image/png", size: 1 }] }), true);
  assert.equal(C.commentHeld({ noteRefs: [{ kind: "thread", id: "thr_1", title: "T" }] }), true);
  assert.equal(C.commentHeld({ noteUploading: 1 }), true);
  assert.equal(C.commentHeld({ words: "Your answer", picked: ["a"] }), false, "the answer's own words are not the comment");
});

test("the answer bar's comment folds to one icon on the buttons' row under 700px of ask, never the answer's own words", () => {
  const q = source("asks/Questions.tsx");
  // One question's bar: the fold may only take a comment (never Your answer), and only where there is a field.
  assert.match(q, /const fold = commentFold\(\{ ask: askId, part: pid, can: \(\) => hasField\(\) && !wordsField\(\) \}\);/);
  // (Its keys also answer Request changes' "What changes?" prompt, #41004: ask-request-changes.test.mjs.)
  assert.match(q, /<div class="akb-row" data-alone=\{proposalAbove\(\) \? "" : undefined\} data-fold=\{fold\.folded\(\) \? "" : undefined\} onKeyDown=\{promptKey\}>/);
  // Unless Request changes' "What changes?" prompt holds the row (its Cancel and send, #41004).
  assert.match(q, /<div class="acts akb-acts">\s*<Show\s+when=\{!prompting\(\)\}\s+fallback=\{[\s\S]*?\n\s*\}\s*>\s*<CommentIcon fold=\{fold\} field=\{fieldId\(\)\} \/>/, "the icon heads the buttons' row");
  // The icon: named, a toggle that says whether the field is open, pointing at it.
  assert.match(q, /aria-label="Add a comment"\s*title="Add a comment"\s*aria-expanded=\{props\.fold\.open\(\) \? "true" : "false"\}\s*aria-controls=\{props\.field\}/);
  assert.match(q, /<Ic i="i-note" class="ic s" \/>/);
  // Escape folds it back, never while its mic records (the recording's own Escape is first).
  // The answer bar's field hands its keys to Request changes' prompt first (#41004), then folds; the script approval's folds.
  assert.equal((q.match(/onKeyDown=\{\(e\) => \{\s*if \(voice\.on\(\)\) return;\s*props\.onKey\?\.\(e\);\s*props\.fold\?\.escape\(e\);\s*\}\}/g) ?? []).length, 1, "the answer bar's field");
  assert.equal((q.match(/onKeyDown=\{\(e\) => !voice\.on\(\) && props\.fold\?\.escape\(e\)\}/g) ?? []).length, 1, "the script approval's");
  // The script approval's bar folds the same way.
  const v = source("asks/AskView.tsx");
  assert.match(v, /const scriptFold = commentFold\(\{ ask: \(\) => props\.id, part: scriptPid, can: \(\) => !!script\(\) \}\);/);
  assert.match(v, /<div class="akb-row" data-fold=\{scriptFold\.folded\(\) \? "" : undefined\}>/);
  assert.match(v, /<CommentIcon fold=\{scriptFold\} field=\{`akb-\$\{props\.id\}-sf`\} \/>/);
  // Opened from the icon, the caret goes into the field; folded by Escape, the focus goes back to the icon, and only
  // where the icon is on screen.
  const f = source("asks/commentFold.ts");
  assert.match(f, /setOpenedFor\(key\(\)\);\s*flush\(\);\s*area\?\.focus\(\);/);
  assert.match(f, /if \(active\(\)\) return;\s*setOpenedFor\(null\);\s*flush\(\);\s*button\?\.focus\(\);/);
  // P2-1: a mic recording or writing down holds the comment open, the icon not drawn, as words held do.
  assert.match(f, /const active = \(\) => held\(\) \|\| !!mic\(\)\?\.on\(\);\s*const toggles = \(\) => o\.can\(\) && !active\(\);/);
  assert.equal((q.match(/props\.fold\?\.recording\(\(\) => voice\.on\(\)\);\s*onCleanup\(\(\) => props\.fold\?\.recording\(undefined\)\);/g) ?? []).length, 2, "both fields hand their mic over");
  // P2-2: open for one ask's part, and open from the start when drawn again holding something; the chips' focus back
  // never lands on a field folded away.
  assert.match(f, /const key = \(\) => `\$\{o\.ask\(\)\}\\0\$\{o\.part\(\)\}`;/);
  assert.match(f, /createSignal<string \| null>\(untrack\(held\) \? untrack\(key\) : null/);
  assert.match(f, /const open = \(\) => openedFor\(\) === key\(\);/);
  assert.match(f, /back: \(\) => \(folded\(\) && iconShown\(\) \? button : area\),/);
  assert.match(q, /back=\{\(\) => \(fold\.folded\(\) \? fold\.back\(\) : area\)\}/);
  // P2-3: the focus in Your answer never opens the comment.
  assert.match(f, /focused: \(\) => \{\s*if \(o\.can\(\) && !open\(\)\) setOpenedFor\(key\(\)\);/);
  assert.match(f, /if \(e\.key !== "Escape" \|\| e\.defaultPrevented \|\| !toggles\(\) \|\| !iconShown\(\)\) return;/);
  // The container decides: under 700px the folded field is hidden and the icon drawn, a control's height (44px on a finger).
  const css = source("design/asks-focus.css");
  assert.match(css, /\.bd \.akb-acts>\.akb-cm\{display:none\}/);
  assert.match(css, /@container akask \(max-width:699\.98px\)\{\s*\.bd \.akb-row\[data-fold\]>\.akf-w\{display:none\}/);
  assert.match(css, /\.bd \.akb-acts>\.akb-cm\{display:grid;[^}]*width:var\(--u-tap\);height:var\(--u-tap\)/);
  assert.match(css, /@media \(pointer:coarse\)\{\s*\.bd \.akb-acts>\.akb-cm\{min-width:44px;min-height:44px\}/);
  // Folded, a trailing link wraps its own words before the row wraps: the phone's Create project bar stays one line.
  assert.match(css, /\.bd \.akb-row\[data-fold\]>\.akb-acts>\.lk\{flex:1 1 0;min-width:min-content;max-width:max-content;white-space:normal/);
});

test("an open proposal editor reads before the blocks its fields don't edit, on the card as on Inbox's page", () => {
  const q = source("asks/Questions.tsx");
  assert.ok(q.indexOf("<PartLead ask={props.ask} part={props.part} id={props.id}") < q.indexOf("<Show when={!card() && blocksBeside(askId(), props.part)}>"), "Inbox: editor, then blocks");
  const card = source("asks/AskCard.tsx");
  assert.match(card, /<Show when=\{!card\(\) && props\.native && blocksBeside\(props\.ask, props\.part\) && !editorShown\(props\.ask, props\.part\)\}>/);
  const editor = card.indexOf("<Match when={editorShown(props.ask, props.part)}>");
  const after = card.indexOf("<Show when={!card() && props.native && editorShown(props.ask, props.part) && blocksBeside(props.ask, props.part)}>");
  assert.ok(editor > 0 && after > editor, "card: the blocks beside an open editor come after it");
  // A proposed rule's or role's own card keeps the same order: its fields, then what they don't edit.
  const own = source("asks/ProposalCard.tsx");
  assert.ok(own.indexOf("<RoleFields ") > 0 && own.lastIndexOf("<List />") > own.indexOf("<RoleFields "), "the card: fields, then its grants and why");
});

test("the comment's last chip removed, the focus goes back to the field: never to a Remove the strip took away with it", () => {
  assert.match(source("asks/NoteAttach.tsx"), /const acts = \(\) => Array\.from\(root\?\.querySelectorAll<HTMLElement>\("\.akfu-x"\) \?\? \[\]\)\.filter\(\(b\) => b\.isConnected\);/);
});

// ── The yes goes on into the project's Project setup discussion (`setupPush.ts`) ─────────────────────────────────

/** `setupPush.ts` over a place, a copy and a hub's record that are the test's to move. */
const pushWorld = async () => {
  const w = (globalThis.__push = { hash: "#/inbox", screen: { kind: "needs" }, went: [], queue: false, exits: 0, ask: null, rows: {}, reads: 0, watching: [], beside: null });
  const P = await load("asks/setupPush", {
    "../route":
      'const w = () => globalThis.__push; const hashOf = (p) => p.hash ?? JSON.stringify(p); const place = () => ({ hash: w().hash, screen: w().screen }); const go = (to, opts) => w().went.push([to, opts]);',
    "../shell/splitPane": "const splitShown = () => !!globalThis.__push.beside; const shownSecondary = () => (globalThis.__push.beside ? { id: globalThis.__push.beside, project: null } : null);",
    "../sync":
      "const status = () => ({ features: [] }), the = () => ({ row: (kind, id) => globalThis.__push.rows[kind]?.[id] ?? null, watchRow: (kind, id, fn) => { const tell = () => fn(globalThis.__push.rows[kind]?.[id] ?? null); globalThis.__push.watching.push(tell); tell(); return () => {}; } });",
    "./askRow": "const fetchAsk = async () => { globalThis.__push.reads++; await globalThis.__push.wait; return globalThis.__push.ask; };",
    "./reviewQueue": "const isReviewQueueActive = () => globalThis.__push.queue; const exitReviewQueue = () => { globalThis.__push.queue = false; globalThis.__push.exits++; };",
  });
  return { w, P };
};
const YES = [{ part: "p", value: { kind: "yes" } }];
const madeAsk = (more) => ({ id: "ask_1", state: "answered", parts: [change({ kind: "project_setup", setup: { name: "Books" }, ...more })] });
const BOOKS = { project: { prj_1: { id: "prj_1", setup_thread: "thr_1" } }, thread: { thr_1: { id: "thr_1" } } };
const SETUP_THREAD = { project: "prj_1", screen: { kind: "thread", id: "thr_1" } };

test("a yes to a proposed project lands in its setup discussion, wherever it was pressed", async () => {
  const { w, P } = await pushWorld();
  w.ask = madeAsk({ made: "prj_1", setup_thread: "thr_1" });
  w.rows = BOOKS;
  // The Inbox's list, or a thread's card: a jump.
  assert.equal(await P.armSetup(ask([setup({ name: "Books" })]), YES).land(), true, "it went");
  assert.deepEqual(w.went, [[SETUP_THREAD, { via: "jump" }]]);
  // The ask's own page: written over it, so Back goes where the ask was opened from. A Review queue ends there.
  w.went = [];
  w.screen = { kind: "needs", ask: "ask_1" };
  w.queue = true;
  const own = P.armSetup(ask([setup({ name: "Books" })]), YES);
  P.otherAnswer("ask_1"); // Its own yes going out is no other answer.
  await own.land();
  assert.deepEqual(w.went, [[SETUP_THREAD, { replace: true }]]);
  assert.deepEqual([w.queue, w.exits], [false, 1]);
});

test("an older hub: the project's own setup discussion, else the project", async () => {
  const { w, P } = await pushWorld();
  w.ask = madeAsk({ made: "prj_1" });
  w.rows = BOOKS;
  await P.armSetup(ask([setup({ name: "Books" })]), YES).land();
  assert.deepEqual(w.went[0][0], SETUP_THREAD, "the project's row names it");
  w.rows = { project: { prj_1: { id: "prj_1" } } };
  await P.armSetup(ask([setup({ name: "Books" })]), YES).land();
  assert.deepEqual(w.went[1][0], { project: "prj_1", screen: { kind: "none" } });
});

test("the member is never yanked: moved on, answered another ask, or waited too long", async () => {
  const { w, P } = await pushWorld();
  w.ask = madeAsk({ made: "prj_1", setup_thread: "thr_1" });
  w.rows = BOOKS;
  const arm = () => P.armSetup(ask([setup({ name: "Books" })]), YES);
  // Gone to another screen while the hub was asked.
  let release;
  w.wait = new Promise((r) => (release = r));
  let push = arm().land();
  w.hash = "#/p/prj_9/t/thr_9";
  release();
  await push;
  w.wait = null;
  // Another ask answered since: a row ticked, or a no.
  push = arm();
  P.otherAnswer();
  await push.land();
  push = arm();
  P.otherAnswer("ask_2");
  await push.land();
  push = arm();
  assert.equal(P.armSetup(ask([setting("rule.add", { text: "x" })]), YES), null);
  await push.land();
  // The line down past the wait.
  const now = Date.now;
  push = arm();
  Date.now = () => now() + P.PUSH_MS + 1;
  try {
    await push.land();
  } finally {
    Date.now = now;
  }
  assert.deepEqual(w.went, []);
  // Made nothing the ask names (undone meanwhile): the screen stays.
  w.ask = madeAsk({});
  assert.equal(await arm().land(), false, "said, so the caller moves the screen");
  w.ask = null;
  assert.equal(await arm().land(), false);
  assert.deepEqual(w.went, []);
  // A read that never ends is given up on at the wait's end, never waited on for good.
  w.wait = new Promise(() => {});
  push = arm();
  const real = globalThis.setTimeout;
  globalThis.setTimeout = (fn, ms) => real(fn, Math.min(ms, 5));
  try {
    assert.equal(await push.land(), false);
  } finally {
    globalThis.setTimeout = real;
  }
});

test("pressed in the second pane, which the address never names: closed or on another thread, the member is not yanked", async () => {
  const { w, P } = await pushWorld();
  w.ask = madeAsk({ made: "prj_1", setup_thread: "thr_1" });
  w.rows = BOOKS;
  const asked = { ...ask([setup({ name: "Books" })]), thread: "thr_7" };
  // The pane as pressed, then as it is while the hub is asked.
  const press = async (row, from, to) => {
    w.went = [];
    w.beside = from;
    let release;
    w.wait = new Promise((r) => (release = r));
    const landed = P.armSetup(row, YES).land();
    w.beside = to;
    release();
    return [await landed, w.went.length];
  };
  assert.deepEqual(await press(asked, "thr_7", null), [false, 0], "closed");
  assert.deepEqual(await press(asked, "thr_7", "thr_8"), [false, 0], "another thread there");
  assert.deepEqual(await press(asked, "thr_7", "thr_7"), [true, 1], "still open");
  // A card that holds its part alone: its thread is read from this copy.
  w.rows = { ...BOOKS, ask: { [asked.id]: asked } };
  assert.deepEqual(await press(ask([setup({ name: "Books" })]), "thr_7", null), [false, 0], "closed, by the copy's row");
  // Pressed anywhere else, the second pane is not where the member was.
  assert.deepEqual(await press(asked, "thr_8", null), [true, 1], "another thread's pane closed");
});

test("the push waits for this copy to hold the project and its discussion", async () => {
  const { w, P } = await pushWorld();
  w.ask = madeAsk({ made: "prj_1", setup_thread: "thr_1" });
  const landed = P.armSetup(ask([setup({ name: "Books" })]), YES).land();
  await new Promise((r) => setTimeout(r, 20));
  assert.deepEqual(w.went, [], "not before it is there to show");
  w.rows = BOOKS;
  for (const tell of w.watching) tell();
  await landed;
  assert.deepEqual(w.went, [[SETUP_THREAD, { via: "jump" }]]);
});

test("only a yes that makes a project now is pushed: never a no, nor one that waits for the ask's other parts", async () => {
  const { P } = await pushWorld();
  const part = setup({ name: "Books" });
  const other = { ...setting("rule.add", { text: "x" }), id: "q" };
  assert.equal(P.setupYes(ask([part]), YES), "p");
  assert.equal(P.setupYes(ask([part]), [{ part: "p", value: { kind: "no" } }]), null);
  assert.equal(P.setupYes(ask([other]), [{ part: "q", value: { kind: "yes" } }]), null);
  assert.equal(P.setupYes(ask([part, other]), YES), null, "a required part still open");
  assert.equal(P.setupYes(ask([part, { ...other, required: false }]), YES), "p");
  assert.equal(P.setupYes(ask([part, other]), [...YES, { part: "q", value: { kind: "yes" } }]), "p");
  assert.equal(P.setupYes(undefined, YES), null);
});

test("every surface that says yes arms the push before it sends, and lands once the hub took it", () => {
  const card = source("asks/AskCard.tsx");
  // The thread's card.
  assert.match(card, /const push = armSetup\(askNow\(\), \[\{ part: id\(\), value \}\]\);\s*const \[ask, part\] = \[props\.ask, id\(\)\];\s*const first = await props\.ensureActive\?\.\(value as Value\);\s*if \(first\) hold\(ask, part, \{ why: first \}\);\s*let refused = first \?\? null;\s*if \(!refused\) \{\s*const going = answered\(ask, part, value\);\s*props\.onSent\?\.\(value as Value, going\);\s*refused = await going;\s*\}\s*setBusy\(false\);\s*if \(!refused\) void push\?\.land\(\);/);
  const view = source("asks/AskView.tsx");
  assert.equal((view.match(/const push = armSetup\(/g) ?? []).length, 2, "one question by its verdict, and every other way");
  assert.match(view, /if \(s\.ok\) return void landIn\(push, rqSessionId\);/, "sent at once: once it settles");
  // Nowhere to go: the Quick review moves on, counted once already (`null`), never stranded on an ask that is done.
  assert.match(view, /if \(!push \|\| \(await push\.land\(\)\) \|\| !onThisAsk\(\)\) return;[\s\S]{0,200}rqAdvanced = false;\s*(?:\/\/[^\n]*\s*)?rqMoveOn\(null, undefined, "answered"\);/);
  assert.equal((view.match(/\bafter\([\s\S]{0,260}?rqSessionId,? ?\n? *push,?\s*\)/g) ?? []).length, 6, "every way the answer goes waits here for it");
  // Every answer to another ask, in words, by option or by file, goes out by here.
  assert.match(source("asks/answerSend.ts"), /export function answerStart\([\s\S]{0,700}?\n  if \(!opts\?\.behind\) otherAnswer\(ask\);[\s\S]{0,300}?if \(noteGoing\(heldNow\(ask, part\)\)\) \{/);
  const list = source("asks/answerRows.ts");
  assert.match(list, /const only = plans\.length === 1/);
  assert.match(list, /if \(!only\) otherAnswer\(\);/, "several rows never move the list");
  assert.match(list, /if \(at < 0\) return void \(results\[0\]!\.ok && push\?\.land\(\)\);/);
});

test("an answered setup says Open Project setup, a pill link into its discussion", () => {
  const card = source("asks/AskCard.tsx");
  assert.match(card, /<a class="btn pri" href=\{hashOf\(setupPlace\(m\(\)\)\)\}>\s*\{m\(\)\.thread \? "Open Project setup" : "Open project"\}/);
  // In the decision every surface draws: the card and the ask's page.
  assert.match(card.slice(card.indexOf("export function Decided(")), /<OpenSetup part=\{props\.part\} \/>/);
  assert.match(source("asks/AskView.tsx"), /<Decided part=\{props\.part\}/);
});
