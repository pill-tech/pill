// How the composer reads tags from the words, with no page: the longest name first, in any case the member types it,
// after what ui-sdk's @ list opens after, and where each tag stands, which the field draws a capsule under.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";

// `../ui` draws (it holds JSX and pictures): its two words helpers stand in for it here. Which harnesses run a
// model (`./modelHarnesses`) is not read by the words; model-harnesses.test.mjs has it.
const HERE = dirname(fileURLToPath(import.meta.url));
const source = readFileSync(resolve(HERE, "../src/thread/mentions.ts"), "utf8")
  .replace(
    /import \{ cap, str \} from "\.\.\/ui";/,
    'const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v)); const cap = (n) => (n ? n.charAt(0).toUpperCase() + n.slice(1) : n);',
  )
  .replace(/import \{ couldRun, harnessLabel \} from "\.\/modelHarnesses";/, "const couldRun = () => []; const harnessLabel = (h) => h;");
assert.ok(!source.includes('from "../ui"'), "the ui import is stood in for");
assert.ok(!source.includes('from "./modelHarnesses"'), "the harnesses import is stood in for");
const js = ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
const out = join(mkdtempSync(join(tmpdir(), "pill-mention-words-")), "mentions.mjs");
writeFileSync(out, js);
const { mentionsIn, tagPlaces, piecesOf, unshown, prunePicks } = await import(pathToFileURL(out).href);

const model = (name, harness = "codex") => ({ key: `model:${harness}\u0001${name}`, label: name, mention: { kind: "model", model: name, harness }, hint: harness, harness, hue: 0, group: harness });
const role = (id, name) => ({ key: `role:${id}`, label: name, mention: { kind: "role", role: id, name }, hint: "", harness: null, hue: 1, group: "" });
const gpt = model("GPT-6");
const sol = model("GPT-6 Sol");

/** The words under each capsule the field draws. */
const drawn = (text, all, picked) => tagPlaces(text, all, picked).map((p) => text.slice(p.start, p.end));

test("@GPT-6 and @GPT-6 Sol are each drawn as their own", () => {
  const text = "Compare @GPT-6 and @GPT-6 Sol drafts";
  assert.deepEqual(tagPlaces(text, [gpt, sol]), [{ start: 8, end: 14 }, { start: 19, end: 29 }]);
  assert.deepEqual(drawn("Ask @GPT-6 Sol", [gpt, sol]), ["@GPT-6 Sol"], "never the start of the longer one");
  assert.deepEqual(mentionsIn(text, [gpt, sol]).map((t) => t.label), ["GPT-6", "GPT-6 Sol"]);
});

test("a tag is drawn at every place it stands, and is sent once", () => {
  const review = role("rol_1", "Review");
  assert.deepEqual(drawn("@Review first, then @review again", [review]), ["@Review", "@review"]);
  assert.equal(mentionsIn("@Review first, then @review again", [review]).length, 1);
  for (const none of ["", "no tag here", "me@Review.example", "@Reviewer"]) assert.deepEqual(tagPlaces(none, [review]), [], none);
});

test("a tag typed in any case is the tag, under its own name", () => {
  const review = role("rol_1", "Review");
  const found = mentionsIn("have @review and @GPT-6 SOL look", [review, gpt, sol]);
  assert.deepEqual(
    found.map((t) => [t.label, t.at]),
    [
      ["Review", 5],
      ["GPT-6 Sol", 17],
    ],
  );
  assert.deepEqual(drawn("have @REVIEW look", [review]), ["@REVIEW"]);
  assert.deepEqual(unshown("have @review look", [{ kind: "role", role: "rol_1", name: "Review" }]), []);
  assert.deepEqual(
    piecesOf("ask @review", [{ kind: "role", role: "rol_1", name: "Review" }]).map((p) => p.text ?? `@${p.tag}`),
    ["ask ", "@Review"],
  );
});

test("a tag opens where ui-sdk's list opens: after a space or ( [ { ' \"", () => {
  const review = role("rol_1", "Review");
  for (const before of [" ", "(", "[", "{", '"', "'", "\n"]) assert.equal(mentionsIn(`x${before}@Review`, [review]).length, 1, JSON.stringify(before));
  for (const before of ["a", "“", "-", ".", "@"]) assert.equal(mentionsIn(`x${before}@Review`, [review]).length, 0, JSON.stringify(before));
  // Nor run on into a word.
  assert.equal(mentionsIn("@Reviewer", [review]).length, 0);
});

