// A slide's text box keeps the look of the words it did not touch (itm_01MB6DZZJATTMV1YNMKKF60634), on the real engine
// (the prebuilt `pill_office_wasm_bg.wasm`) and the real session: the editor's own lines run here (its open, commit,
// pause-save and Escape, `closureOfAll`) and the slide's XML says what came out, run by run.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { loadMany } from "./ts.mjs";
import { closureOf, closureOfAll } from "./office-closure.mjs";
import { rooted, S as Idle, solid } from "./office-commit-race.mjs";
import { zipEntries, zipOf } from "./zip.mjs";

const OFFICE = resolve(dirname(fileURLToPath(import.meta.url)), "../src/deliverables/office");
const WASM = resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm");
const [W, JR, S, O, D] = await loadMany(["deliverables/office/wasmClient", "deliverables/office/opJournal", "deliverables/office/editSession", "deliverables/office/officeOps", "deliverables/office/deckModel"]);

const SLIDE = "ppt/slides/slide1.xml";
const PAUSE = 15;
const settle = (ms = PAUSE * 6) => new Promise((r) => setTimeout(r, ms));

const run = (text, rPr = "") => `<a:r><a:rPr lang="en-US"${rPr}/><a:t>${text}</a:t></a:r>`;
const br = '<a:br><a:rPr lang="en-US"/></a:br>';
const p = (...runs) => `<a:p>${runs.join("")}</a:p>`;
const BOLD = ' b="1"';
const REVENUE = p(run("Revenue", BOLD), run(" by region"));
const TITLE = p(run("Plan", ' sz="2400" b="1"'));

async function engineOf() {
  const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(WASM) });
  const call = async (f) => {
    try {
      return f();
    } catch (e) {
      throw typeof e === "object" && e && "code" in e ? new W.OfficeRefusal(e) : e;
    }
  };
  /** `wait`: what an edit being applied waits for. */
  const gate = { wait: null };
  return {
    glue,
    gate,
    engine: {
      inspectDocument: (bytes) => call(() => glue.inspect_document(bytes)),
      applyOperationsDetailed: async (bytes, batch) => {
        await gate.wait;
        return call(() => glue.apply_operations_detailed(bytes, JSON.stringify(batch)));
      },
    },
  };
}

/** The title's paragraphs in the slide's XML. */
const bodyOf = (bytes) => {
  const xml = zipEntries(bytes).find((e) => e.name === SLIDE).data.toString("utf8");
  const tx = xml.slice(xml.indexOf("<p:txBody>"), xml.indexOf("</p:txBody>"));
  return tx.slice(tx.search(/<a:p[ >]/));
};

