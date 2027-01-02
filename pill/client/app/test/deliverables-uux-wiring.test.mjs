// DL-2C (board #12872): the Deliverable Surface wired into the Unified UX. The pure parts are compiled and run (the bar
// and its words, the locked glossary, a stale proposal, a delivered pin, queued replies, Find in file, the R-5 save
// before the surface closes, the one side region, the ask's pin and Notice Focus, the routes);
// the surface itself is rendered on the server through the app's own Vite and Solid (its named regions, the S4 seam,
// Ask again); the wiring that needs a page is read from its source (no popup shows a file, a name is only text, a link
// to a file goes to Files).

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const read = (f) => asEnglish(readFileSync(resolve(SRC, f), "utf8"), { tr: "" });
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "").replace(/\{\/\*[\s\S]*?\*\/\}/g, "");

const [types, surface, notes, find, pins, side, links] = await loadMany([
  "deliverables/types",
  "deliverables/surfaceModel",
  "deliverables/notes/notesModel",
  "deliverables/findInFile",
  "asks/askPin",
  "thread/sidePanel",
  "files/fileLinks",
]);

const ME = { kind: "member", member: "mem_owner" };
const AGENT = { kind: "thread", thread: "thr_agent" };
const OTHER = { kind: "member", member: "mem_other" };

const deliverable = (over = {}) => ({
  id: "del_1",
  project: "prj_1",
  scope: "work",
  thread: "thr_agent",
  name: "Q3 model.xlsx",
  media_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
  source: { kind: "node", node: "nod_1", path: "/work/Q3 model.xlsx" },
  head_revision: "rev_3",
  revision_count: 3,
  archived: false,
  created_at: 1,
  updated_at: 2,
  created_by: ME,
  rev: 10,
  created_rev: 1,
  ...over,
});
const revision = (over = {}) => ({
  id: "rev_3",
  deliverable: "del_1",
  seq: 3,
  parents: ["rev_2"],
  state: "committed",
  content_ref: { kind: "attachment", attachment: "att_1" },
  sha256: "a".repeat(64),
  byte_size: 4096,
  actor: ME,
  summary: "Updated Q3 numbers",
  created_at: 3,
  rev: 11,
  created_rev: 11,
  ...over,
});
let seq = 0;
const note = (over = {}) => ({
  id: `dnt_${++seq}`,
  deliverable: "del_1",
  revision: "rev_3",
  selector: { kind: "cells", sheet_name: "Q3", range: "B2" },
  body: "Check this",
  author: ME,
  status: "open",
  batch_state: "sent",
  remap_state: "exact",
  created_at: seq,
  updated_at: seq,
  rev: seq,
  created_rev: seq,
  ...over,
});

/** Every source file under a folder, recursively. */
function sources(dir) {
  const out = [];
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) out.push(...sources(p));
    else if (/\.(tsx?|css)$/.test(name)) out.push(p);
  }
  return out;
}

// ------------------------------------------------------------------------------------------- the layout rule (3.1)

describe("named regions: no dead bands", () => {
  test("every region is placed by name, never by its order among its siblings", () => {
    const css = read("deliverables/deliverables.css");
    assert.match(css, /grid-template-areas:"bar" "row" "banner" "body" "nav" "foot"/);
    for (const [cls, area] of [["dlv-bar", "bar"], ["dlv-row", "row"], ["dlv-banner-stack", "banner"], ["dlv-body", "body"], ["dlv-nav", "nav"], ["dlv-foot", "foot"]]) {
      assert.match(css, new RegExp(`\\.dlv>\\.${cls}\\{grid-area:${area}[;}]`), cls);
    }
    // A card is the file alone: one track, one area.
    assert.match(css, /\.dlv\[data-placement=inline\]\{grid-template-rows:minmax\(0,1fr\);grid-template-areas:"body"/);
    // The legacy rule (tracks taken in child order) is gone.
    assert.doesNotMatch(css, /grid-template-rows:auto auto minmax\(0,1fr\) auto auto[;}]/);
    assert.deepEqual([...surface.SURFACE_REGIONS], ["bar", "row", "banner", "body", "nav", "foot"]);
    assert.deepEqual([...surface.regionsOf("inline")], ["body"]);
  });

  test("both stylesheets stand on the Unified UX tokens; the #10713 carry-overs are in", () => {
    for (const f of ["deliverables/deliverables.css", "deliverables/adapters/adapters.css"]) {
      const css = read(f);
      assert.doesNotMatch(css, /var\(--(text|text-2|line|panel|ground|control|step|t-ui|t-title)\b(?!-)/, `${f}: only --u-* tokens`);
    }
    const adapters = read("deliverables/adapters/adapters.css");
    assert.match(adapters, /\.dla-pin\[hidden\]\{display:none\}/);
    assert.match(adapters, /\.dla \[role="slider"\]:focus-visible/);
  });

  test("#19703: a video's player stands on the Unified UX tokens, and every host gives its stage a height", () => {
    const adapters = read("deliverables/adapters/adapters.css");
    const skin = adapters.match(/\.dla-vjs-skin\{[^}]*\}/)?.[0] ?? "";
    for (const [prop, token] of [["--media-accent-color", "--u-paper"], ["--media-accent-text-color", "--u-ink"], ["--media-font-family", "--u-sans"], ["--media-focus-ring-color", "--u-paper"]]) {
      assert.match(skin, new RegExp(`${prop}:var\\(${token}\\)`), prop);
    }
    assert.match(skin, /--media-border-radius:8px/);
    // The canvas is its area's height wherever the file is not a card's crop; Notice Focus gives its pin a height.
    assert.match(read("deliverables/deliverables.css"), /\.dlv:not\(\[data-placement=inline\]\) \.dlv-side>\.dlv-canvas\{height:100%\}/);
    assert.match(read("asks/ask-view.css"), /\.akp-file\{[^}]*height:clamp\(360px,58vh,560px\)/);
    // The review row holds only the notes' chips (`#19158`: no In, Out, Clear or Note buttons); a video draws no
    // hand-rolled playback words.
    const media = code(read("deliverables/adapters/MediaAdapter.tsx"));
    const video = media.slice(media.indexOf("function VideoView("));
    for (const w of ['label="In"', 'label="Out"', 'label="Clear"', '"Note range"', "`Note at "]) assert.equal(video.includes(w), false, w);
    for (const w of ['label="−5s"', "Frame {", 'aria-label="Playback"']) assert.equal(video.includes(w), false, w);
  });

  test("the DL-2B2 contract is imported, never copied", () => {
    const src = read("deliverables/contractCompat.ts");
    assert.match(src, /from "\.\/adapters\/types"/);
    assert.doesNotMatch(src, /^\s*(interface|type) B2/m);
  });
});

// --------------------------------------------------------------------------------------- the locked glossary (16.2)

describe("the locked glossary", () => {
  test("placements: Side Panel, Expanded and Expand, Full screen", () => {
    assert.equal(surface.PLACEMENT_WORDS.panel, "Side Panel");
    assert.equal(surface.PLACEMENT_WORDS.fullpage, "Expanded");
    assert.equal(surface.PLACEMENT_WORDS.mobile, "Full screen");
    assert.equal(surface.PLACEMENT_ACTIONS.fullpage, "Expand");
    assert.equal(surface.PLACEMENT_ACTIONS.panel, "Show beside the thread");
  });

  test("a note whose place is not in the revision in view: Not in this rev (Round 5, #11519)", () => {
    assert.equal(types.NOTE_BADGE_WORDS.unresolved, "Not in this rev");
    assert.equal(types.noteAnchorBadge({ status: "open", remap_state: "orphaned" }), "unresolved");
    assert.equal(types.noteAnchorBadge({ status: "open", remap_state: "ambiguous" }), "unresolved");
  });

  test("no retired word is shown on a touched surface", () => {
    const touched = [
      ...sources(resolve(SRC, "deliverables")),
      ...["asks/AskPin.tsx", "asks/NoticeView.tsx", "asks/askPin.ts", "thread/DeliverableCard.tsx", "thread/deliverablePlacement.ts", "thread/ThreadLayout.tsx", "thread/sidePanel.ts", "thread/besideStore.ts", "files/Files.tsx", "files/threadFile.ts", "md/Words.tsx"].map((f) => resolve(SRC, f)),
    ];
    for (const f of touched) {
      const t = asEnglish(readFileSync(f, "utf8"), { tr: "" });
      for (const word of ["Full page", "Needs You", "Place lost", "Sidebar page", "Wiki page", "Unresolved"]) assert.equal(t.includes(word), false, `${f}: "${word}"`);
    }
  });

  test("the state word: Read-only for a proposal, never Unsaved/Saving/Saved (instant auto-save), Save failed, Pinned and Delivered", () => {
    assert.equal(surface.stateWord({ state: "proposed" }), "Read-only");
    assert.equal(surface.stateWord({ state: "saved" }), "");
    // Every edit saves itself: nothing is said while edits wait, a save lands or one landed (no keystroke flicker).
    assert.equal(surface.stateWord({ state: "unsaved" }), "");
    assert.equal(surface.stateWord({ state: "saving" }), "");
    assert.equal(surface.stateWord({ state: "unsaved", edited: true, pinned: true }), "");
    assert.equal(surface.stateWord({ state: "saving", pinned: true }), "", "a save landing on a pinned file says nothing either");
    // Only a save that failed (not a conflict) says so.
    assert.equal(surface.stateWord({ state: "unsaved", failed: true }), "Save failed");
    assert.equal(surface.saveFailedWord(), "Save failed");
    assert.equal(surface.stateClass("unsaved", true), "is-error");
    assert.equal(surface.stateClass("unsaved", false), "is-unsaved");
    assert.equal(surface.stateClass("conflict"), "is-conflict");
    assert.equal(surface.saveFailed("unsaved", { failed: true }), true);
    assert.equal(surface.saveFailed("conflict", { failed: true }), false);
    assert.equal(surface.saveFailed("unsaved", { message: "x" }), false);
    assert.equal(surface.stateWord({ state: "saved", pinned: true }), "Pinned");
    assert.equal(surface.stateWord({ state: "saved", delivered: true }), "Delivered");
    assert.equal(surface.stateWord({ state: "saved", pinned: true, edited: true }), "", "edited: no longer the pinned revision as it was");
    assert.equal(surface.stateWord({ state: "conflict", pinned: true }), "Conflict");
  });

  test("the bar's end slot in the order of 5.6; a card has no bar", () => {
    assert.equal(surface.barModel("inline").bar, false);
    assert.deepEqual(surface.barModel("panel").right, ["notes", "expand", "overflow", "close"]);
    assert.deepEqual(surface.barModel("mobile").left, ["close", "steps", "title", "revision", "save"]);
  });
});

// --------------------------------------------------------------------------------- pins, proposals and replies