test("the projects a thread may tag: open work tags open projects, sealed work its own compartment's, never an archived one", async () => {
  const { projectCandidates, shownOf } = await import(pathToFileURL(out).href);
  const compartments = [
    { id: "cmp_vault", sealed: true },
    { id: "cmp_open", sealed: false },
  ];
  const projects = [
    { id: "prj_site", name: "Website", state: "active", icon: { kind: "glyph", glyph: "anchor" } },
    { id: "prj_paused", name: "Launch", state: "paused" },
    { id: "prj_stopped", name: "Hiring", state: "stopped" },
    { id: "prj_old", name: "Old", state: "archived" },
    { id: "prj_grouped", name: "Grouped", state: "active", compartment: "cmp_open" },
    { id: "prj_a", name: "Client A", state: "active", compartment: "cmp_vault" },
    { id: "prj_b", name: "Client B", state: "active", compartment: "cmp_vault" },
  ];
  const home = projectCandidates(projects, compartments, null);
  assert.deepEqual(
    home.map((c) => [c.label, c.hint]),
    [
      ["Website", ""],
      ["Launch", "Paused"],
      ["Hiring", "Stopped"],
      ["Grouped", ""],
    ],
  );
  const site = home[0];
  assert.equal(site.key, "project:prj_site");
  assert.equal(site.group, "Projects");
  assert.deepEqual(site.mention, { kind: "project", project: "prj_site", name: "Website" });
  assert.deepEqual(site.icon, { kind: "glyph", glyph: "anchor" });
  // An open project's thread sees what Home sees, itself included.
  assert.deepEqual(projectCandidates(projects, compartments, "prj_site").map((c) => c.label), home.map((c) => c.label));
  // Sealed work sees its own compartment's alone.
  assert.deepEqual(projectCandidates(projects, compartments, "prj_a").map((c) => c.label), ["Client A", "Client B"]);
  // A compartment not read yet hides its project (a sealed one never flashes into open work), and from a thread of
  // such a project, nothing is offered until it is read.
  const unread = [...projects, { id: "prj_new", name: "New", state: "active", compartment: "cmp_unread" }];
  assert.ok(!projectCandidates(unread, compartments, null).some((c) => c.label === "New"));
  assert.deepEqual(projectCandidates(unread, compartments, "prj_new"), []);
  assert.ok(!projectCandidates(projects, [], null).some((c) => c.label === "Client A"), "with no compartment read, no sealed one");
  // Its name as the project keeps it, never capitalized as a role's is.
  assert.equal(projectCandidates([{ id: "prj_x", name: "pill.dev", state: "active" }], [], null)[0].label, "pill.dev");
  assert.equal(shownOf({ kind: "project", project: "prj_x", name: "pill.dev" }), "pill.dev");
});

test("a project and a role of one name are one tag in the words, the one picked from the list", async () => {
  const { projectCandidates } = await import(pathToFileURL(out).href);
  const review = role("rol_1", "Website");
  const [site] = projectCandidates([{ id: "prj_site", name: "Website", state: "active" }], [], null);
  assert.equal(mentionsIn("ask @Website", [review, site])[0].mention.kind, "role", "the first listed, unpicked");
  const picked = mentionsIn("ask @website", [review, site], ["project:prj_site"]);
  assert.equal(picked.length, 1);
  assert.deepEqual(picked[0].mention, { kind: "project", project: "prj_site", name: "Website" });
  assert.equal(picked[0].label, "Website");
  const sent = [{ kind: "project", project: "prj_site", name: "Website" }];
  assert.deepEqual(piecesOf("ask @Website now", sent).map((p) => p.text ?? `@${p.tag}`), ["ask ", "@Website", " now"]);
  assert.deepEqual(unshown("ask it", sent), sent);
});

const project = (id, name) => ({ key: `project:${id}`, label: name, mention: { kind: "project", project: id, name }, hint: "", harness: null, hue: 2, group: "Projects" });

test("a tag picked from the list is never taken over by a longer name typed after it", () => {
  const security = role("rol_sec", "Security");
  const report = project("prj_report", "Security report");
  const all = [security, report];
  const text = "@Security report on the login flow";
  // Picked: the role stands, and the words after it stay words.
  const picked = mentionsIn(text, all, [security.key]);
  assert.deepEqual(
    picked.map((t) => [t.key, t.at, t.label]),
    [[security.key, 0, "Security"]],
  );
  // Unpicked, or both picked: the longest name first, as before.
  assert.deepEqual(mentionsIn(text, all).map((t) => t.key), [report.key]);
  assert.deepEqual(mentionsIn(text, all, [security.key, report.key]).map((t) => t.key), [report.key]);
  assert.deepEqual(mentionsIn(text, all, [report.key]).map((t) => t.key), [report.key]);
  // In any case the member types it.
  assert.deepEqual(mentionsIn("@security REPORT now", all, [security.key]).map((t) => t.label), ["Security"]);
});