/** A blank deck whose title holds `paragraphs`, open in the editor's text box lines. */
async function deckOf(paragraphs) {
  const { glue, gate, engine } = await engineOf();
  const bytes = zipOf(
    zipEntries(Buffer.from(glue.create_blank("pptx"))).map((e) => {
      if (e.name !== SLIDE) return e;
      const xml = e.data.toString("utf8");
      const from = xml.indexOf("<a:p", xml.indexOf("<p:txBody>"));
      return { name: e.name, data: Buffer.from(xml.slice(0, from) + paragraphs + xml.slice(xml.indexOf("</p:txBody>"))) };
    }),
  );
  const m = new Map();
  const storage = { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => m.set(k, v), removeItem: (k) => m.delete(k) };
  const { session } = await S.OfficeEditSession.open(bytes, engine, new JR.OpJournal({ deliverableId: "del_runs", baseRevisionId: "rev_1", baseSha256: "ab".repeat(32) }, storage));
  const said = [];
  const view = {
    live: session,
    disposed: false,
    saveFailed: false,
    draftOpen: false,
    SESSION_WORDS: {},
    untrack: (f) => f(),
    canEdit: () => true,
    markFailed: () => undefined,
    setInFlight: () => undefined,
    say: (t) => said.push(t),
    notice: () => null,
    setNotice: () => undefined,
    redline: () => false,
    flow: { settle: async () => (await box.commit(), await session.quiet()) },
  };
  const api = closureOf("OfficeView.tsx", "let asks = 0;", "/** Open drafts, the save by itself", view, ["stage", "takeBack", "history"]);
  const slide = () => session.view.inspection.deck.slides[0];
  const title = () => slide().shapes[0];
  // A real signal: what one stage holds back must be there for a commit queued right behind it.
  const [pending, setPending] = solid.createSignal({}, { ownedWrite: true });
  const env = {
    props: { api: { busy: () => false, draft: (on) => (view.draftOpen = on), takeBack: api.takeBack } },
    stage: api.stage,
    commitChain: Idle.commitChain,
    idleStage: (o) => rooted(() => Idle.idleStage({ ...o, ms: PAUSE })).out,
    untrack: (f) => f(),
    editingNow: false,
    draftNow: "",
    notesDraft: null,
    formatting: 0,
    setEditing: () => undefined,
    setDraft: () => undefined,
    releaseHold: () => undefined,
    cancelGesture: () => undefined,
    editable: () => true,
    pick: () => undefined,
    stageEl: null,
    requestAnimationFrame: () => 0,
    slide,
    slides: () => [slide()],
    freshSlide: slide,
    sel: () => ({ shapeId: title().shape_id }),
    selShape: title,
    refOf: (slideId, s) => ({ slideId, shapeId: s.shape_id, shapeIndex: s.shape_index }),
    resolveRef: title,
    shapeKey: () => "k",
    shapeById: O.shapeById,
    editorText: D.editorText,
    textCommitOps: D.textCommitOps,
    heldLook: D.heldLook,
    pendingKeyOf: D.pendingKeyOf,
    runLook: D.runLook,
    // Pruned on each new view, as the editor's effect does.
    pending: () => D.prunePending(pending(), [slide()]),
    setPending,
    dropPending: (k) => setPending(({ [k]: _, ...rest }) => rest),
    setFormats: () => undefined,
  };
  const box = closureOfAll(
    "PresentationEditor.tsx",
    [
      ["const startEdit = (shape: ShapeSummary) => {", "/** Of a style, the parts a shape takes"],
      ["const boxStage = idleStage({", "/** The same for speaker notes being typed"],
    ],
    env,
    ["startEdit", "commit", "dropEdit", "syncDraft", "boxStage"],
  );
  const type = (text) => {
    env.draftNow = text;
    box.syncDraft();
    box.boxStage.poke();
  };
  return {
    session,
    said,
    title,
    stage: api.stage,
    history: api.history,
    /** The pause's save, left being applied until what it gives back is called. */
    saving: async (text) => {
      let land;
      gate.wait = new Promise((done) => (land = () => ((gate.wait = null), done())));
      type(text);
      void box.boxStage.now();
      await settle(0);
      return land;
    },
    drop: () => box.dropEdit(),
    /** Run styles set on the shape while it is empty. */
    hold: (look) => setPending((m) => ({ ...m, [D.pendingKeyOf(slide().slide_id, title())]: look })),
    body: () => bodyOf(session.view.bytes),
    open: () => box.startEdit(title()),
    type,
    /** Typed, and the pause's save landed. */
    pause: async (text) => (type(text), await settle()),
    /** The page hidden: what the box holds, saved now. */
    now: () => box.boxStage.now(),
    draft: () => view.draftOpen,
    commit: () => box.commit(),
    escape: async () => (box.dropEdit(), await box.commit()),
  };
}

/** A body's runs, paragraph by paragraph: the words, and `*` for bold; runs side by side in one look read as one. */
const looks = (body) =>
  body
    .split("</a:p>")
    .slice(0, -1)
    .map((para) => {
      const out = [];
      for (const [, br, attrs, text] of para.matchAll(/<a:(?:(br)\b|r>(?:<a:rPr([^>]*)>)?[\s\S]*?<a:t>([^<]*))/g)) {
        const look = br ? "|" : / b="1"/.test(attrs ?? "") ? "*" : "";
        const last = out.at(-1);
        if (!br && last && last[0] === look) last[1] += text;
        else out.push([look, br ? "" : text]);
      }
      return out.map(([look, text]) => look + text);
    });