describe("a delivered pin, a stale proposal, replies that wait", () => {
  test("pinFreshness: a delivered pin's third sentence never blocks anything (18, gap 5)", () => {
    const f = types.pinFreshness({ is_stale: true, moved_by: OTHER, pinned_state: "committed" }, ME, { delivered: true });
    assert.deepEqual(f, { stale: true, movedByMe: false, blocksAccept: false, words: "The file changed since this was delivered" });
    assert.equal(types.pinFreshness({ is_stale: false }, ME, { delivered: true }).words, "");
    assert.equal(types.pinFreshness({ is_stale: true, moved_by: OTHER }, ME).words, "The file changed since this was pinned", "the ask's words stay");
  });

  test("a stale proposal is never accepted: Ask again, Keep mine or Keep rev Y (9.3)", () => {
    const prop = revision({ id: "rev_4", seq: 4, state: "proposed", parents: ["rev_3"], actor: AGENT });
    const fresh = notes.proposalBanner({ viewing: prop, headRevision: "rev_3", headSeq: 3, proposedCount: 1, me: ME });
    assert.equal(fresh.canAccept, true);
    assert.equal(fresh.askAgain, "");
    // The head moved past its base (someone else's change): Keep rev 5, Ask again.
    const theirs = notes.proposalBanner({ viewing: prop, headRevision: "rev_5", headSeq: 5, proposedCount: 1, pin: { is_stale: true, moved_by: OTHER, pinned_state: "proposed" }, me: ME });
    assert.equal(theirs.canAccept, false);
    assert.equal(theirs.keepWords, "Keep rev 5");
    assert.equal(theirs.askAgain, "Propose rev 4's changes again on rev 5.");
    // The member's own change: Keep mine.
    const mine = notes.proposalBanner({ viewing: prop, headRevision: "rev_5", headSeq: 5, proposedCount: 1, pin: { is_stale: true, moved_by: ME, pinned_state: "proposed" }, me: ME });
    assert.equal(mine.keepWords, "Keep mine");
    assert.equal(mine.canAccept, false);
    // Keep mine is `supersede` where the record can take it, else `reject` (18, gap 8).
    assert.deepEqual(notes.planKeepMine(prop).args, { revision: "rev_4", decision: "reject" });
    assert.deepEqual(notes.planKeepMine(prop, "rev_5").args, { revision: "rev_4", decision: "supersede", superseded_by: "rev_5" });
  });

  test("the banner and Compare's decision draw no Accept for a stale proposal", () => {
    const banner = code(read("deliverables/notes/ProposalBanner.tsx"));
    // Accept stands once, only behind canAccept (false for any stale proposal); the stale branch has Ask again.
    assert.equal((banner.match(/>\s*Accept\s*</g) ?? []).length, 1);
    assert.match(banner, /<Show when=\{props\.model\.canAccept\}>\s*<button[\s\S]{0,200}?>\s*Accept\s*</);
    assert.match(banner, /when=\{stale\(\)\}[\s\S]*Ask again/);
    const compare = code(read("deliverables/CompareView.tsx"));
    assert.match(compare, /when=\{stale\(\)\}[\s\S]*?fallback=\{\s*<Show when=\{props\.model\.canAccept && props\.onAccept\}>/);
    assert.match(compare, /Ask again/);
    assert.doesNotMatch(banner + compare, /disabled=\{[^}]*canAccept/, "never a greyed Accept");
  });

  test("replies wait with the drafts and leave with the one send (7.3, 8.3; 18, gap 6)", () => {
    assert.equal(notes.traySummary(2, 1, "cellEdit", 1), "2 notes, 1 reply, 1 cell edit");
    // `#19158`: tokens, no prose; the tray names itself "Ready to send".
    assert.equal(notes.trayLine("2 notes, 1 reply"), "2 notes, 1 reply");
    const draft = note({ batch_state: "draft" });
    const answer = { note: "dnt_sent", body: "Thanks, done" };
    assert.deepEqual(notes.planSendUpdates("del_1", [draft], ME, "thr_agent", null, "", [answer]), {
      ok: true,
      command: "deliverable.note_send_batch",
      args: { deliverable: "del_1", notes: [draft.id], thread: "thr_agent", replies: [answer] },
    });
  });

  test("a note on the revision it was written on says nothing of its place; elsewhere its freshness word", () => {
    const n = note({ remap_state: "mapped", remapped_revision: "rev_4", remapped_selector: { kind: "cells", sheet_name: "Q3", range: "B3" } });
    assert.equal(notes.noteRow(n, new Map(), "rev_3").badge, "none");
    const moved = notes.noteRow(n, new Map(), "rev_4");
    assert.equal(moved.badge, "relocated");
    assert.equal(moved.was, "Was Q3!B2");
    const lost = notes.noteRow(note({ remap_state: "orphaned" }), new Map(), "rev_4");
    assert.equal(lost.lost, true);
    assert.equal(notes.lostLine(4), "Its place is not in rev 4.");
  });

  test("Compare's stepper", () => {
    const r = revision({ change_set_summary: { headline: "3 cells", changed_count: 3, conflict_count: 0, selectors: [{ kind: "cells", sheet_name: "P", range: "A1" }, { kind: "cells", sheet_name: "P", range: "B2" }] } });
    assert.equal(notes.compareChanges(r).length, 2);
    assert.equal(notes.stepperWords(0, 2), "1 of 2");
    assert.equal(notes.stepperWords(0, 0), "No differences");
    // Never "No differences" beside Office's "What changed", nor over two revisions that differ (itm_01MA2AQ3B2QJEZNGMKM1DYQRPH).
    const set = notes.compareChanges(r);
    const office = [{ selector: null, where: "Paragraph 3", how: "changed" }, { selector: null, where: "Paragraph 7", how: "added" }];
    const A = { sha256: "a".repeat(64) };
    const B = { sha256: "b".repeat(64) };
    assert.deepEqual(notes.reconcileCompareChanges([], office, A, B), office, "an uploaded .docx: no change set, Office's diff walks");
    assert.deepEqual(notes.reconcileCompareChanges(set, office, A, B), office, "the diff of exactly these two sides wins");
    assert.deepEqual(notes.reconcileCompareChanges(set, [], A, B), set, "Office found no structure changed: the change set still says where");
    assert.deepEqual(notes.reconcileCompareChanges([], [], A, B), [], "Office's summary says \"No changes\": so does the stepper");
    // "No content changes; 2 parts differ": Office hands the whole-file line (officeCompareChanges), never [].
    assert.deepEqual(notes.reconcileCompareChanges([], [notes.WHOLE_FILE_CHANGE], A, B), [notes.WHOLE_FILE_CHANGE]);
    assert.deepEqual(notes.reconcileCompareChanges(set, null, A, B), set);
    assert.deepEqual(notes.reconcileCompareChanges([], null, A, B), [notes.WHOLE_FILE_CHANGE], "bytes differ, no one said where");
    assert.deepEqual(notes.reconcileCompareChanges([], null, A, { ...A }), [], "the same bytes: No differences");
    assert.deepEqual(notes.reconcileCompareChanges([], null, null, B), [], "no other side yet");
    assert.equal(notes.stepperWords(0, notes.reconcileCompareChanges([], office, A, B).length), "1 of 2");
    // Side by side from 1100px of surface (2.4, 10; Hive ruling #13266), one at a time under it.
    assert.equal(surface.compareLayout(1100), "side");
    assert.equal(surface.compareLayout(1099), "toggle");
    assert.equal(surface.compareLayout(880), "toggle");
  });
});

// ------------------------------------------------------------------------------------------------ Find in file (5.8)

describe("Find in file", () => {
  test("matches, the count, the keys", () => {
    assert.deepEqual(find.findMatches(["Revenue rose", "revenue fell"], "revenue"), [
      { piece: 0, start: 0, end: 7 },
      { piece: 1, start: 0, end: 7 },
    ]);
    assert.equal(find.findCount(2, 12, "x"), "3 of 12");
    assert.equal(find.findCount(0, 0, "x"), "No matches");
    assert.equal(find.stepMatch(0, 3, -1), 2);
    assert.equal(find.isFindKey({ key: "f", metaKey: true, ctrlKey: false, altKey: false, shiftKey: false }), true);
    assert.equal(find.isFindKey({ key: "f", metaKey: false, ctrlKey: false, altKey: false, shiftKey: false }), false);
    const s = code(read("deliverables/DeliverableSurface.tsx"));
    assert.match(s, /value="find">\s*Find in file/);
  });
});

// ---------------------------------------------------------------------------------------------- R-5 (DL-2A carry)

describe("unsaved Office edits are saved before the surface closes", () => {
  test("R-5: staged edits are saved first, settled again after each save; a failed save or the save cap asks to drop them", () => {
    // The view hands its close guard to the host; the guard itself is the save flow's (PO-1B-R, `saveFlow.ts`).
    const office = code(read("deliverables/office/OfficeView.tsx"));
    assert.match(office, /new OfficeSaveFlow\(\{[\s\S]*?confirmDrop: \(\) => confirmDiscard\(host, OFFICE_WORDS\.closeUnsaved\)/);
    assert.match(office, /const guard = \(\) => flow\.guard\(\);/);
    assert.match(office, /host\?\.guardClose\?\.\(guard\)/);
    // Saved first, then settled again after each save until nothing is left (an insert resuming after the close's own
    // save is saved too). A save that fails (or throws), or edits still coming after GUARD_MOST_SAVES saves, asks
    // whether to drop them, and a no keeps the surface open.
    const flow = code(read("deliverables/office/saveFlow.ts"));
    // Saved first (every save it takes: edits made while one lands go in the next), settled again after each save; a
    // failure (or a refusal), or edits still coming after GUARD_MOST_SAVES saves, asks.
    assert.match(flow, /async guard\(\): Promise<boolean> \{[\s\S]*?for \(let saves = 0; ; saves\+\+\) \{\s*await this\.settle\(s\);\s*if \(!s\.dirty\) return true;\s*if \(saves === GUARD_MOST_SAVES\) break;[\s\S]*?if \(\(await this\.save\(\{ drafts: true \}\)\.catch\(\(\) => false as const\)\) === false\) break;\s*\}\s*if \(!\(await this\.host\.confirmDrop\(\)\)\) return false;\s*await s\.discard\(\);\s*return true;/);
  });
});

// ------------------------------------------------------------------------------------- the one side region (11.2)

describe("Lineage or a file beside the thread, never both", () => {
  test("the side region shows the file, else the lineage, else nothing", () => {
    assert.equal(side.sideShows({ fileOpen: true, lineage: "beside" }), "file");
    assert.equal(side.sideShows({ fileOpen: false, lineage: "beside" }), "lineage");
    assert.equal(side.sideShows({ fileOpen: false, lineage: "closed" }), "none");
  });

  test("the panel: 440 by default, 360 to 720, the pane never under 420; over the pane under 900", () => {
    assert.equal(side.panelWidth(Number.NaN, 1600), 440);
    assert.equal(side.panelWidth(100, 1600), 360);
    assert.equal(side.panelWidth(2000, 1600), 720);
    assert.equal(side.panelWidth(700, 1000), 580, "1000 of host leaves the pane its 420");
    assert.equal(side.fileMode(899, false), "over");
    assert.equal(side.fileMode(900, false), "beside");
    assert.equal(side.fileMode(1400, true), "over");
  });

  test("ThreadLayout masks the lineage while a file is beside; opening the lineage closes the file", () => {
    const layout = code(read("thread/ThreadLayout.tsx"));
    // Find's linked results (Wave F) share the one region: the lineage steps aside for them as for a file.
    assert.match(layout, /sideShows\(\{ fileOpen: !!i\.fileOpen\?\.\(\), (?:search: !!i\.searchOpen\?\.\(\), )?lineage: rawMode\(\) \}\) === "lineage" \? rawMode\(\) : "closed"/);
    // Opening the lineage closes the file first, through its close steps (R-5): the lineage waits for their yes.
    assert.match(layout, /if \(i\.fileOpen\?\.\(\)\) \{\s*const trusted = e\.isTrusted;\s*void Promise\.resolve\(i\.closeFile\?\.\(\) \?\? true\)\.then\(\(ok\) => \{\s*if \(!ok\) return;/);
    assert.match(layout, /role="separator"/);
    assert.match(layout, /aria-valuenow=\{width\(\)\}/);
    const thread = code(read("thread/Thread.tsx"));
    assert.match(thread, /fileOpen: \(\) => !!beside\(\)/);
    assert.match(thread, /const surfacePlacement = \(\): DeliverablePlacement => \(phone\(\) \? "mobile" : [^;]*"panel"\);/);
    assert.match(thread, /<FileFrame[\s\S]*?<SharedSurface[\s\S]*?placement=\{surfacePlacement\(\)\}/);
  });
});

// ----------------------------------------------------------------------------- what opens a file (2.5, 17.3)

describe("no popup shows a file; a name is text; a link goes to Files", () => {
  test("the file sheet is retired, whole", () => {
    assert.equal(existsSync(resolve(SRC, "files/FileSheet.tsx")), false);
    assert.doesNotMatch(code(read("App.tsx")), /FileSheet/);
    assert.doesNotMatch(code(read("files/threadFile.ts")), /setSheet|createSignal/);
    assert.match(read("md/Reply.tsx"), /import \{ viewIdOf \} from "\.\.\/files\/fileLinks"/);
  });

  test("markFiles is gone: a path set as code gets no data-file, no role, no tab stop", () => {
    const words = code(read("md/Words.tsx"));
    assert.doesNotMatch(words, /markFiles|looksLikePath|dataset\.file|setAttribute\("role", "link"\)/);
    const thread = code(read("thread/Thread.tsx"));
    assert.doesNotMatch(thread, /code\[data-file\]/);
    // The composer's own chips keep theirs.
    assert.match(read("thread/RichEditor.tsx"), /data-file|dataset\.file/);
  });

  test("a link to a file is a real link to its Files address, hinted Open in Files", () => {
    const words = code(read("md/Words.tsx"));
    assert.match(words, /a\.title = "Open in Files"/);
    assert.match(read("i18n/catalogs/en/threadBoot.ts"), /"md\.openInFiles": "Open in Files"/);
    assert.match(words, /a\.setAttribute\("href", filesHashOf\(at\.node, at\.path\)\)/);
    assert.equal(links.filesHashOf("nod_1", "/work/site/lamp.svg"), "#/files/nod_1/%2Fwork%2Fsite%2Flamp.svg");
    assert.equal(links.absoluteIn("/work/site", "out/../lamp.svg"), "/work/site/lamp.svg");
    assert.equal(links.absoluteIn("/work/site", "/abs/a.md"), "/abs/a.md");
    assert.equal(links.absoluteIn(null, "lamp.svg"), null, "relative with no folder: not yet");
    assert.equal(links.absoluteIn("/work", "~/plan.md"), "~/plan.md");
  });
});

// ----------------------------------------------------------------------------------- the routes (2.2, 11.5)

describe("addresses", async () => {
  globalThis.location = { hash: "#/", origin: "http://localhost" };
  globalThis.history = { replaceState() {}, state: null };
  globalThis.window = { matchMedia: () => ({ matches: false, addEventListener() {} }), addEventListener() {} };
  globalThis.performance ??= { now: () => 0 };
  const R = await load("route", { "./sync": "const the = () => ({ view() {} }), warm = () => {};" });

  test("Expanded, Compare, ?rev= and ?note=; a legacy page opens as a deliverable", () => {
    assert.deepEqual(R.parseHash("#/deliverable/del_1").screen, { kind: "deliverable", id: "del_1" });
    assert.deepEqual(R.parseHash("#/p/prj_1/deliverable/del_1/compare?rev=12&note=dnt_4").screen, { kind: "deliverable", id: "del_1", rev: "12", view: "compare", note: "dnt_4" });
    assert.equal(R.parseHash("#/p/prj_1/deliverable/del_1").project, "prj_1");
    assert.deepEqual(R.parseHash("#/page/pag_9").screen, { kind: "deliverable", id: "pag_9", page: true });
    assert.equal(R.hashOf({ project: null, screen: { kind: "deliverable", id: "del_1", view: "compare", rev: "12" } }), "#/deliverable/del_1/compare?rev=12");
  });

  test("Notice Focus under the Inbox; the older #/needs still answers", () => {
    assert.deepEqual(R.parseHash("#/inbox/notice/ntc_1").screen, { kind: "needs", notice: "ntc_1" });
    assert.deepEqual(R.parseHash("#/p/prj_1/needs/notice/ntc_1").screen, { kind: "needs", notice: "ntc_1" });
    assert.equal(R.hashOf({ project: null, screen: { kind: "needs", notice: "ntc_1" } }), "#/inbox/notice/ntc_1");
    assert.deepEqual(R.parseHash("#/inbox/ask_1").screen, { kind: "needs", ask: "ask_1" }, "an ask is as it was");
  });

  test("a file in Files, Expanded from there", () => {
    assert.deepEqual(R.parseHash("#/files/nod_1/%2Fwork%2Fa.xlsx?view=expanded").screen, { kind: "files", node: "nod_1", path: "/work/a.xlsx", view: "expanded" });
    assert.equal(R.parseHash("#/files/nod_1/%2Fwork%2Fa.xlsx?view=page").screen.view, "expanded", "the older word is still read");
  });

  test("App mounts Expanded and Notice Focus, and registers every adapter before anything draws a file", () => {
    const app = code(read("App.tsx"));
    // A file is drawn by a later screen alone: each waits for the adapters with its own chunk.
    assert.match(read("kit/later.tsx"), /Promise\.all\(alone \? \[load\(\)\] : \[load\(\), adaptersReady\(\), lateSheets\(\)\]\)\.then\(\s*\(\[m\]\) => \{\s*got = /);
    assert.match(read("deliverables/ready.ts"), /import\("\.\/boot"\), import\("\.\/notes\/noteAttachRegistry"\)\]\)\.then\(\s*\(\[m, notes\]\) => \{\s*m\.bootDeliverables\(\);/);
    assert.match(app, /<DeliverablePage /);
    assert.match(app, /<NoticeView id=\{id\} \/>/);
    assert.match(read("deliverables/boot.ts"), /registerDeliverableAdapters\(\.\.\.BUILTIN_MEDIA_ADAPTERS\)/);
  });
});

// -------------------------------------------------------------------------------- the Inbox (11.4, 11.5)

describe("an ask's pin and Notice Focus", () => {
  test("Ask Pin: fresh, edited and stale, never a greyed Approve", () => {
    const fresh = pins.askPinModel({ pin: { is_stale: false }, me: ME });
    assert.deepEqual([fresh.cue, fresh.primary.label, fresh.secondary.label], ["", "Approve", "Request changes"]);
    const edited = pins.askPinModel({ pin: { is_stale: false }, me: ME, edits: 1, notes: 2 });
    assert.deepEqual([edited.cue, edited.primary.label, edited.secondary.label], ["Includes your edits", "Send notes (2)", "Approve with my edits (1)"]);
    const mine = pins.askPinModel({ pin: { is_stale: true, moved_by: ME, pinned_state: "committed" }, me: ME });
    assert.equal(mine.state, "edited");
    const stale = pins.askPinModel({ pin: { is_stale: true, moved_by: OTHER, pinned_state: "committed" }, me: ME, pinnedSeq: 12, headSeq: 13 });
    assert.deepEqual([stale.cue, stale.loud, stale.primary], ["The file changed since this was pinned", true, { label: "Compare rev 12 with rev 13", does: "compare" }]);
    const opened = pins.askPinModel({ pin: { is_stale: true, moved_by: OTHER, pinned_state: "committed" }, me: ME, pinnedSeq: 12, headSeq: 13, compared: true });
    assert.deepEqual(opened.primary, { label: "Approve rev 13", does: "approve" });
    const view = code(read("asks/AskPin.tsx"));
    assert.doesNotMatch(view, /disabled=\{[^}]*stale/, "no Approve held back while stale");
    assert.match(code(read("asks/AskView.tsx")), /<AskPin ask=\{props\.id\}/);
  });

  test("Notice Focus: Dismiss and Start thread only; a change since is a cue, not a gate", () => {
    const m = pins.noticePinModel({ pin: { is_stale: true, moved_by: OTHER, pinned_state: "committed" }, pinnedSeq: 6, headSeq: 7, drafts: 2 });
    assert.deepEqual([...m.actions], ["Dismiss", "Start thread with 2 notes"]);
    // From a thread, what waits goes back to it from the file's tray: Start new thread is only the way to another.
    assert.deepEqual([...pins.noticePinModel({ pin: { is_stale: false }, pinnedSeq: 6, drafts: 2, fromThread: true }).actions], ["Dismiss", "Start new thread"]);
    assert.equal(m.cue, "The file changed since this was delivered");
    assert.equal(m.compare, "Compare rev 6 with rev 7");
    assert.equal(pins.noticePinModel({ pin: { is_stale: false }, pinnedSeq: 6 }).cardWord, "Rev 6, delivered");
    const view = code(read("asks/NoticeView.tsx"));
    assert.doesNotMatch(view, />\s*(Approve|Reject|Accept)\s*</, "zero Approve or Reject on a notice");
    assert.match(view, />\s*Dismiss\s*</);
    // Its trail stands over its title, or in a phone's bar: the Inbox, or the thread it was opened under.
    assert.equal(view.match(/<ScreenTrail shape="stacked" \/>/g)?.length, 2);
    // Beside the Inbox's list (a wide window) there is nothing to go back to: it closes.
    assert.match(view, /const toInbox = \(\) => void \(inboxBeside\(\) \? backToList\(\) : goBack\(inbox\(\)\)\);/);
    assert.match(view, /Notice not found/);
    assert.match(view, /context="notice"/);
    // What waits goes back to the thread that posted the notice where the record takes it (there, of the file's
    // project), else the file's own; Dismiss steps back beside its send.
    assert.match(view, /thread=\{props\.sendBack \?\? undefined\}/);
    assert.match(view, /sendBack=\{loadedOf\(id\) \? sendBackThread\(id\) : null\}/);
    assert.match(view, /if \(named && row && \(str\(row\.project\) \|\| null\) === \(l\.deliverable\.project \?\? null\)\) by\.set\(id, named\);\s*else by\.set\(id, own\);/);
    assert.match(view, /const sendsBackOf = \(id: string\) => !!sendBackThread\(id\) &&/);
    // Start thread's words follow where what waits goes (a notice from elsewhere on a thread-less file: "Start thread
    // with N notes"), and the send-back thread is one memo, not a read per row change. Before the file is read (the
    // send-back thread needs its project), the notice's own thread names them.
    assert.match(view, /const sendsTo = loadedOf\(p\.deliverable\) \? sendBackThread\(p\.deliverable\) : fromThread\(\);/);
    assert.match(view, /fromThread: !!sendsTo \}/);
    assert.match(view, /const sendBackThreads = createMemo\(/);
    // Keep (or Escape) on Dismiss's question gives the focus back to the Dismiss that asked: the confirm, unmade while
    // open, hands it back itself (kit `useOpener`), so Notice Focus keeps no opener of its own.
    assert.match(view, /onCancel=\{keepNotice\}/);
    assert.match(view, /const keepNotice = \(\) => void setDismissing\(false\);/);
    assert.doesNotMatch(view, /dismissOpener|refocus\(/);
    // Dismiss runs the file's close steps first (unsaved Office edits saved, or kept back by the person), then asks.
    assert.match(view, /const dismiss = async \(\) => \{[\s\S]*?if \(!\(await closeAll\(\)\)\) return;[\s\S]*?if \(!sendsBack\(\)\) return dismissNow\(\);\s*setDismissing\(true\);/);
    // Dismiss is the main button, except beside the file's send, the one link a notice of Pill's is for, or a reply
    // written in the foot's own line: Send is the one filled then.
    assert.match(view, /class=\{sendsBack\(\) \|\| primary\(\) \|\| \(line && !!comment\.draft\(\)\.trim\(\)\) \? "btn" : "btn pri"\} onClick=\{dismiss\}/);
    assert.match(view, /const primary = createMemo\(\(\) => noticePrimaryLink\(notice\(\)\)\);/);
    // Start thread opens a new thread's composer about the file (never the thread that made it), carrying what waits
    // (including unreturned member edits via `edits_from` in carry.ts, `#19158`): nothing is made or sent until Start.
    // `#25563` r3: held back while the file's save is not done (unsaved, in conflict, still saving).
    assert.match(view, /discussBrief\(\s*deliverableBrief\(\{[\s\S]*?edits: unsaved \? null : \(l\?\.edits \?\? null\),\s*draftIds: l\?\.draftIds \?\? \[\],\s*queuedReplies: repliesToSend\(id, l\?\.draftIds \?\? \[\]\),\s*\}\),\s*\);/);
    assert.doesNotMatch(view, /startThreadAbout|note_send_batch|flushReplies|"thread\.(create|send)"/);
    assert.match(code(read("deliverables/carry.ts")), /edits_from: carry\.editsFrom/);
    // In the list: the file as one line in the notice's row, the row opening Notice Focus; no drawer over the list.
    const needs = code(read("asks/NeedsYou.tsx"));
    assert.match(needs, /const pins = useNoticePins\(id, \(\) => noticePinsKey\(n\(\)\)\);/);
    assert.match(needs, /const pin = \(\) => pins\(\)\?\.\[0\] \?\? null;/);
    assert.match(needs, /const open = \(\) => \(inboxWide\(\) && !phone\(\) \? go\(inboxPlace\(inboxScopeOf\(place\(\)\), \{ notice: id\(\) \}\), switchesBeside\(inboxScopeOf\(place\(\)\)\) \? \{ replace: true \} : undefined\) : hasPins\(\) \? go\(inboxPlace\(isHomeScope\(props\.where\) \? props\.where : pid\(\) \|\| null, \{ notice: id\(\) \}\)\) : props\.onRead\(id\(\)\)\);/);
    assert.match(needs, /cardWord: pin\(\) \? noticePinModel\(\{ pin: pin\(\)! \}\)\.cardWord : ""/);
    assert.match(needs, /<span class="akno-att-s">\s*<bdi>\{a\(\)\.meta\}<\/bdi>\s*<\/span>/);
    assert.doesNotMatch(needs, /<NoticeCard/);
    // Neither way out in More on Notice Focus's own screen, whose head has both; both once Expanded or compared (11.5).
    assert.match(code(read("deliverables/DeliverableSurface.tsx")), /const inNoticeHead = \(\) => context\(\) === "notice" && \(props\.placement === "panel" \|\| props\.placement === "inline"\)/);
  });
});

// ------------------------------------------------------------------- the surface, rendered: S4 seam and Ask again

describe("the surface on the server", () => {
  let out;
  let src;
  let render;

  before(async () => {
    const { build } = await import("vite");
    const solid = (await import("@solidjs/vite-plugin")).default;
    src = mkdtempSync(join(here, ".dlw-ssr-src-"));
    out = mkdtempSync(join(APP, "node_modules", ".dlw-ssr-"));
    const surfacePath = resolve(APP, "src/deliverables/DeliverableSurface.tsx");
    writeFileSync(
      join(src, "entry.tsx"),
      `import { renderToString } from "@solidjs/web";
import { DeliverableSurface } from ${JSON.stringify(surfacePath)};
const Probe = (p: any) => <div data-probe={p.placement} data-url={p.fileUrl} data-readonly={String(p.readOnly)} />;
export const probe = { id: "probe", kind: "data", canHandle: () => true, capabilities: () => ({ view: true, annotate: true, edit: true, search: true, outline: false, compare: true, selectors: ["whole"] }), Component: Probe };
export function render(props: any) {
  return renderToString(() => <DeliverableSurface {...props} />, { manifest: {} as any });
}
`,
    );
    await build({
      configFile: false,
      root: src,
      logLevel: "warn",
      plugins: [solid()],
      define: { __PILL_APP_VERSION__: JSON.stringify("") },
      resolve: { alias: SYNC_ALIAS },
      ssr: { noExternal: [/^@ui-sdk\//] },
      build: { ssr: join(src, "entry.tsx"), outDir: out, emptyOutDir: true, target: "node22", sourcemap: false },
    });
    writeFileSync(join(out, "package.json"), '{"type":"module"}\n');
    const entry = ["entry.mjs", "entry.js"].map((f) => join(out, f)).find((f) => existsSync(f));
    const mod = await import(pathToFileURL(entry).href);
    render = (over) => mod.render({ adapter: mod.probe, deliverable: deliverable(), revision: revision(), fileUrl: "/files/stream/tkt_1", theme: "dark", me: ME, notes: [], ...over });
  });

  after(() => {
    for (const dir of [out, src]) if (dir && existsSync(dir)) rmSync(dir, { recursive: true, force: true });
  });

  test("regions render in their named order; a card is the body alone", () => {
    const html = render({ placement: "fullpage", onClose() {}, onSteer() {} });
    const at = (cls) => html.indexOf(`class="${cls}`);
    assert.ok(at("dlv-bar") > 0 && at("dlv-body") > at("dlv-bar"));
    // Nothing waiting: no foot at all (no Steer field, #38561); the tray comes after the body once something waits.
    assert.equal(at("dlv-foot"), -1);
    const card = render({ placement: "inline" });
    assert.doesNotMatch(card, /class="dlv-bar|class="dlv-foot|class="dlv-banner/);
    assert.match(card, /class="dlv-body"/);
  });

  test("S4: a file with no revision yet streams its live bytes", () => {
    const html = render({ placement: "fullpage", deliverable: deliverable({ head_revision: undefined, revision_count: 0 }), revision: null, fileUrl: "/files/stream/tkt_live" });
    assert.match(html, /data-url="\/files\/stream\/tkt_live"/);
    assert.match(html, /data-readonly="false"/);
  });

  test("S4: an archived file is read-only, with Restore and Unpin from sidebar", () => {
    const html = render({ placement: "fullpage", deliverable: deliverable({ archived: true }), onUnpinSidebar() {} });
    assert.match(html, /class="dlv-banner dlv-archived"[^>]*>\s*<span>Archived<\/span>/);
    assert.match(html, />Restore</);
    assert.match(html, />Unpin from sidebar</);
    assert.match(html, /data-readonly="true"/);
    const s = code(read("deliverables/DeliverableSurface.tsx"));
    assert.match(s, /\{props\.sidebarPin!\.pinned \? "Unpin from sidebar" : "Pin to sidebar"\}/, "the More menu's sidebar pin");
    assert.match(s, /"deliverable\.archive" as DeliverableCommandName, \{ deliverable: props\.deliverable\.id, archived: false \}/, "Restore's default");
  });

  test("a stale proposal: Ask again, Keep rev 5, no Accept", () => {
    const prop = revision({ id: "rev_4", seq: 4, state: "proposed", parents: ["rev_3"], actor: AGENT, summary: "Downside case" });
    const html = render({ placement: "fullpage", revision: prop, deliverable: deliverable({ head_revision: "rev_5" }), latestSeq: 5, proposedCount: 1, sendCommand: async () => ({}) });
    assert.match(html, /class="dlv-proposal-head">Proposal</);
    assert.match(html, />Ask again</);
    assert.match(html, />Keep rev 5</);
    assert.doesNotMatch(html, />Accept</);
    const fresh = render({ placement: "fullpage", revision: prop, latestSeq: 3, proposedCount: 1, sendCommand: async () => ({}) });
    assert.match(fresh, />Accept</);
    assert.doesNotMatch(fresh, />Ask again</);
  });

  test("Pinned in an ask, Delivered in a notice; a notice from no thread has no Send of the file's own", () => {
    const pin = { deliverable: "del_1", revision: "rev_3", name: "Q3 model.xlsx", media_type: "x", is_stale: false };
    assert.match(render({ placement: "panel", context: "ask", pinned: true, pin }), /class="dlv-save is-saved"[^>]*>Pinned</);
    assert.match(render({ placement: "panel", context: "notice", delivered: true, pin }), /class="dlv-save is-saved"[^>]*>Delivered</);
    const draft = note({ batch_state: "draft" });
    const html = render({ placement: "panel", context: "notice", delivered: true, pin, notes: [draft], sendCommand: async () => ({}), deliverable: deliverable({ thread: undefined }) });
    assert.match(html, /1 note/);
    assert.doesNotMatch(html, /1 note ready/, "the tray's tokens, no prose (`#19158`)");
    assert.doesNotMatch(html, />Send</, "Start thread in the notice's foot carries it");
    assert.doesNotMatch(render({ placement: "panel", context: "ask", pinned: true, pin, notes: [draft], sendCommand: async () => ({}) }), />Send</, "an ask's answers carry it");
  });

  test("Notice Focus from a thread: one Send updates to thread, in the column and beside the notice's own foot Expanded", () => {
    const pin = { deliverable: "del_1", revision: "rev_3", name: "Q3 model.xlsx", media_type: "x", is_stale: false };
    const draft = note({ batch_state: "draft" });
    const sends = (html) => (html.match(/aria-label="Send updates to thread"/g) ?? []).length;
    // In the column: the tray sends back to the thread the notice came from (its record's, or the host's).
    const panel = render({ placement: "panel", context: "notice", delivered: true, pin, notes: [draft], sendCommand: async () => ({}), deliverable: deliverable({ thread: undefined }), thread: "thr_poster" });
    assert.equal(sends(panel), 1, panel);
    assert.equal(sends(render({ placement: "panel", context: "notice", delivered: true, pin, notes: [draft], sendCommand: async () => ({}) })), 1, "the file's own thread");
    // Expanded: the notice's own foot (Dismiss, Start new thread) and the tray's one send beside it, never hidden by it.
    const foot = "<div class=\"akn-actions\"><button>Dismiss</button><button>Start new thread</button></div>";
    const expanded = render({ placement: "fullpage", context: "notice", delivered: true, pin, notes: [draft], sendCommand: async () => ({}), thread: "thr_poster", foot: foot });
    assert.equal(sends(expanded), 1, expanded);
    assert.match(expanded, /class="dlv-foot dlv-host-foot has-tray"/);
    assert.ok(expanded.indexOf('aria-label="Send updates to thread"') < expanded.indexOf("Dismiss"), "the send first, then the notice's actions");
    // Nothing waiting: the notice's foot alone, no tray.
    const idle = render({ placement: "fullpage", context: "notice", delivered: true, pin, notes: [], sendCommand: async () => ({}), thread: "thr_poster", foot: foot });
    assert.equal(sends(idle), 0);
    assert.doesNotMatch(idle, /has-tray/);
    // A notice from no thread, Expanded: its foot alone, what waits carried by Start thread.
    const alone = render({ placement: "fullpage", context: "notice", delivered: true, pin, notes: [draft], sendCommand: async () => ({}), deliverable: deliverable({ thread: undefined }), foot: foot });
    assert.equal(sends(alone), 0);
    assert.doesNotMatch(alone, /has-tray/);
  });

  test("fix round: the tool row under the bar, Compare offered before comparing, Review on a waiting proposal", () => {
    // The row region is drawn (empty, no height) with its tool row, which the tools take under 880px (5.5, #13256 P2-6).
    const html = render({ placement: "panel", onClose() {} });
    assert.match(html, /class="dlv-row"/);
    assert.match(html, /class="dlv-tool-row" role="toolbar" aria-label="Tools"/);
    // Compare is offered in Expanded when the file has something to compare, not only once comparing (#13256 P1-4).
    const expanded = render({ placement: "fullpage", canCompare: true, onPlacementChange() {}, onClose() {} });
    assert.match(expanded, />Compare</);
    assert.doesNotMatch(render({ placement: "fullpage", onPlacementChange() {}, onClose() {} }), />Compare</);
    // The head in view while a proposal waits (Iter 1.6): no banner, one pill beside `Rev N ▾` that opens it.
    const waiting = render({ placement: "fullpage", proposedCount: 1, canCompare: true, onPlacementChange() {}, sendCommand: async () => ({}) });
    assert.doesNotMatch(waiting, /A proposal waits/);
    assert.doesNotMatch(waiting, /class="dlv-banner dlv-proposal/);
    assert.match(waiting, /<button type="button" class="dlv-proposal-pill" aria-label="Review proposal"/);
    assert.match(waiting, /Review\s*(?:<!--.*?-->)?<span class="dlv-pill-word"> proposal<\/span>/);
  });

  test("fix round: Start thread is offered on a file with nothing the hub keeps (#13256 P1-5)", () => {
    const file = deliverable({ id: "file:nod_1:/work/a.csv", thread: undefined, head_revision: undefined, revision_count: 0 });
    const html = render({ placement: "fullpage", deliverable: file, revision: null, standalone: true, onStartThread: async () => "thr_new", onClose() {} });
    // No Steer field to start it from (#38561): Start thread is More's, on a file of no thread (its menu opens in a
    // browser: deliverables-un1-browser.test.mjs), and the tray's once something waits.
    assert.doesNotMatch(html, /dlv-steer/);
    const s = code(read("deliverables/DeliverableSurface.tsx"));
    assert.match(s, /const offersStartThread = \(\) => !offersThread\(\) && !props\.foot && props\.foot !== false && \(props\.standalone \|\| !targetThread\(\)\) && !!props\.onStartThread && !props\.deliverable\.archived && context\(\) !== "ask" && !inNoticeHead\(\);/);
    assert.match(s, /<Show when=\{offersStartThread\(\)\}>\s*<MenuItem class="mi" value="start-thread">\s*Start thread/);
    assert.match(s, /else if \(value === "start-thread"\) void sendAll\("", null\)\.catch\(refuse\);/);
    // The standalone branch comes before anything needs `sendCommand`; with none, only typed words go.
    // `#22245` n3: a save that is not done holds back only the edits; Start thread still goes.
    assert.match(s, /const send = props\.sendCommand;\s*let to = targetThread\(\);\s*const starting = props\.standalone \|\| !to;\s*let keepEdits = false;\s*if \(send\) \{\s*const unsaved = await flushEdits\(\);\s*if \(unsaved\) \{\s*const more = !!text\.trim\(\) \|\| starting \|\| [^;]*;\s*if \(!more\) throw new Error\(unsaved\);\s*keepEdits = true;\s*\}\s*\}\s*if \(!send && !text\.trim\(\) && !starting\) throw new Error\("Nothing can be sent from here"\);\s*if \(starting\)/);
  });
});

// ------------------------------------------------------------------------------- Step 4 fix round (#13256, #13266)

describe("Step 4 fix round", () => {
  const css = read("deliverables/deliverables.css");
  const surf = code(read("deliverables/DeliverableSurface.tsx"));
  const view = code(read("deliverables/DeliverableView.tsx"));
  const bridge = code(read("deliverables/hubBridge.ts"));
  const office = code(read("deliverables/office/OfficeView.tsx"));

  test("P1-1: Notes as a sheet leaves the grid's area, so it is never 0px wide", () => {
    assert.match(css, /\.dlv-notes\{grid-area:notes;/);
    assert.doesNotMatch(css, /\.dlv-notes\{grid-area:1\/2/);
    const sheet = css.slice(css.indexOf("@container dlv (max-width:719px)"));
    assert.match(sheet, /\.dlv-notes\{grid-area:auto;position:absolute;inset:auto 0 0 0;/);
  });

  test("P1-2: a revision reaches the surface only with its own bytes' address", () => {
    assert.match(view, /revision=\{view\(\)!\.revision\}\s*fileUrl=\{view\(\)!\.address\.url\}/);
    assert.match(view, /const n = \+\+minted;[\s\S]*?if \(!mintLands\(a, alive && n === minted, dropLocalFile\)\) return;/, "a mint overtaken by a later one, or landing after unmount, is dropped");
    assert.match(view, /setView\(\{ key: k, revision: rev, address: hold\(a\) \}\)/);
    assert.doesNotMatch(view, /revision=\{shown\(\)\}/);
  });

  test("P1-4: Compare is offered wherever a proposal waits, and opens on it", () => {
    assert.match(view, /props\.placement === "compare" \? waitingProposal\(revisions\(\)\) : null/);
    assert.match(view, /canCompare=\{isDeliverable\(\) && hasCompare\(revisions\(\), proposedCount\(\)\)\}/);
    assert.match(surf, /onReview=\{offersCompare\(\) && props\.placement !== "compare" \? \(\) => void movePlacement\("compare"\)/);
    assert.match(surf, /const offersCompareRow = \(\) => props\.placement === "mobile" && offersCompare\(\);/);
    assert.match(surf, /<Show when=\{offersCompareRow\(\)\}>\s*<MenuItem class="mi" value="compare"/);
  });

  test("P1-5: Start thread works where the host gives none: a new thread's composer, nothing sent", () => {
    assert.match(view, /onStartThread=\{props\.onStartThread \?\? startThread\}/);
    assert.match(view, /seedNewDraft\(project, text\);\s*discussBrief\(b\);\s*return Promise\.resolve\(null\);/);
    assert.doesNotMatch(view, /startThreadAbout/);
  });

  test("P1-6: over a relay a revision is read from its own content_ref, never the source as it is now", () => {
    assert.match(bridge, /const ref = revision && \(!target\.revision \|\| target\.revision === revision\.id\) \? revision\.content_ref : null;/);
    // What a revision is read from is one place (`overLineSource`, #31391), shared by the whole read and the range read.
    assert.match(bridge, /if \(ref\?\.kind === "attachment" && ref\.attachment\) return \{ kind: "kept", attachment: ref\.attachment, thread \};/);
    // The head of a file on a machine is that file now, only when it names the deliverable's own file with no snapshot
    // (`file_stream.rs` `deliverable_read`), read as the member's own read with no thread; everything else is still
    // refused (`deliverables-loading.test.mjs`).
    assert.match(bridge, /if \(\s*ref\?\.kind === "node_snapshot" &&\s*!ref\.snapshot_id &&\s*!!revision &&\s*!!deliverable\.head_revision &&\s*revision\.id === deliverable\.head_revision &&\s*source\?\.kind === "node" &&\s*ref\.node === source\.node &&\s*ref\.path\.trim\(\) === source\.path\.trim\(\)\s*\) \{\s*return \{ kind: "node", path: source\.path, node: source\.node, thread: null \};\s*\}\s*throw new Error\(OVER_LINE_REFUSAL\);/);
    // A preview read whole is held to its most (`overLineCap`, DL-2C follow-up R3); a download (no `most`) any size.
    assert.match(bridge, /const src = overLineSource\(target, revision, of\);\s*if \(src\.kind === "kept"\) return keptBlob\(src\.thread, src\.attachment, stop, most\);\s*return \(await readWholeBlob\(src\.thread, src\.path, \{ node: src\.node, \.\.\.capped, \.\.\.stop \}\)\)\.blob;/);
    assert.doesNotMatch(bridge, /readOverLine\(t, source\)/);
  });

  test("P2-1: the hub's own conflict words are a conflict, and a save's revision is read where the hub puts it", () => {
    const src = read("deliverables/hubBridge.ts");
    const lit = src.match(/return \/(.+)\/i\.test\(reason\);/);
    assert.ok(lit, "the conflict pattern");
    const conflict = new RegExp(lit[1].replace(/\\\\/g, "\\"), "i");
    assert.equal(conflict.test("the head is rev_9, not rev_8: read it again and name the head you build on"), true);
    assert.equal(conflict.test("the head is rev_9: read it and name the head you built on in `expect_head` (or `parents`), or propose this revision"), true);
    assert.equal(conflict.test("disk full"), false);
    assert.match(bridge, /rejected\?\.why/);
    assert.match(bridge, /typeof out\?\.deliverable\?\.revision === "string" \? out\.deliverable\.revision : null/);
    assert.doesNotMatch(bridge, /out\?\.revision\?\.id/);
    assert.doesNotMatch(bridge, /\(\$\{i\.deliverable\}\)/, "no raw id in the first message");
  });

  test("P2-2: queued replies outlive a remount and, on an older hub, leave the queue one by one as it takes them", async () => {
    const [q, H] = await loadMany(["deliverables/replyQueue", "deliverables/holdCompat"]);
    q.queueReply("del_q", "dnt_1", "First");
    q.queueReply("del_q", "dnt_2", "Second");
    assert.equal(q.queuedReplies("del_q").size, 2);
    const older = H.repliesState();
    older.set(false);
    const batch = q.takeBatchReplies("del_q");
    const sent = [];
    // The queue's own hook hears each one written (no `onWritten` handed in), as in the app.
    await assert.rejects(
      H.sendRepliesAware(
        "deliverable.note_send_batch",
        { deliverable: "del_q", notes: [], replies: batch.replies },
        async (name, args) => {
          if (args.note === "dnt_2") throw new Error("refused");
          sent.push([name, args]);
        },
        older,
      ),
      /refused/,
    );
    assert.deepEqual(sent, [["deliverable.note_update", { note: "dnt_1", reply: "First" }]]);
    assert.deepEqual([...q.queuedReplies("del_q").keys()], ["dnt_2"], "gone as the hub took it, before the send ends");
    batch.done(false);
    assert.deepEqual([...q.queuedReplies("del_q").keys()], ["dnt_2"], "what was written left; what failed waits");
    q.clearReplies("del_q");
    assert.equal(q.queuedReplies("del_q").size, 0);
    // The surface's own Send carries the replies in its one batch (#36396 B1): taken off the queue once it is taken.
    // Taken for this send (#36396 Review 1 P2-1), released with it: a second send meanwhile never carries them too.
    // Its own queue, or the deliverable a picture's notes are kept on (`replyKey`, #38104), whose own Send carries them:
    // a picture's surface never takes them into its batch.
    assert.match(surf, /const queued: ReservedReplies = replyKey\(\) === props\.deliverable\.id \? takeBatchReplies\(replyKey\(\)\) : \{ deliverable: replyKey\(\), replies: \[\]/);
    assert.match(surf, /const replyKey = \(\) => props\.replyKey \?\? props\.deliverable\.id;/);
    // Let go in a `finally` (#36396 m-B), and what was drawn as sent taken back with them (Wave E2): a throw anywhere
    // after the take never leaves them on their way, nor drawn as sent.
    assert.match(code(surf), /taken = true;\s*\} else if \(stay\.size\) \{\s*throw new Error\(noteUnnamed\(\)\);\s*\}\s*\}\s*\} finally \{\s*queued\.done\(taken\);\s*if \(!taken\) rollback\(\);\s*\}/);
  });

  test("P2-3: reply bodies and change places are read with short lists", () => {
    // Only notes already sent take the short list's places (`#14990` P2-N8): an open draft never pushes a reply out.
    assert.match(view, /listNotes\(t\.id, \{ status: "open", batch_state: "sent", limit: WHOLE_NOTES_MOST \}\)/);
    assert.match(view, /listNotes\(t\.id, \{ status: "resolved", batch_state: "sent", limit: WHOLE_NOTES_MOST \}\)/);
    assert.match(view, /listRevisions\(t\.id, \{ limit: WHOLE_NOTES_MOST, include_inline_patch: true \}\)/);
  });

  test("P2-4, P2-5: fresh addresses, pictures from another origin, Download that never leaves the app", () => {
    // Media in the phone's app plays from its address (`canStreamCrossOriginMedia`, waves/active #22036).
    assert.match(view, /a\.crossOrigin && disposition !== "attachment" && !unread && !canStreamCrossOriginMedia\(r\.media_type, a\.url\) && !canStreamCrossOriginPdf\(r\.media_type, a\.url\) && !canStreamCrossOriginArchive\(r, a\.url\) \? localCopy\(a\.url, r\.media_type, following\) : a/);
    assert.match(view, /a = await whileReading\(r\.name, async \(via\) => \{\s*const made = await mint\(rev, "attachment", via, undefined, via\.onProgress\);/);
    // More → Download and an adapter's own Download full file (`host.download`) share one path: the host's.
    assert.match(surf, /value === "download"\) \{\s*void downloadFile\(\);/);
    assert.match(surf, /const downloadFile = async \(\): Promise<void> => \{\s*if \(props\.onDownload\) \{/);
    // Lent only where the surface offers Download itself, so Download full file never offers a way More does not.
    assert.match(surf, /get download\(\) \{\s*return offersDownload\(\) \? downloadFile : undefined;\s*\}/);
    assert.match(surf, /const offersDownload = \(\) => (?:!release\(\) && \()?!!props\.onDownload \|\| isSafeFileUrl\(props\.fileUrl\)\)?;/, "a release (NI-P2) offers none: its card's links stand in");
    assert.match(surf, /<Show when=\{offersDownload\(\)\}>\s*<MenuItem class="mi" value="download">/);
    assert.match(code(read("deliverables/adapters/MediaAdapter.tsx")), /host\.remintFileUrl\(\)/);
  });

  test("P2-6: under 880px of surface the tools take the row under the bar", () => {
    // A tool that keeps the bar (`inBar`: a PDF's Edit) stays in the center slot under 880px too: never a row for one icon.
    assert.match(surf, /const toolsMount = \(inBar = false\) => \(chrome\(\)\.center === "bottom" \? bottomEl\(\) : narrow\(\) && !inBar \? toolRowEl\(\) : centerEl\(\)\);/);
    assert.match(surf, /toolsMount: \(inBar\?: boolean\) => toolsMount\(inBar\),/);
    assert.match(surf, /setNarrow\(w < TOOLS_IN_BAR_MIN\)/);
    // Expanded's own Notes default is a rail, never a sheet over the file's foot (R2-N1: a tablet's Notice Focus and ask
    // pins, whose hosts say nothing): decided again at every measure by `defaultNotesOpen` (closed under NOTES_RAIL_MIN,
    // and with no notes under NOTES_EMPTY_RAIL_MIN) until the member opens or closes Notes (R1-M2); a note asked for still
    // opens it.
    assert.match(surf, /let notesByDefault = untrack\(\(\) => props\.notesOpen === undefined && !props\.note && props\.placement === "fullpage"\);/);
    // Whether there are notes is what the rail lists by default (P2-1): resolved notes and others' drafts don't open it.
    // Never on a surface that offers no Notes (#38104).
    assert.match(surf, /if \(notesByDefault && !untrack\(\(\) => props\.note\) && untrack\(offersNotes\)\) setNotesOpen\(defaultNotesOpen\(w, untrack\(listedOpenNotes\), untrack\(coarse\)\)\);/);
    assert.match(surf, /const notesCount = \(\) => parts\(\)\.open\.length \+ parts\(\)\.drafts\.length;/);
    assert.match(surf, /const listedOpenNotes = \(\) => notesCount\(\) > 0;/);
    // Notes arriving only ever open the default rail, never close it.
    assert.match(surf, /if \(has && notesByDefault && surfaceW > 0 && !untrack\(\(\) => props\.note\) && untrack\(offersNotes\)\) setNotesOpen\(defaultNotesOpen\(surfaceW, true, untrack\(coarse\)\)\);/);
    // A note action in Notes is the member's own hand.
    for (const f of ["addNote", "editDraft", "discard", "setStatus"]) assert.match(surf, new RegExp(`const ${f} = (async )?\\([^)]*\\)(: [^=]+)? => \\{\\s*byHand\\(\\);`), f);
    for (const f of ["queueReply"]) assert.match(surf, new RegExp(`const ${f} = \\([^)]*\\) => \\(byHand\\(\\), `), f);
    // Sending is not (R2-P2-1): the steer foot and Compare's Ask again call it from outside Notes.
    const sendAllBody = /const sendAll = \([^)]*\): Promise<void> => \{([\s\S]*?)\n  \};/.exec(surf)?.[1] ?? "";
    assert.ok(sendAllBody.length > 0, "sendAll found");
    assert.doesNotMatch(sendAllBody, /byHand\(\)/, "sendAll never pins Notes");
    assert.doesNotMatch(surf, /const sendAllNow = [^\n]*\n\s*byHand\(\)/);
    assert.doesNotMatch(surf, /notesByDefault = false;\s*\}\);/, "never cleared by a measure, only by the member's own toggle");
    assert.match(surf, /const setNotesBy = \(on: boolean\) => \{\s*notesByDefault = false;\s*notesTouched = true;\s*setNotesOpen\(on\);\s*\};/);
    // Expanded in the same mount (#59658): its own default then too, never over the host's word, a note asked for or a hand.
    assert.match(surf, /if \(now === "fullpage" && was === "panel" && !notesTouched\) \{\s*notesByDefault = true;/);
    assert.match(surf, /\} else if \(now === "panel" && notesByDefault\) \{\s*notesByDefault = false;\s*setNotesOpen\(false\);/);
    // `#19158`: Notes closing by any way lets go of the playhead's own anchor.
    assert.match(surf, /createEffect\(\s*notesOpen,\s*\(open\) => \{\s*if \(!open && untrack\(selection\)\?\.kind === "time"\) setSelection\(null\);\s*\},\s*\{ defer: true \},\s*\);/);
    assert.match(surf, /onPressedChange=\{\(on: boolean\) => setNotesBy\(on\)\}/);
    assert.match(surf, /onHide=\{\(\) => setNotesBy\(false\)\}/);
    assert.match(css, /\.dlv-tool-row:not\(:has\(\.dlv-tools>\*,\.dlv-find\)\)\{display:none\}/);
    // The bar's slots are `.dlv-bar-slot` (never sharing `.dlv-slot` with sharedSurface.css) and stay flex boxes.
    assert.match(css, /\n\.dlv-bar-slot\{display:flex;align-items:center;min-width:0\}/);
    // Expanded's chrome polish (itm_01M9YHQ88YQZ78SZJQ7D3Q640Y): the bar 8px clear of the top edge; a resting control on
    // its step, a pressed one a step up, never ringed; the host foot a finger's size on a coarse pointer.
    assert.match(css, /\.dlv-bar\{[^}]*padding:6px var\(--u-gutter\)/, "Iter 1.5: a slim 44px bar, 6px clear of the top edge");
    assert.match(css, /\.dlv-btn,\.dlv-tool,\.dlv-tab\{[^}]*background-color:var\(--u-step\)/);
    assert.match(css, /\.dlv-btn\[aria-pressed=true\],\.dlv-tool\[aria-pressed=true\],\.dlv-tab\[aria-selected=true\]\{background-color:var\(--dlv-on\);color:var\(--u-text\)\}/);
    assert.match(css, /@media \(pointer:coarse\)\{[^@]*\.dlv-host-foot :is\(\.btn,button\)\{min-height:44px;min-width:44px\}/);
    // The state word is never cut to a letter (Step 3 P2): it never shrinks, and on a narrow surface a word at rest is
    // visually hidden but stays the live region; Conflict and Save failed are drawn (instant auto-save: no
    // Unsaved word, no Saving, no unsaved dot anywhere).
    assert.match(css, /\n\.dlv-save\{flex:none;/);
    assert.doesNotMatch(css, /\.dlv-save\{[^}]*(overflow:hidden|flex:0 1000)/);
    assert.match(css, /@container dlv \(max-width:560px\)\{\s*\.dlv-save:not\(\.is-error\):not\(\.is-conflict\):not\(\.is-uploading\),\.dlv:not\(\[data-placement=mobile\]\)>\.dlv-bar \.dlv-save\.is-uploading:not\(\.is-error,\.is-conflict\)\{position:absolute;width:1px;height:1px;[^}]*clip-path:inset\(50%\)/);
    // They give way to one thing: a line under the bar that says the same and cannot be dismissed (`dlv-save-notice`), on a
    // narrow surface and in the one bar of a phone on its side. Read out still, never `display:none`; an upload is drawn
    // on a phone. A line that scrolls away with the file never quiets the bar: Markdown's in Preview, a table's on a phone, and a PDF's on its side.
    const said = [...css.matchAll(/\n\s*([^{}\n]*:has\(\.dlv-save-notice\)[^{}\n]*)\{([^}]*)\}/g)].map((m) => [m[1], /position:absolute;width:1px;height:1px;[^}]*clip-path:inset\(50%\)/.test(m[2])]);
    assert.deepEqual(said, [
      ['.dlv:has(.dlv-save-notice):not([data-placement=mobile][data-adapter="builtin.data"]):not(:has(.dla-md:not([data-editing])))>.dlv-bar .dlv-save:is(.is-error,.is-conflict):not(.is-uploading)', true],
      ['.dlv[data-placement=mobile][data-short-wide=true]:not([data-adapter="builtin.pdf"],[data-adapter="builtin.data"]):has(.dlv-save-notice):not(:has(.dla-md:not([data-editing])))>.dlv-bar .dlv-save:is(.is-error,.is-conflict):not(.is-uploading)', true],
    ]);
    for (const [rule] of [...css.matchAll(/[^{}\n]*\.dlv-save:not\(\.is-error[^{}\n]*\{[^}]*clip-path/g), ...read("deliverables/adapters/adapters.css").matchAll(/[^{}\n]*\.dlv-save:not\(\.is-error[^{}\n]*\{[^}]*clip-path/g)]) assert.match(rule, /\.is-uploading/, `an upload's progress is drawn: ${rule}`);
    // Every Conflict and Save failed line an editor draws is marked, and nothing that can be dismissed is.
    const marked = (p) => read(p).split("dlv-save-notice").length - 1;
    assert.match(read("deliverables/adapters/editChrome.tsx"), /<p class="dlv-notice dla-edit-notice dlv-save-notice" role="alert">\s*<span>\{EDIT_WORDS\.conflict\}/);
    assert.match(read("deliverables/adapters/editChrome.tsx"), /class=\{\["dlv-notice dla-edit-notice", \{ "dlv-save-notice": props\.edit\.failed\(\) \}\]\}/);
    assert.match(read("deliverables/office/OfficeView.tsx"), /class="dlv-notice dlv-office-conflict dlv-save-notice"/);
    assert.match(read("deliverables/office/OfficeView.tsx"), /\{ "dlv-office-failed": failed\(\), "dlv-save-notice": failed\(\) \}/);
    assert.match(read("deliverables/pdf/PdfEditToolbar.tsx"), /<Show when=\{c\.conflict\(\)\}>\s*<p class="dlv-notice pdfe-notice dlv-save-notice"/);
    assert.match(read("deliverables/pdf/PdfEditToolbar.tsx"), /<Show when=\{!c\.conflict\(\) && c\.saveError\(\)\}>\s*<p class="dlv-notice pdfe-notice dlv-save-notice"/);
    assert.match(read("deliverables/adapters/PdfAdapter.tsx"), /\n {2}id: "builtin\.pdf",/, "the PDF's own name, as the surface carries it (`data-adapter`)");
    assert.match(read("deliverables/adapters/DataGridAdapter.tsx"), /\n {2}id: "builtin\.data",/, "and a table's");
    // A conflict's two ways out are pills, as Retry is; a line that can be dismissed, or waits, keeps its quiet links.
    for (const [p, mine, drop] of [["deliverables/adapters/editChrome.tsx", "props\\.edit\\.downloadMine\\(\\)", "props\\.edit\\.discard\\(\\)"], ["deliverables/office/OfficeView.tsx", "downloadMine", "discard\\(\\)"], ["deliverables/pdf/PdfEditToolbar.tsx", "c\\.downloadMine\\(\\)", "c\\.discard\\(\\)"]])
      assert.match(read(p), new RegExp(`dlv-save-notice" role="alert">(?:(?!</p>)[\\s\\S])*class="dlv-retry"[^\\n]*${mine}\\}>(?:(?!</p>)[\\s\\S])*class="dlv-retry" onClick=\\{\\(\\) => void ${drop}\\}>`), p);
    assert.match(css, /\n\.dlv-save-notice \.dlv-notice-actions\{gap:8px\}/);
    // A workbook's on a phone on its side is one row for both of its lines (measured: deliverables-pill-faces-browser.test.mjs).
    assert.match(css, /\n\.dlv\[data-short-wide=true\] \.dlv-office>\.dlv-notice:is\(\.dlv-office-failed,\.dlv-office-conflict\)\{flex-wrap:nowrap;min-height:44px;padding-block:0\}/);
    // The row of sheet tabs: its own scroll, a fade where it has more, and the clearances its tab in view is brought in by,
    // the one with Add sheet and More after the plain one it outranks (measured: deliverables-pill-faces-browser.test.mjs).
    assert.match(css, /\n\.dlv-sheet-foot \.dlv-tabs\{padding:0;border:0;overscroll-behavior-x:contain\}/);
    const at = [".dlv-sheet-foot .dlv-tabs{--_s:0px;--_e:0px;scroll-padding-inline:18px 26px;", ".dlv-sheet-foot .dlv-tabs[data-scrolled]{--_s:24px}", ".dlv-sheet-foot .dlv-tabs[data-more]:not(:has(>.dlv-tab-more)){--_e:32px}", ".dlv-sheet-foot .dlv-tabs:has(>.dlv-tab-more){scroll-padding-inline-end:94px}"].map((r) => css.indexOf(r));
    assert.ok(at.every((n, i) => n > (at[i - 1] ?? 0)), `in this order: ${at}`);
    // It is scrolled for another name in view alone, never for the workbook read again, and never the page with it.
    const editor = read("deliverables/office/SpreadsheetEditor.tsx");
    assert.match(editor, /const tabInView = createMemo\(\(\) => sheets\(\)\.find\(\(s\) => s\.index === active\(\)\)\?\.name \?\? null\);\s*createEffect\(\s*\(\) => \[tabsEl\(\), tabInView\(\)\] as const,/);
    assert.doesNotMatch(editor.slice(editor.indexOf("const tabInView"), editor.indexOf("const tabInView") + 700).replace(/\/\/.*/g, ""), /scrollIntoView/);
    // A PDF's copy that could not be made in a conflict: the line still says what is wrong with the file.
    assert.match(read("deliverables/pdf/pdfEditController.ts"), /get keepCopyFailedNewer\(\) \{ return "There's a newer version of this PDF, and yours couldn't be downloaded\."/);
    assert.match(read("deliverables/pdf/pdfEditController.ts"), /inConflict \? PDF_EDIT_WORDS\.keepCopyFailedNewer : PDF_EDIT_WORDS\.keepCopyFailed/);
    // The name starts in one place on a phone at rest and with an edit: no gap of the slot's own comes or goes.
    assert.match(css, /\n {4}\.dlv-bar>\.dlv-bar-slot\[data-slot=left\],\.dlv-bar:has\(>\.dlv-bar-slot>\.dlv-head-btn\)\{gap:0\}/);
    assert.doesNotMatch(css, /:has\([^{}]*\.dlv-tool-group\)>\.dlv-bar-slot\[data-slot=left\]\{gap/);
    assert.deepEqual([marked("deliverables/office/OfficeView.tsx"), marked("deliverables/pdf/PdfEditToolbar.tsx")], [2, 2]);
    // The proposals' pill is put away only where Version history lists them, for Undo and Redo as a group (never a PDF's
    // Edit, alone in the same place), a way back to the head or an upload; and `Rev N` says in its name that one waits.
    assert.match(css, /\.dlv\[data-placement=mobile\]>\.dlv-bar:not\(:has\(\.dlv-sig-btn\)\):has\(\.dlv-nav-tools \.dlv-tool-group,\.dlv-head-btn\) \.dlv-proposal-pill\[data-listed\]\{display:none\}/);
    // For an upload, wherever a phone's bar draws its words (560px), beside Undo and Redo.
    const upload = String.raw`\.dlv\[data-placement=mobile\]>\.dlv-bar:not\(:has\(\.dlv-sig-btn\)\):has\(\.dlv-save\.is-uploading\)`;
    assert.match(css, new RegExp(String.raw`@container dlv \(max-width:560px\)\{(?:[^{}]*\{[^{}]*\})*\s*${upload} \.dlv-nav-tools \.dlv-tool-group,${upload} \.dlv-proposal-pill\[data-listed\]\{display:none\}`));
    // And for a table's Conflict or Save failed, which a phone's bar always draws: as wide as it draws them (560px).
    assert.match(css, /@container dlv \(max-width:560px\)\{(?:[^{}]*\{[^{}]*\})*\s*(?:\/\*[^*]*\*\/\s*)?\.dlv\[data-placement=mobile\]\[data-adapter="builtin\.data"\]>\.dlv-bar[^{}]* \.dlv-proposal-pill\[data-listed\]\{display:none\}/);
    assert.match(css, /\n {2}\.dlv\[data-placement=mobile\]\[data-adapter="builtin\.data"\]>\.dlv-bar:not\(:has\(\.dlv-sig-btn\)\):has\(\.dlv-save:is\(\.is-error,\.is-conflict\)\) \.dlv-proposal-pill\[data-listed\]\{display:none\}/);
    // And on a phone on its side, for the same words beside a file's tools and the steps between files.
    assert.match(css, /\n {2}\.dlv\[data-placement=mobile\]\[data-short-wide=true\]>\.dlv-bar\[data-steps\]:has\(\.dlv-tools>\*\)[^{}]*:has\(\.dlv-save:is\(\.is-error,\.is-conflict\)\) \.dlv-rev-btn~\.dlv-proposal-pill\[data-listed\]\{display:none\}/);
    // And in the bar of a small window or a wide Side Panel (600 to 699px), for a word that needs the member or an upload's.
    assert.match(css, /@container dlv \(min-width:600px\) and \(max-width:699px\)\{\s*\.dlv:not\(\[data-placement=mobile\]\)>\.dlv-bar:not\(:has\(\.dlv-sig-btn\)\):has\(\.dlv-save:is\(\.is-error,\.is-conflict,\.is-uploading\)\) \.dlv-proposal-pill\[data-listed\]\{display:none\}\s*\}/);
    assert.equal([...css.matchAll(/\.dlv-proposal-pill(?:\[[^\]]*\]|[.:][\w-]+)*\{display:none\}/g)].length, 6, "nowhere else");
    assert.match(css, /\n\.dlv-save:is\(\.is-conflict,\.is-error\)\{color:var\(--u-text\);font-weight:500\}/);
    assert.doesNotMatch(css, /is-unsaved|dlv-save-tool|dlv-save-busy/);
    // What a rule only asks for (`:has(.dlv-save.is-error) .dlv-sig-n`) is not what it hides.
    assert.doesNotMatch(css.replace(/:has\((?:[^()]|\([^()]*\))*\)/g, ""), /\.dlv-save[^{]*\{[^}]*display:none/);
    // Controls on a panel step up from it, hover and pressed included, in Dark and Light; a selected note's buttons too.
    assert.match(css, /\.dlv :is\(\.dlv-banner,[^)]*\)\{--u-step:var\(--u-control\);--dlv-over:color-mix\(in srgb,var\(--u-text\) 6%,var\(--u-control\)\);--dlv-on:color-mix\(in srgb,var\(--u-text\) 12%,var\(--u-control\)\)\}/);
    assert.match(css, /html\[data-mode="paper"\] \.dlv :is\(\.dlv-banner,[^)]*\)\{--dlv-over:/);
    assert.match(css, /\n\.dlv-note\.is-selected \.dlv-btn\{--u-step:var\(--u-control\);--dlv-over:color-mix\(in srgb,var\(--u-text\) 6%,var\(--u-control\)\)\}/);
    assert.match(css, /html\[data-mode="paper"\] \.dlv \.dlv-note\.is-selected \.dlv-btn\{--dlv-over:color-mix\(in srgb,var\(--u-text\) 14%,var\(--u-ground\)\)\}/);
    assert.match(css, /\.dlv-notes \.dlv-note\.is-selected \.dlv-btn\{--u-step:var\(--u-panel\)\}/);
    assert.match(surf, /<R \{\.\.\.chromeCtx\(\)\} \/>/, "the kind's own row");
    assert.match(surf, /data-nav=\{adapterNav\(\)\?\.at\}/);
  });

  test("P2-7: every move that unmounts the file runs the close steps; unsaved Office edits are saved first", () => {
    assert.match(surf, /if \(placementCloses\(props\.placement, p\) && !\(await closeSteps\(\)\)\) return;/);
    assert.match(surf, /props\.closeCheck\?\.\(closeSteps\);/);
    // Close and a step close nothing where the host keeps the mount (#59658), and go through the steps where it does not.
    assert.match(surf, /if \(!props\.closeKeeps && !\(await closeSteps\(\)\)\) return;\s*props\.onClose\?\.\(\);/);
    assert.match(surf, /if \(!among\?\.keeps && !\(await closeSteps\(\)\)\) return;\s*props\.siblings\?\.onStep\(dir, by\);/);
    for (const host of ["asks/AskPin.tsx", "asks/NoticeView.tsx"]) {
      const s = code(read(host));
      assert.match(s, /const escape = async \(\) => \{\s*if \(expanded\(\)\) return collapse\(\);\s*if \(check && !\(await check\(\)\)\) return;\s*back\(\);/, host);
    }
    assert.match(office, /const unguard = host\?\.guardClose\?\.\(guard\);/);
  });

  test("P2-8: no derived asset (a table view, a model's GLB) is offered while nothing makes one, and no Office session opens", () => {
    assert.doesNotMatch(view, /officeSession|office_session/);
    // Nor is there anything to ask with: a button that does nothing (#57860 P2-A), a prop no host passes (#58360).
    for (const f of ["DeliverableView.tsx", "DeliverableSurface.tsx", "adapterContract.ts", "adapters/types.ts", "adapters/Model3dAdapter.tsx", "adapters/DataGridAdapter.tsx"])
      assert.doesNotMatch(read(`deliverables/${f}`), /TierUpgrade/, f);
  });

  test("shots: the pin keeps the column's width, the Files reader its height, a narrow bar its room", () => {
    // A size container gives its box no width of its own: the pin's box takes the column's (ask, notice).
    assert.doesNotMatch(read("asks/AskPin.tsx") + read("asks/NoticeView.tsx"), /class="akp"/, "never the ask's project chip (asks-focus.css)");
    assert.match(read("asks/ask-view.css"), /\.akpin\{display:grid;grid-template-columns:minmax\(0,1fr\);gap:8px;width:100%;min-width:0;/);
    assert.match(read("asks/ask-view.css"), /\.akp-file\{width:100%;min-width:0;height:clamp/);
    // The pin is a panel, the file in it the ground: each says its surface with its step, or a track's choice made has no fill in Light.
    assert.match(read("asks/ask-view.css"), /\.akp-file\[data-placement="panel"\]\{--_well-r:calc\(var\(--u-r-panel\) - 4px\);--u-surf:var\(--u-panel\);--u-step:var\(--u-control\);/);
    assert.match(read("asks/ask-view.css"), /\.akp-file\[data-placement="panel"\] \.dlv-body\{--u-surf:var\(--u-ground\);--u-step:var\(--u-control-g\);[^}]*;background:var\(--u-ground\)\}/);
    // While its files are read, and when the read failed, the pin's place is that same panel, never a box with a line round it.
    const place = read("asks/ask-view.css").match(/\.akp-wait,\.akp-fail\{([^}]*)\}/)?.[1] ?? "";
    assert.match(place, /background:var\(--u-panel\);--surf:var\(--u-panel\);--step:var\(--u-control\)/);
    assert.doesNotMatch(place, /border:|outline|box-shadow/);
    // The reader is one stretching row, never an auto row that leaves the surface its bar's 45px.
    const fx = read("design/files-explorer.css");
    assert.match(fx, /\.fx-read \{\s*display: grid;[^}]*grid-template-rows: minmax\(0, 1fr\);/);
    assert.match(fx, /\.fx-split \{\s*display: grid;\s*grid-template-columns: minmax\(0, 1fr\);\s*grid-auto-rows: minmax\(0, 1fr\);/);
    // Under 880px of surface: Show beside the thread moves to More, Notes keeps its count (5.6).
    assert.match(surf, /props\.canShowBeside && !narrow\(\)\}>/);
    assert.match(surf, /const offersBesideRow = \(\) => narrow\(\) && chrome\(\)\.right\.includes\("placement"\) && !!props\.onPlacementChange && !!props\.canShowBeside;/);
    assert.match(surf, /<Show when=\{offersBesideRow\(\)\}>\s*<MenuItem class="mi" value="panel"/);
  });

  test("#12964: a file beside the thread keeps the pane's gutter floor, never 0px", () => {
    // thread-lineage.css loads after sidebar-ux.css: a 0px floor here put the column flush against the sidebar's rule.
    const css = read("thread/thread-lineage.css");
    assert.match(css, /\.app\.r27:not\(\.phn\)>\.th\.pane\[data-dl="beside"\]\{padding-inline:max\(var\(--u-gutter,16px\),/);
    assert.doesNotMatch(css, /data-dl="beside"\]\{padding-inline:max\(0px/);
  });

  test("P2-9: Compare says a refusal", () => {
    assert.match(surf, /<Show when=\{props\.placement === "compare" && refusal\(\)\}>/);
  });

  test("minors: proposals, Find, the words", () => {
    const prop = revision({ id: "rev_4", seq: 4, state: "proposed", parents: ["rev_3"], actor: AGENT });
    // superseded_by goes with supersede alone.
    assert.deepEqual(notes.planResolveProposal(prop, "accept", "rev_5").args, { revision: "rev_4", decision: "accept" });
    assert.deepEqual(notes.planResolveProposal(prop, "reject", "rev_5").args, { revision: "rev_4", decision: "reject" });
    // Keep mine supersedes by the member's own merge of it, else rejects.
    const merge = revision({ id: "rev_5", seq: 5, parents: ["rev_3", "rev_4"], state: "committed" });
    assert.equal(notes.supersederOf(prop, [merge, prop]), "rev_5");
    assert.equal(notes.supersederOf(prop, [revision({ id: "rev_5", seq: 5, parents: ["rev_3"] })]), undefined);
    // A stale pin on a committed revision says nothing about a fresh proposal in view.
    const stalePin = { deliverable: "del_1", revision: "rev_2", name: "x", media_type: "x", is_stale: true, pinned_state: "committed", moved_by: AGENT };
    const b = notes.proposalBanner({ viewing: prop, headRevision: "rev_3", headSeq: 3, proposedCount: 1, pin: stalePin, me: ME });
    assert.equal(b.canAccept, true);
    // Keyed on a memo of the revision's id (`#15244`): a record read again with the same id never offers Ask again anew.
    assert.match(surf, /const revisionId = createMemo\(\(\) => props\.revision\?\.id \?\? ""\);\s*createEffect\(\s*revisionId,\s*\(\) => \{\s*setAskedAgain\(false\);/);
    // Find: offsets never shift, and each surface paints its own.
    assert.equal(find.foldCase("İx").length, "İx".length);
    assert.deepEqual(find.findMatches(["İstanbul İstanbul"], "stanbul"), [{ piece: 0, start: 1, end: 8 }, { piece: 0, start: 10, end: 17 }]);
    assert.match(surf, /clearFind\(findKey\)/);
    // Words (12.1, 5.2, 5.4).
    assert.match(surf, /return by \? `Rev \$\{r\.seq\}, gave way to rev \$\{by\.seq\}` : `Rev \$\{r\.seq\}, gave way`;/);
  });
});

// ------------------------------------------------------------------------- Part D: a comment on the whole notice

describe("a comment on a notice as a whole, back to the thread that posted it (#25900 Part D)", () => {
  test("the thread reads what it is about, then the words", async () => {
    const [c] = await loadMany(["asks/noticeComment"]);
    assert.equal(c.formatNoticeComment({ title: "The Q4 budget is final", comment: "  Ship it.  " }), 'Comment on notice "The Q4 budget is final":\n\nShip it.');
    assert.equal(c.formatNoticeComment({ title: "Budget  is\nfinal", deliverableName: "Q4 budget.xlsx", comment: "Round the totals." }), 'Comment on notice "Budget is final", file "Q4 budget.xlsx":\n\nRound the totals.');
    assert.equal(c.formatNoticeComment({ title: " ", deliverableName: " ", comment: "Hi" }), "Comment on a notice:\n\nHi");
  });

  test("one field: Comment opens it, Escape folds it alone, a failed send keeps the words, the notice stays", () => {
    const box = code(read("asks/NoticeCommentBox.tsx"));
    assert.match(box, /placeholder="Add a comment…"/);
    assert.match(box, />\s*Comment\s*</);
    // Sent at once (Wave Instant-Client, #33256): the field folds in the same press, so nothing is sent twice; none of nothing.
    assert.match(box, />\s*Send\s*</);
    assert.match(box, /disabled=\{!c\.draft\(\)\.trim\(\)\}/, "none of nothing");
    assert.match(box, /c\.setDraft\(""\);\s*fold\(\);\s*toast\("Sent to thread"\);\s*sent\.catch\(/, "folded and said before the hub answers");
    // Escape is taken on the window first (capture), so neither the sheet nor Notice Focus hears it; focus back to Comment.
    assert.match(box, /window\.addEventListener\("keydown", onEscape, true\)/);
    assert.match(box, /e\.stopImmediatePropagation\(\);\s*fold\(\);/);
    assert.match(box, /queueMicrotask\(\(\) => c\.trigger\.el\?\.focus\(\)\)/);
    assert.match(box, /e\.key === "Enter" && \(e\.metaKey \|\| e\.ctrlKey\)/);
    // Sent: cleared, folded, a toast; failed: the words kept and the error said in place.
    assert.match(box, /c\.setDraft\(""\);\s*fold\(\);\s*toast\("Sent to thread"\);/);
    assert.match(box, /catch \(e\) \{[\s\S]*?setError\(/);
    assert.doesNotMatch(box, /catch \(e\) \{[^}]*setDraft/, "a failure never clears the words");
    assert.doesNotMatch(box, /dismissNotice|note_send_batch|note_add/, "never dismisses the notice, never touches the file's notes");
  });

  test("on both notices, only where a thread posted it", () => {
    const sheet = code(read("asks/NoticeDetailSheet.tsx"));
    // Comment, and its field under the words, wherever the reply line is not (`asks_notices_ux_v2`, or a past notice).
    assert.match(sheet, /const replies = createMemo\(\(\) => hasFeature\("asks_notices_ux_v2"\) && !past\(\) && !!from\.opens\(\)\);/);
    assert.match(sheet, /<Show when=\{from\.opens\(\)\}>[\s\S]*?<Show when=\{!replies\(\)\}>\s*<CommentButton comment=\{comment\} class="u-btn" \/>/);
    assert.match(sheet, /<NoticeCommentBox line [^>]*thread=\{from\.opens\(\)!\} [^>]*notice=\{id\}/);
    assert.match(sheet, /<Show when=\{!replies\(\) && comment\.open\(\) && from\.opens\(\)\}>\s*\{\(x\) => <NoticeCommentBox comment=\{comment\} thread=\{x\(\)\}/);
    const view = code(read("asks/NoticeView.tsx"));
    // Offered, the page's own foot has the reply line, always there; a file's foot over the window has Comment and its field.
    assert.match(view, /<Show when=\{here && line && replies\(\) && fromThread\(\)\}>\s*\{\(t\) => <NoticeCommentBox line /);
    assert.match(view, /<Show when=\{here && fromThread\(\) && !\(line && replies\(\)\)\}>\s*<CommentButton comment=\{comment\} \/>/);
    assert.match(view, /<Show when=\{here && !line && comment\.open\(\) && fromThread\(\)\}>/);
    // Refused words are kept by notice, so both name it: sent from the sheet, they come back in Notice Focus (#57802).
    assert.match(sheet, /<NoticeCommentBox [^>]*notice=\{str\(n\(\)\?\.id\) \|\| undefined\}/);
    assert.match(view, /<NoticeCommentBox [^>]*notice=\{props\.id\}/);
    assert.match(view, /foot=\{placementOf\(id\) !== "panel" \? actions\(true\) : undefined\}/);
    // The page's foot: the phone's tray box (the one file's Send, `trayMount`), then the actions, in the column.
    assert.match(view, /<footer class="akn-foot">\s*<div class="akn-tray" ref=\{\(el\) => setTrayMount\(el\)\} \/>\s*<Show when=\{v2\(\)\} fallback=\{actions\(!opened\(\)\)\}>\s*<div class="akn-bar" ref=\{\(el\) => \(footBar = el\)\} style=\{\{ "min-height": opened\(\) \? `\$\{footHeld\(\)\}px` : undefined \}\}>\s*\{actions\(!opened\(\), true\)\}\s*<\/div>\s*<\/Show>\s*<\/footer>/);
    assert.match(view, /trayMount=\{trayHere\(id\) \? trayMount\(\) : null\}/);
    assert.match(view, /const trayHere = \(id: string\) => phone\(\) && !many\(\) && placementOf\(id\) === "panel";/);
    const css = read("asks/notice-sheet.css");
    assert.match(css, /@media \(pointer: coarse\) \{\s*\.nc-acts :is\(\.btn, \.u-btn\) \{\s*min-height: 44px;\s*min-width: 44px;/);
  });
});

// ------------------------------------------------------------- instant auto-save: in-place self-save adoption (#43660)

describe("instant auto-save: the surface takes its own save's revision in place", () => {
  const d = deliverable({ head_revision: "rev_4" });
  const cur = revision({ id: "rev_3", seq: 3 });
  const mine = revision({ id: "rev_4", seq: 4, sha256: "b".repeat(64) });

  test("ownSaveMatches: by the save's revision id, else (its answer not back yet) by its bytes", () => {
    assert.equal(surface.ownSaveMatches([{ version: "rev_4", sha256: null }], mine, cur, d), true);
    assert.equal(surface.ownSaveMatches([{ version: null, sha256: "b".repeat(64) }], mine, cur, d), true, "before the answer: its bytes");
    assert.equal(surface.ownSaveMatches([], mine, cur, d), false, "nothing saved here: another's commit");
    assert.equal(surface.ownSaveMatches([{ version: "rev_9", sha256: "b".repeat(64) }], mine, cur, d), false, "an id said wins over bytes");
    assert.equal(surface.ownSaveMatches([{ version: null, sha256: "c".repeat(64) }], mine, cur, d), false, "other bytes: someone else's");
  });

  test("ownSaveMatches: never an older revision, a proposal, the one in view, or one that is not the head", () => {
    const own = [{ version: "rev_4", sha256: "b".repeat(64) }];
    assert.equal(surface.ownSaveMatches(own, mine, mine, d), false, "already in view");
    assert.equal(surface.ownSaveMatches(own, { ...mine, state: "proposed" }, cur, d), false);
    assert.equal(surface.ownSaveMatches(own, mine, cur, deliverable({ head_revision: "rev_5" })), false, "not the head");
    assert.equal(surface.ownSaveMatches([{ version: null, sha256: cur.sha256 }], revision({ id: "rev_1", seq: 1 }), cur, deliverable({ head_revision: "rev_1" })), false, "an older seq is never taken");
    assert.equal(surface.ownSaveMatches(own, null, cur, d), false);
  });

  test("ownSaveMatches: a squashed autosave (a new id at the same number) is taken in place, by its id or its bytes", () => {
    // The hub replaced rev_2 with rev_3 in its slot: seq 2 → seq 2.
    const d2 = deliverable({ head_revision: "rev_3" });
    const was = revision({ id: "rev_2", seq: 2, sha256: "a".repeat(64) });
    const now = revision({ id: "rev_3", seq: 2, sha256: "b".repeat(64) });
    assert.equal(surface.ownSaveMatches([{ version: "rev_2", sha256: "a".repeat(64) }, { version: "rev_3", sha256: "b".repeat(64) }], now, was, d2), true, "by its id");
    assert.equal(surface.ownSaveMatches([{ version: "rev_2", sha256: "a".repeat(64) }, { version: null, sha256: "b".repeat(64) }], now, was, d2), true, "in flight: by its bytes");
    assert.equal(surface.ownSaveMatches([{ version: "rev_2", sha256: "a".repeat(64) }], now, was, d2), false, "another tab's save at the same number");
    assert.equal(surface.ownSaveMatches([{ version: "rev_3", sha256: null }], now, was, deliverable({ head_revision: "rev_4" })), false, "not the head");
    // A lower number is refused still, this mount's own save or not.
    const back = revision({ id: "rev_1", seq: 1, sha256: "a".repeat(64) });
    assert.equal(surface.ownSaveMatches([{ version: "rev_1", sha256: null }], back, now, deliverable({ head_revision: "rev_1" })), false);
    assert.equal(surface.ownSaveMatches([{ version: null, sha256: "a".repeat(64) }], back, now, deliverable({ head_revision: "rev_1" })), false);
  });

  test("ownSaveMatches: a late read of the save the one in view replaced never takes the mount back", () => {
    const older = `rev_${"01MAD7".padEnd(26, "0")}`;
    const newer = `rev_${"01MAD8".padEnd(26, "0")}`;
    const own = [{ version: older, sha256: null }, { version: newer, sha256: null }];
    const at = (id) => revision({ id, seq: 2 });
    assert.equal(surface.ownSaveMatches(own, at(newer), at(older), deliverable({ head_revision: newer })), true);
    assert.equal(surface.ownSaveMatches(own, at(older), at(newer), deliverable({ head_revision: older })), false);
  });

  test("a dismissal is never laid back to the save a squash replaced, stored or not", async () => {
    const older = `rev_${"01MAD7".padEnd(26, "0")}`;
    const newer = `rev_${"01MAD8".padEnd(26, "0")}`;
    const kept = new Map();
    let full = false;
    const before = globalThis.localStorage;
    globalThis.localStorage = {
      getItem: (k) => kept.get(k) ?? null,
      setItem: (k, v) => {
        if (full) throw new Error("full");
        kept.set(k, String(v));
      },
    };
    try {
      const [a] = await loadMany(["deliverables/returnedEdits"]);
      const [b] = await loadMany(["deliverables/returnedEdits"]);
      // This tab's dismissal of the older save was refused by a full store; another tab then dismissed the newer one.
      full = true;
      a.markEditsReturned("del_1", older, 2);
      full = false;
      b.markEditsReturned("del_1", newer, 2);
      a.markEditsReturned("del_2", "rev_1", 1);
      assert.deepEqual(a.returnedRevision("del_1"), { revision: newer, seq: 2 });
      assert.deepEqual(new Map(JSON.parse(kept.get("pill.dlv.returned"))).get("del_1"), { revision: newer, seq: 2 });
      // Dismissed late in a tab still on the older save: the newer one's stands. The other way round, it moves on.
      a.markEditsReturned("del_1", older, 2);
      assert.deepEqual(a.returnedRevision("del_1"), { revision: newer, seq: 2 });
      b.markEditsReturned("del_3", older, 2);
      b.markEditsReturned("del_3", newer, 2);
      assert.deepEqual(b.returnedRevision("del_3"), { revision: newer, seq: 2 });
    } finally {
      if (before === undefined) delete globalThis.localStorage;
      else globalThis.localStorage = before;
    }
  });

  test("the surface adopts without a remount: the canvas key stays, the revision and address move", () => {
    const s = code(read("deliverables/DeliverableSurface.tsx"));
    assert.match(s, /type Mounted = \{ key: string; at: string; adapter: DeliverableAdapter;/);
    assert.match(s, /setMounted\(\{ \.\.\.cur, at: next\.key, revision: next\.revision, fileUrl: next\.fileUrl \}\);/, "adoptOwn keeps cur.key");
    assert.match(s, /const stepNow = mountStep\(cur\.at, next\.key, untrack\(saveState\)\);\s*if \(stepNow !== "keep" && isOwn\(cur, next\)\) adoptOwn\(cur, next\);/);
    // A held revision turns out to be our own once the save's answer is back: taken in place, not remounted.
    assert.match(s, /\(\) => \[held\(\), saveState\(\), ownSaves\(\)\] as const,[\s\S]*?if \(isOwn\(cur, h\)\) adoptOwn\(cur, h\);\s*else if \(!isDirty\(state\)\) remount\(h\);/);
    assert.match(s, /const remount = \(next: Mounted\) => \{[\s\S]*?setOwnSaves\(\[\]\);/, "cleared on every remount");
    assert.match(s, /if \(!detail\?\.reset\) noteOwnSave\(detail\?\.version, detail\?\.sha256\);/);
    // The adapters save through the surface's own sink: the revision is known for its own the moment the hub commits
    // it (before the host's read moves the head), so the editor never turns read only on its own save.
    assert.match(s, /get saveSink\(\) \{\s*return ownSink\(\);/);
    assert.match(s, /onCommitted: \(saved\) => \{\s*noteOwnSave\(saved\.version, saved\.sha256\);/);
    assert.match(s, /return !ownSaves\(\)\.some\(\(o\) => o\.version === head\);/);
    assert.doesNotMatch(s, /save\(\)\?\.state === "saving" \|\| ownSaves/, "never keyed on the save word (no loop through it)");
    assert.match(read("deliverables/DeliverableView.tsx"), /const out = await inner\.save\(bytes, info\);\s*(\/\/[^\n]*\n\s*)*info\.onCommitted\?\.\(out\);/);
    assert.match(s, /<For each=\{\[mounted\(\)\.key\]\}>/, "the canvas is still mounted per key");
    // No held banner flashing while our own save lands; no Saved flicker; the error class and beforeunload guard.
    assert.match(s, /<Show when=\{saveState\(\) !== "saving" \? held\(\) : null\}>/);
    assert.doesNotMatch(s, /savedJustNow|SAVED_SHOWN_MS/);
    assert.match(s, /class=\{\["dlv-save", stateClass\(saveState\(\), failed\(\)\), uploading\(\) !== null && "is-uploading"\]\}/);
    // Step 4 M8 + P2-3: the listener is attached only while something could be lost (a save out, failed, a conflict,
    // or staged PDF redactions, which never save by themselves); a clean card adds none.
    assert.match(s, /const mayLose = createMemo\(\(\) => \{\s*const st = saveState\(\);\s*const d = save\(\)\?\.detail;\s*return st === "saving" \|\| st === "conflict" \|\| failed\(\) \|\| !!d\?\.stagedRedactions \|\| !!d\?\.openDraft;\s*\}\);/);
    assert.match(s, /createEffect\(mayLose, \(on\) => \{\s*if \(!on\) return;\s*window\.addEventListener\("beforeunload", beforeUnload\);\s*return \(\) => window\.removeEventListener\("beforeunload", beforeUnload\);/);
    assert.match(read("deliverables/adapterContract.ts"), /stagedRedactions\?: boolean;/);
  });

  test("Step 4 P1-1: every remount draws a fresh canvas, even back to the revision a mount opened with", () => {
    const s = code(read("deliverables/DeliverableSurface.tsx"));
    // A mount that took its own save in place keeps its first key; picking that first revision again must remount.
    assert.match(s, /setMounted\(\{ \.\.\.next, key: `\$\{next\.at\}#\$\{\+\+generation\}` \}\);/);
    assert.match(s, /const stepNow = mountStep\(cur\.at, next\.key, untrack\(saveState\)\);/, "steps compare revisions, never render keys");
    // M1: the held banner no longer asks for a Save that is gone.
    assert.doesNotMatch(s, /Save your edits to open it/);
    assert.match(s, /\{h\(\)\.revision \? `Rev \$\{h\(\)\.revision!\.seq\} is ready\.` : "A newer version is ready\."\}/);
  });

  test("the save sink says the bytes it stored; the contract carries failed and sha256", () => {
    assert.match(read("deliverables/hubBridge.ts"), /return \{ version: typeof out\?\.deliverable\?\.revision === "string" \? out\.deliverable\.revision : null, sha256 \};/);
    const c = read("deliverables/adapterContract.ts");
    assert.match(c, /export const AUTOSAVE_MS = 700;/);
    assert.match(c, /sha256\?: string \| null;/);
    assert.match(c, /failed\?: boolean;/);
    assert.match(read("deliverables/hostContext.ts"), /save: \(bytes: Blob, info: DeliverableSaveInfo\) => Promise<DeliverableSaved>;/);
  });
});

describe("Step 4 addendum (#43660 Design Reads C and D): a failed save in the fault ink, a pill Retry, copy that reassures", () => {
  test("keptWords: the reason, then Your edits are kept here (once)", async () => {
    const C = await load("deliverables/adapterContract");
    assert.equal(C.keptWords("Couldn't upload pricing.ts"), "Couldn't upload pricing.ts. Your edits are kept here.");
    assert.equal(C.keptWords("Couldn't save."), "Couldn't save. Your edits are kept here.");
    assert.equal(C.keptWords("Couldn't save. Your edits are kept here."), "Couldn't save. Your edits are kept here.", "never twice");
    assert.equal(C.keptWords(""), "Your edits are kept here.");
  });

  test("Save failed in the fault ink; Retry a pill on a tone step, a finger's size under a finger", () => {
    const css = read("deliverables/deliverables.css");
    assert.match(css, /\n\.dlv-save\.is-error\{color:var\(--u-fault\)\}/);
    assert.match(css, /\n\.dlv-bar \.dlv-save\.is-error\{color:var\(--u-fault\)\}/);
    assert.match(css, /\n\.dlv-retry\{[^}]*border:0;border-radius:var\(--u-r-pill,999px\);background-color:var\(--u-control\)/);
    assert.match(css, /@media \(pointer:coarse\)\{\.dlv-retry\{--u-clear:6px;min-height:44px;box-sizing:border-box;border:6px solid transparent;background-clip:padding-box\}\}/, "a 32px face in a 44px target");
    for (const [f, re] of [
      ["deliverables/adapters/editChrome.tsx", /class="dlv-retry" onClick=\{\(\) => void props\.edit\.retry\(\)\}/],
      ["deliverables/office/OfficeView.tsx", /class="dlv-retry" onClick=\{retry\}/],
      ["deliverables/pdf/PdfEditToolbar.tsx", /class="dlv-retry" onClick=\{\(\) => void c\.retry\(\)\}/],
    ])
      assert.match(read(f), re, f);
  });

  test("no copy from before instant auto-save: restored, held and the edit limit say what is true now", async () => {
    const W = await load("deliverables/office/refusalWords");
    assert.equal(W.SESSION_WORDS.restored, "Edits restored.");
    assert.equal(W.SESSION_WORDS.held, "Your edits are kept, but couldn't be applied just now.");
    assert.equal(W.SESSION_WORDS.tooMany, "Give it a moment to finish saving before adding more edits.");
  });

  test("the tray counts edits only when a save failed (no 1 edit flicker under a second)", () => {
    assert.equal(surface.trayEdits("unsaved", 1), 0);
    assert.equal(surface.trayEdits("saving", 3), 0);
    assert.equal(surface.trayEdits("unsaved", 3, true), 3);
    assert.match(code(read("deliverables/DeliverableSurface.tsx")), /const pendingEdits = \(\) => trayEdits\(saveState\(\), save\(\)\?\.detail\?\.pendingEdits \?\? 0, failed\(\)\);/);
  });

  test("Design Read A: an Office box still open saves itself; a half-typed formula stays a draft; leaving asks meanwhile", () => {
    const stage = read("deliverables/office/idleStage.ts");
    assert.match(stage, /if \(composing \|\| running \|\| o\.busy\(\)\) return poke\(\);/, "never while an input method composes, never over an edit being applied");
    assert.match(stage, /timer = setTimeout\(run, o\.ms \?\? AUTOSAVE_MS\);/);
    const docs = code(read("deliverables/office/DocumentEditor.tsx"));
    assert.match(docs, /const boxStage = idleStage\(\{/);
    assert.match(docs, /const words = draftNow;\s*if \(!paragraphTextOps\(b\.block_index, b\.text, words\)\.length\) return null;/);
    // Step 4b P1-B: the box is never drawn again under its own stage, so a blur is the person's own, but for one whose
    // paragraph another edit drew anew: that box goes on in the new drawing.
    assert.match(docs, /onBlur=\{\(e\) => \{\s*if \(!editNow \|\| whereNow\(editNow\)\?\.block !== b\.block_index\) return;\s*if \(shownBlocks\.includes\(b\)\) return void commitEdit\(\);\s*editNow = \{ \.\.\.editNow, caret: e\.currentTarget\.selectionStart, end: e\.currentTarget\.selectionEnd \};/);
    assert.doesNotMatch(docs + read("deliverables/office/PresentationEditor.tsx") + read("deliverables/office/SpreadsheetEditor.tsx"), /restaging/);
    assert.match(docs, /const cellStage = idleStage\(\{/);
    const deck = code(read("deliverables/office/PresentationEditor.tsx"));
    assert.match(deck, /const boxStage = idleStage\(\{/);
    assert.match(deck, /const notesStage = idleStage\(\{/);
    const sheet = code(read("deliverables/office/SpreadsheetEditor.tsx"));
    assert.match(sheet, /if \(text\.startsWith\("="\) \|\| text === cd\.held\) return null;/, "a formula is never sent half written");
    assert.match(sheet, /props\.api\.draft\?\.\(cd\.text !== cd\.held\);/);
    const view = code(read("deliverables/office/OfficeView.tsx"));
    assert.match(view, /else if \(draftOpen\) report\("unsaved", \{ pendingEdits: 0, openDraft: true \}\);/);
    assert.match(code(read("deliverables/DeliverableSurface.tsx")), /!!d\?\.stagedRedactions \|\| !!d\?\.openDraft;/);
  });
});

describe("Step 4b (#43660 Review 2): commits after a pause's stage, boxes never drawn again, the hand let go in the app's order", () => {
  test("P1-A: a box's own commit waits for any stage still applying, then reads the session's view", () => {
    const docs = code(read("deliverables/office/DocumentEditor.tsx"));
    assert.match(docs, /pendingCommit = commits\.after\(pendingCommit, \(\) => \{\s*const at = whereNow\(e\);\s*const b = at && blockAt\(at\.block\);/, "a paragraph's commit");
    assert.match(docs, /pendingCommit = commits\.after\(pendingCommit, \(\) => \{\s*const at = whereNow\(e\);\s*const before = at && editableCellText\(liveTable\(at\.block\), at\.row, at\.col\);/, "a cell's commit");
    assert.match(docs, /const blockAt = \(index: number\) => \(liveDoc\(\)\?\.blocks \?\? \[\]\)\.find/, "edits read the session's own view");
    const deck = code(read("deliverables/office/PresentationEditor.tsx"));
    assert.match(deck, /commitRun = commits\.after<void>\(commitRun, \(\) => \{\s*const s = freshSlide\(slideId\);\s*const shape = s \? resolveRef\(s, ref\) : null;/, "a text box's commit");
    assert.match(deck, /commitRun = commits\s*\.after<void>\(commitRun, \(\) => \{\s*const s = freshSlide\(d\.slideId\);/, "notes' commit");
  });

  test("P1-B: the open box's block, shape and notes are held as drawn while it is open", () => {
    const docs = code(read("deliverables/office/DocumentEditor.tsx"));
    // Held only while the box's own words are being applied: a font or a list applied with the box open is drawn at once.
    assert.match(docs, /const open = heldBlock\(\);\s*if \(open !== null\) \{[\s\S]*?if \(was && at >= 0 && next\[at\]\?\.kind === was\.kind\) next = next\.map\(\(b, i\) => \(i === at \? was : b\)\);/);
    assert.match(docs, /const open = heldBlock\(\);\s*const was = open !== null \? shownTables\.get\(open\) : undefined;/);
    // Let go as the box closes (a format closes it first, so a font or a list is drawn from the view as before).
    assert.match(docs, /if \(!v \|\| v\.block !== editNow\?\.block\) setHeldBlock\(null\);/);
    assert.match(docs, /if \(!v \|\| v\.block !== cellNow\?\.block\) setHeldBlock\(null\);/);
    assert.match(docs, /return holdWhile\(props\.api\.stage\("Edit text", ops, entered\)\);/);
    assert.match(docs, /const staged = before === null \? undefined : stageCell\(at!, before, words, entered\);\s*if \(staged\) return holdWhile\(staged\);/);
    const deck = code(read("deliverables/office/PresentationEditor.tsx"));
    assert.match(deck, /const editHit = createMemo<CanvasShape \| null>\(\(prev\) => selHit\(\) \?\? \(editing\(\) \? \(prev \?\? null\) : null\)\);/);
    assert.match(deck, /<Show when=\{editing\(\) && editHit\(\)\}>/);
    assert.match(deck, /value=\{notesShown\(\)\}/, "notes drawn from what was typed, never written over by a stage");
    assert.doesNotMatch(deck, /again\.focus\(/, "a stage never takes the focus back");
    assert.doesNotMatch(read("deliverables/office/SpreadsheetEditor.tsx"), /draftCaret/);
    const stage = read("deliverables/office/idleStage.ts");
    assert.match(stage, /\.catch\(\(\) => undefined\)\s*\.finally\(/, "a stage that fails is never an unhandled rejection");
  });

  test("P2-A: the hand is let go even when the save's answer moved base before the revision arrived", () => {
    const s = read("deliverables/adapters/editSave.ts");
    assert.match(s, /if \(!r \|\| !savedSha \|\| r\.sha256 !== savedSha\) return;[\s\S]*?lastHand\?\.release\(\);\s*lastHand = null;\s*if \(r\.id === base\) return;/);
  });

  test("P2-B: a hidden page stages open boxes without closing them; a page left closes and flushes", () => {
    const view = code(read("deliverables/office/OfficeView.tsx"));
    assert.match(view, /const hasWork = \(\) => !!live && !inConflict && !saveFailed && untrack\(mayEdit\) && \(live\.dirty \|\| draftOpen\);/);
    assert.match(view, /await Promise\.all\(\[\.\.\.stagers\]\.map\(\(f\) => f\(\)\.catch\(\(\) => undefined\)\)\);\s*if \(live\?\.dirty\) void flow\.save\(\{ drafts: false \}\)/);
    assert.match(view, /const onPageHide = \(\) => \{\s*if \(hasWork\(\)\) void flow\.flush\(\);/);
  });
});