test("a picked @GPT-6 keeps to where it stands alone, so @GPT-6 Sol typed beside it is its own tag", () => {
  const text = "Compare @GPT-6 and @GPT-6 Sol drafts";
  for (const picks of [[], [gpt.key], [sol.key], [gpt.key, sol.key]]) {
    assert.deepEqual(
      mentionsIn(text, [gpt, sol], picks).map((t) => [t.label, t.at]),
      [
        ["GPT-6", 8],
        ["GPT-6 Sol", 19],
      ],
      JSON.stringify(picks),
    );
  }
  // Either order in the words.
  assert.deepEqual(mentionsIn("@GPT-6 Sol then @GPT-6", [gpt, sol], [gpt.key]).map((t) => [t.label, t.at]), [
    ["GPT-6 Sol", 0],
    ["GPT-6", 16],
  ]);
  // Standing only as the start of @GPT-6 Sol, the picked one is the tag; unpicked, @GPT-6 Sol is.
  assert.deepEqual(mentionsIn("Ask @GPT-6 Sol", [gpt, sol], [gpt.key]).map((t) => t.label), ["GPT-6"]);
  assert.deepEqual(mentionsIn("Ask @GPT-6 Sol", [gpt, sol]).map((t) => t.label), ["GPT-6 Sol"]);
  assert.deepEqual(mentionsIn("Ask @GPT-6 Sol", [gpt, sol], [gpt.key, sol.key]).map((t) => t.label), ["GPT-6 Sol"]);
});

test("the capsule is under the tag that is sent: the one picked, and nothing after it", () => {
  const security = role("rol_sec", "Security");
  const report = project("prj_report", "Security report");
  const all = [security, report];
  const text = "@Security report on login";
  assert.deepEqual(drawn(text, all, [security.key]), ["@Security"], "picked: the words after it stay words");
  assert.deepEqual(drawn(text, all), ["@Security report"]);
  assert.deepEqual(drawn(text, all, [security.key, report.key]), ["@Security report"]);
  assert.deepEqual(drawn("Compare @GPT-6 and @GPT-6 Sol drafts", [gpt, sol], [gpt.key]), ["@GPT-6", "@GPT-6 Sol"]);
  assert.deepEqual(drawn("Ask @GPT-6 Sol", [gpt, sol], [gpt.key]), ["@GPT-6"]);
  // Where it stands is where `mentionsIn` reads it.
  for (const picks of [[], [security.key], [report.key]]) assert.equal(tagPlaces(text, all, picks)[0].start, mentionsIn(text, all, picks)[0].at);
});

test("a pick whose tag is edited or deleted away goes; one still there, or not yet known, stays", () => {
  const security = role("rol_sec", "Security");
  const report = project("prj_report", "Security report");
  const all = [security, report];
  // Picked and still there, words typed after it (and in another case): kept.
  assert.deepEqual(prunePicks("@Security ", all, [security.key]), [security.key]);
  assert.deepEqual(prunePicks("@Security report on login", all, [security.key]), [security.key]);
  assert.deepEqual(prunePicks("ask @security now", all, [security.key]), [security.key]);
  // Backspaced into, or deleted: gone. Only the start of a longer word is not the tag either.
  assert.deepEqual(prunePicks("@Securit", all, [security.key]), []);
  assert.deepEqual(prunePicks("", all, [security.key]), []);
  assert.deepEqual(prunePicks("@Securityreport", all, [security.key]), []);
  // Each pick on its own: the one deleted goes, the one left stays, in order.
  assert.deepEqual(prunePicks("@Security report and @GPT-6", [...all, gpt], [gpt.key, security.key, report.key]), [gpt.key, security.key, report.key]);
  assert.deepEqual(prunePicks("@Security report", [...all, gpt], [gpt.key, security.key]), [security.key]);
  // A key no candidate has yet (a draft brought back before they load) is kept.
  assert.deepEqual(prunePicks("", all, ["role:rol_later"]), ["role:rol_later"]);
  assert.deepEqual(prunePicks("@Securit", all, ["role:rol_later", security.key]), ["role:rol_later"]);
  // Nothing picked: nothing to keep.
  assert.deepEqual(prunePicks("@Security", all, []), []);
});

test("a picked @Security backspaced away, then @Security report typed by hand, tags the project", () => {
  const security = role("rol_sec", "Security");
  const report = project("prj_report", "Security report");
  const all = [security, report];
  // Picked from the list: the words read the role.
  let picks = [security.key];
  assert.deepEqual(mentionsIn("@Security ", all, picks).map((t) => t.key), [security.key]);
  // Backspaced into: the pick goes with it.
  picks = prunePicks("@Securit", all, picks);
  assert.deepEqual(picks, []);
  // Typed by hand: the longest name first, the project.
  const text = "@Security report on the login flow";
  picks = prunePicks(text, all, picks);
  assert.deepEqual(mentionsIn(text, all, picks).map((t) => [t.key, t.label]), [[report.key, "Security report"]]);
  // Kept (never backspaced), the pick would still hold the role: as before.
  assert.deepEqual(mentionsIn(text, all, prunePicks(text, all, [security.key])).map((t) => t.key), [security.key]);
});