describe("Slides: a text box's edit keeps the look of the words it did not touch", { skip: existsSync(WASM) ? false : "no prebuilt pill-office-wasm in the tree" }, () => {
  test("words typed after a bold one: by a pause, by more after it and by the commit", async () => {
    const d = await deckOf(REVENUE);
    d.open();
    await d.pause("Revenue by region, 2027");
    assert.deepEqual(looks(d.body()), [["*Revenue", " by region, 2027"]], "the pause's save");
    await d.pause("Revenue by region, 2027 and on");
    d.type("Revenue by region, 2027 and on.");
    await d.commit();
    assert.deepEqual(looks(d.body()), [["*Revenue", " by region, 2027 and on."]]);

    const once = await deckOf(REVENUE);
    once.open();
    once.type("Revenues by region");
    await once.commit();
    assert.deepEqual(looks(once.body()), [["*Revenues", " by region"]], "inside the bold word: in its look");
    assert.equal(once.session.state.staged, 1);
    assert.deepEqual([...d.said, ...once.said], []);
  });

  test("Escape after pause-saves leaves the shape's XML as it was, even where the bold word had been deleted", async () => {
    for (const typed of [["Revenue by region, more"], [" by region"], ["", "Costs"], ["Revenue by region\nand line"], ["Costs", "Costs by", "Costs by team"]]) {
      const d = await deckOf(REVENUE);
      const was = d.body();
      d.open();
      for (const t of typed) await d.pause(t);
      assert.notEqual(d.body(), was, "the pause saved");
      await d.escape();
      assert.equal(d.body(), was, JSON.stringify(typed));
      assert.equal(d.session.dirty, false, "nothing to save");
      assert.equal(d.session.state.staged, 0);
    }
  });

  test("Escape with another edit landed since the pause's save writes the words back, that edit kept", async () => {
    const d = await deckOf(REVENUE);
    d.open();
    await d.pause("Revenue by region, more");
    await d.stage("Shape style", O.shapeStyleOps(0, 256, O.shapeById(d.title().shape_id, 0), { fill: "3A6DB8" }));
    await d.escape();
    assert.deepEqual(looks(d.body()), [["*Revenue", " by region"]]);
    assert.equal(d.title().fill, "3A6DB8");
  });

  test("a bold 24 pt title emptied, then given words again, is bold and 24 pt: in one box, and opened again", async () => {
    const look = (d) => [d.title().text, d.title().bold, d.title().font_size_pt];
    const one = await deckOf(TITLE);
    one.open();
    await one.pause("");
    assert.equal(one.title().text, "", "emptied by the pause");
    await one.pause("Roadmap");
    await one.commit();
    assert.deepEqual(look(one), ["Roadmap", true, 24]);

    const again = await deckOf(TITLE);
    again.open();
    again.type("");
    await again.commit();
    assert.equal(again.title().text, "");
    again.open();
    again.type("Roadmap");
    await again.commit();
    assert.deepEqual(look(again), ["Roadmap", true, 24]);
    // Undone to its first words: the look held for an empty shape goes with them.
    await again.session.undo();
    await again.session.undo();
    assert.equal(again.body(), TITLE);
    assert.deepEqual([...one.said, ...again.said], []);
  });

  test("an emptied title's next words are saved by the pause and by the page hidden, in its look, before any commit", async () => {
    const look = (d) => [d.title().text, d.title().bold, d.title().font_size_pt];
    for (const hidden of [false, true]) {
      const save = async (d, text) => (hidden ? (d.type(text), await d.now()) : await d.pause(text));
      const d = await deckOf(TITLE);
      const was = d.body();
      d.open();
      await save(d, "");
      assert.equal(d.title().text, "");
      await save(d, "Road");
      assert.deepEqual([...look(d), d.draft()], ["Road", true, 24, false], "saved, the box still open");
      await save(d, "Roadmap");
      assert.deepEqual([...look(d), d.draft()], ["Roadmap", true, 24, false]);
      await save(d, "");
      await save(d, "Plans");
      assert.deepEqual([...look(d), d.session.state.staged], ["Plans", true, 24, 5], "emptied once more");
      await d.escape();
      assert.equal(d.body(), was);
      assert.deepEqual([d.session.state.staged, d.said], [0, []]);
    }
  });

  test("Escape in a shape that opened empty holds its look again for the next words, its saves undone or written back", async () => {
    for (const other of [false, true]) {
      const d = await deckOf(TITLE);
      d.open();
      d.type("");
      await d.commit();
      d.open();
      await d.pause("Road");
      await d.pause("Roadmap");
      assert.deepEqual([d.title().text, d.title().bold, d.title().font_size_pt], ["Roadmap", true, 24], "opened again: saved all the same");
      if (other) await d.stage("Shape style", O.shapeStyleOps(0, 256, O.shapeById(d.title().shape_id, 0), { fill: "3A6DB8" }));
      await d.escape();
      assert.equal(d.title().text, "");
      d.open();
      await d.pause("Costs");
      assert.deepEqual([d.title().text, d.title().bold, d.title().font_size_pt, d.said], ["Costs", true, 24, []]);
    }
  });

  test("Escape and the commit behind a pause's save still being applied wait for it", async () => {
    const d = await deckOf(REVENUE);
    const was = d.body();
    d.open();
    const land = await d.saving("Costs");
    const gone = d.escape();
    await settle(0);
    assert.deepEqual([d.session.state.staged, d.session.state.redo], [0, 0], "the save still on its way");
    land();
    await gone;
    assert.equal(d.body(), was);
    assert.equal(d.session.state.redo, 1, "the save had landed, and was undone");

    const emptied = await deckOf(TITLE);
    emptied.open();
    const landed = await emptied.saving("");
    emptied.type("Roadmap");
    const done = emptied.commit();
    await settle(0);
    assert.equal(emptied.title().text, "Plan", "the save still on its way");
    landed();
    await done;
    assert.equal(emptied.session.state.staged, 2, "emptied, then its words");
    assert.deepEqual([emptied.title().text, emptied.title().bold, emptied.title().font_size_pt], ["Roadmap", true, 24]);
  });

  test("Undo pressed straight after Escape is the edit before the box's", async () => {
    const d = await deckOf(REVENUE);
    const was = d.body();
    const style = (fill) => d.stage("Shape style", O.shapeStyleOps(0, 256, O.shapeById(d.title().shape_id, 0), { fill }));
    await style("3A6DB8");
    await style("FF0000");
    d.open();
    await d.pause("Costs");
    d.drop();
    await d.history(false);
    assert.deepEqual([d.body(), d.title().fill, d.session.state.staged], [was, "3A6DB8", 1]);
  });

  test("several paragraphs: only the changed ones are written", async () => {
    const d = await deckOf(REVENUE + p(run("Costs")) + p(run("Mar"), run("gin", BOLD)));
    d.open();
    d.type("Revenue by area\nCosts\nMargins");
    await d.commit();
    assert.deepEqual(looks(d.body()), [["*Revenue", " by area"], ["Costs"], ["Mar", "*gins"]]);
  });

  test("words beside a soft break, where no run is, go in with the look of those before it (else after it)", async () => {
    for (const [body, typed, want] of [
      [p(run("Plan", BOLD), br), "Plan\u000bB", ["*Plan", "|", "*B"]],
      [p(run("Plan", BOLD), br, br, run("end")), "Plan\u000bB\u000bend", ["*Plan", "|", "*B", "|", "end"]],
      [p(br, run("Plan", BOLD)), "B\u000bPlan", ["*B", "|", "*Plan"]],
      [p(run("Plan", BOLD), br, run("end")), "Plan\u000bBend", ["*Plan", "|", "Bend"]],
      [p(br), "\u000bB", ["|", "B"]],
    ]) {
      const d = await deckOf(body);
      d.open();
      d.type(typed);
      await d.commit();
      assert.deepEqual(d.said, [], JSON.stringify(typed));
      assert.equal(d.title().text, typed);
      assert.deepEqual(looks(d.body()), [want]);
    }
  });

  test("a line added, taken away, split, joined or first given words: every other line and run keeps its look", async () => {
    const two = REVENUE + p(run("Costs"));
    for (const [body, typed, want] of [
      [REVENUE, "Revenue by region\nB", [["*Revenue", " by region"], ["B"]]],
      [REVENUE, "Revenue\n by region", [["*Revenue"], [" by region"]]],
      [REVENUE, "Title\nRevenue by region", [["*Title"], ["*Revenue", " by region"]]],
      [two, "Revenue by region\nNew\nCosts", [["*Revenue", " by region"], ["New"], ["Costs"]]],
      [two, "Revenue by region", [["*Revenue", " by region"]]],
      [two, "Costs", [["Costs"]]],
      [two, "Revenue by region Costs", [["*Revenue", " by region Costs"]]],
      [two, "Revenue by area\n\nAll costs", [["*Revenue", " by area"], [], ["All costs"]]],
      [TITLE, "Plan\nB", [["*Plan"], ["*B"]]],
      [TITLE + TITLE, "Plan", [["*Plan"]]],
      [TITLE + p(), "Plan\nB", [["*Plan"], ["*B"]]],
    ]) {
      const d = await deckOf(body);
      d.open();
      d.type(typed);
      await d.commit();
      assert.deepEqual([d.title().text, looks(d.body()), d.said, d.session.state.staged], [typed, want, [], 1], JSON.stringify(typed));
    }
  });

  test("words typed on a blank line that says its language alone, as most do, look like the line above", async () => {
    const mark = '<a:endParaRPr lang="en-US"/>';
    const box = (...blank) => p(run("One", BOLD)) + p(...blank) + p(run("Two", BOLD));
    for (const blank of [[], [mark], ['<a:endParaRPr lang="en-US" dirty="0"/>']]) {
      const d = await deckOf(box(...blank));
      d.open();
      d.type("One\nNew\nTwo");
      await d.commit();
      assert.deepEqual([looks(d.body()), d.said], [[["*One"], ["*New"], ["*Two"]], []], blank.join(""));
    }
  });

  test("a line emptied by a pause, then typed again, keeps its look, and so do the others", async () => {
    for (const [body, want] of [
      [REVENUE + p(run("Costs")), [["*Revenue", " by region"], ["Margin"]]],
      [p(run("Costs")) + TITLE, [["Costs"], ["*Margin"]]],
    ]) {
      const d = await deckOf(body);
      const was = d.body();
      const first = d.title().text.split("\n")[0];
      d.open();
      await d.pause(`${first}\n`);
      await d.pause(`${first}\nMargin`);
      await d.commit();
      assert.deepEqual([looks(d.body()), d.said], [want, []]);
      await d.session.undo();
      await d.session.undo();
      assert.equal(d.body(), was);
    }
  });

  test("a plain line under a bold one, emptied by a pause and typed again, is plain still and keeps its language", async () => {
    const plain = '<a:r><a:rPr lang="fr-FR"/><a:t>Costs</a:t></a:r>';
    const d = await deckOf(TITLE + p(plain));
    const was = d.body();
    d.open();
    await d.pause("Plan\n");
    await d.pause("Plan\nMarge");
    await d.commit();
    assert.deepEqual([looks(d.body()), d.said], [[["*Plan"], ["Marge"]], []]);
    assert.match(d.body(), /<a:rPr lang="fr-FR"\/><a:t>Marge</);
    await d.session.undo();
    await d.session.undo();
    assert.equal(d.body(), was);
  });

  test("lines whose paragraphs say different things of themselves join, each word in its own look", async () => {
    const d = await deckOf(TITLE + `<a:p xmlns:x="urn:x" x:n="1">${run(" B")}</a:p>`);
    d.open();
    d.type("Plan B");
    await d.commit();
    assert.deepEqual([d.title().text, looks(d.body()), d.said], ["Plan B", [["*Plan", " B"]], []]);
  });

  test("a few words changed through a very long text leave the bold ones between them bold", async () => {
    const line = (i, word) => [run(`Row ${i} ${word} `), run(`total${i}`, BOLD)];
    const body = (word) => Array.from({ length: 400 }, (_, i) => p(...line(i, word(i)))).join("");
    const d = await deckOf(body(() => "old"));
    d.open();
    d.type(d.title().text.split("\n").map((t, i) => (i % 8 ? t : t.replace("old", "new"))).join("\n"));
    await d.commit();
    assert.deepEqual([looks(d.body()), d.said], [looks(body((i) => (i % 8 ? "old" : "new"))), []]);
  });

  test("words changed either side of a bold one in one pause leave it bold", async () => {
    const d = await deckOf(p(run("Our "), run("Revenue", BOLD), run(" by region")));
    d.open();
    await d.pause("The Revenue by team");
    assert.deepEqual([looks(d.body()), d.session.state.staged], [[["The ", "*Revenue", " by team"]], 1]);
  });

  test("a pause's saves never pile runs up", async () => {
    const d = await deckOf(REVENUE);
    d.open();
    for (let n = 1; n <= 12; n++) await d.pause(`Revenue by region${"s".repeat(n)}`);
    const rest = ` by region${"s".repeat(12)}`;
    for (const word of ["Reve-nue", "Reve--nue"]) await d.pause(word + rest);
    assert.equal(d.body(), p(run("Reve--nue", BOLD), run(rest)));
  });

  test("words typed after a link stay out of it, but for letters that carry its last word on", async () => {
    const link = (text) => `<a:r><a:rPr lang="en-US"><a:hlinkClick r:id="rId1"/></a:rPr><a:t>${text}</a:t></a:r>`;
    const d = await deckOf(p(run("Our "), link("site")));
    d.open();
    await d.pause("Our sites");
    await d.pause("Our sites, and more");
    await d.commit();
    assert.deepEqual([d.body(), d.said], [p(run("Our "), link("sites"), run(", and more")), []]);
  });

  test("words typed after a slide number go in; changing the number itself is refused in words that say why", async () => {
    const number = '<a:fld id="{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}" type="slidenum"><a:rPr lang="en-US" b="1"/><a:t>12</a:t></a:fld>';
    const d = await deckOf(p(number));
    d.open();
    d.type("12 of 90");
    await d.commit();
    assert.deepEqual([d.body(), d.said], [p(number, run(" of 90", BOLD)), []]);
    d.open();
    d.type("13 of 90");
    await d.commit();
    assert.equal(d.title().text, "12 of 90");
    assert.match(d.said.join(), /holds a field/);
  });

  test("a shape emptied keeps all of its look, a theme colour and strikethrough too, also once undone back to empty", async () => {
    const rPr = (name, lang = ' lang="en-US"') => `<a:${name}${lang} sz="2400" strike="sngStrike"><a:solidFill><a:schemeClr val="accent1"/></a:solidFill></a:${name}>`;
    const d = await deckOf(p(`<a:r>${rPr("rPr")}<a:t>Plan</a:t></a:r>`, run(" B", BOLD)));
    const write = async (text) => (d.open(), d.type(text), await d.commit());
    await write("");
    assert.equal(d.body(), p(rPr("endParaRPr")));
    await write("Road");
    await d.session.undo();
    await write("Map");
    assert.ok(d.body().startsWith(`<a:p><a:r>${rPr("rPr")}<a:t>Map</a:t></a:r>`), d.body());
    assert.deepEqual(d.said, []);
  });

  test("a look held for a new box's first words outlasts a pause that saved line breaks alone", async () => {
    for (const hidden of [false, true]) {
      const d = await deckOf(p());
      d.hold({ bold: true, size_pt: 24 });
      d.open();
      const save = async (text) => (hidden ? (d.type(text), await d.now()) : await d.pause(text));
      await save("\n");
      assert.equal(d.title().text, "\n", "saved");
      await save("\nTwo");
      await d.commit();
      assert.deepEqual([d.title().text, d.title().bold, d.title().font_size_pt, d.said], ["\nTwo", true, 24, []]);
    }
  });
});

describe("textCommitOps, with no engine", () => {
  const sel = { id: 7 };
  const range = (paragraph_index, start, end, expect_text, new_text) => ({ op: "pptx_replace_text_range", slide_index: 0, slide_id: 256, shape: sel, paragraph_index, start, end, expect_text, new_text });
  /** A text as the box shows it once these edits are in. */
  const wrote = (text, ops) => {
    for (const op of ops) {
      const lines = text.split("\n");
      const at = (para, k) => lines.slice(0, para).reduce((sum, l) => sum + l.length + 1, k);
      const [start, end] = [at(op.paragraph_index, op.start), at(op.end_paragraph_index ?? op.paragraph_index, op.end)];
      assert.equal(text.slice(start, end), op.expect_text);
      text = text.slice(0, start) + op.new_text + text.slice(end);
    }
    return text.replace(/\r\n?/g, "\n");
  };
  test("a range for each change, the last first, in code points; a paragraph's own carriage return is left alone", () => {
    assert.deepEqual(D.textCommitOps(0, 256, sel, "a\nb", "a\nb"), []);
    assert.deepEqual(D.textCommitOps(0, 256, sel, "\u{1F680} go\nb", "\u{1F680} gone\nc"), [range(1, 0, 1, "b", "c"), range(0, 4, 4, "", "ne")]);
    assert.deepEqual(D.textCommitOps(0, 256, sel, "a\r\nb", "a\nbc"), [range(1, 1, 1, "", "c")]);
    assert.deepEqual(D.textCommitOps(0, 256, sel, "Hi", ""), [range(0, 0, 2, "Hi", "")]);
  });
  test("lines added and taken away: whole ones, whichever letters they share with those beside them", () => {
    const lines = (from, to, start, end, expect_text, new_text) => ({ ...range(from, start, end, expect_text, new_text), ...(from === to ? {} : { end_paragraph_index: to }) });
    for (const [before, after, want] of [
      ["Costs\nMargin", "Costs\nMars\nMargin", [lines(0, 0, 5, 5, "", "\nMars")]],
      ["A\nA", "A\nA\nA", [lines(1, 1, 1, 1, "", "\nA")]],
      ["A", "B\nA", [lines(0, 0, 0, 0, "", "B\n")]],
      ["Costs\nCosts more", "Costs more", [lines(0, 1, 0, 0, "Costs\n", "")]],
      ["A\r\nB\r\nC", "A\nC", [lines(0, 1, 1, 1, "\r\nB", "")]],
      ["X\nA\nB", "A\nB\nC", [lines(2, 2, 1, 1, "", "\nC"), lines(0, 1, 0, 0, "X\n", "")]],
      ["A\nB", "C\nD\nE", [lines(1, 1, 0, 1, "B", "D\nE"), lines(0, 0, 0, 1, "A", "C")]],
    ])
      assert.deepEqual(D.textCommitOps(0, 256, sel, before, after), want, JSON.stringify(after));
  });
  test("words changed apart are changes of their own, unless only spaces and points are left between them", () => {
    assert.deepEqual(D.textCommitOps(0, 256, sel, "Our plan, 2026", "The plan, 2027"), [range(0, 13, 14, "6", "7"), range(0, 0, 3, "Our", "The")]);
    assert.deepEqual(D.textCommitOps(0, 256, sel, "by region", "for areas"), [range(0, 0, 9, "by region", "for areas")]);
    const long = (w) => Array.from({ length: 3000 }, (_, i) => `${w}${i}`).join(" ");
    assert.equal(D.textCommitOps(0, 256, sel, long("a"), long("b")).length, 1, "a long text typed over whole");
  });
  test("a very long text with words changed here and there: a range for each, at most 200 stretches kept", () => {
    const words = Array.from({ length: 3000 }, (_, i) => `w${i}`);
    const changed = (every) => words.map((w, i) => (i % every ? w : `x${i}`)).join(" ");
    const few = D.textCommitOps(0, 256, sel, words.join(" "), changed(500));
    assert.deepEqual(few.map((op) => [op.expect_text, op.new_text]), [2500, 2000, 1500, 1000, 500, 0].map(() => ["w", "x"]));
    assert.equal(D.textCommitOps(0, 256, sel, words.join(" "), changed(5)).length, 201);
  });
  test("a very long text whose words are found one inside the other, thousands deep, is changed with no stack overflow", () => {
    // Each level has one word both texts hold once; the next level's is there twice until this one's splits them.
    const nested = (w, levels) => Array.from({ length: levels }, (_, k) => `${w}${k} mark${k + 1} mark${k}`).join(" ");
    for (const levels of [1000, 7000]) {
      const [before, after] = [nested("a", levels), nested("b", levels)];
      const ops = D.textCommitOps(0, 256, sel, before, after);
      assert.equal(wrote(before, ops), after);
      // The first levels' words are still told apart; what lies past the last one looked into is one change.
      assert.deepEqual(ops.slice(-20).map((op) => [op.expect_text, op.new_text]), Array(20).fill(["a", "b"]));
      assert.ok(ops.length <= 201, `${ops.length} edits`);
    }
  });
  test("a lone carriage return before a new line is written as a newline: one save settles it", () => {
    const to = (ops) => ops.map((op) => [op.paragraph_index, op.start, op.end_paragraph_index ?? op.paragraph_index, op.end, op.expect_text, op.new_text]);
    for (const [before, after, want] of [
      ["A\r", "A\n\nB", [[0, 1, 0, 2, "\r", "\n\nB"]]],
      ["A\rB\nC", "A\n\nC", [[0, 1, 0, 3, "\rB", "\n"]]],
      ["\r\r", "\n\n\n", [[0, 0, 0, 2, "\r\r", "\n\n\n"]]],
      ["A\rB", "A\nBC", [[0, 3, 0, 3, "", "C"]]],
    ])
      assert.deepEqual(to(D.textCommitOps(0, 256, sel, before, after)), want, JSON.stringify(after));

    // Every short text, as the box shows it once its edits are in.
    const texts = (letters, most) => {
      const all = [""];
      for (let from = 0, n = 0; n < most; n++) {
        const last = all.slice(from);
        from = all.length;
        for (const t of last) for (const c of letters) all.push(t + c);
      }
      return all;
    };
    for (const before of texts(["a", "\r", "\n"], 4))
      for (const after of texts(["a", "\n"], 4)) assert.equal(wrote(before, D.textCommitOps(0, 256, sel, before, after)), after, JSON.stringify([before, after]));
  });
});
