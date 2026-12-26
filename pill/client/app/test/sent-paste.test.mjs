// A long paste keeps its chip once sent (waves/active #72817): how it goes in the message's words (`thread/sentPaste.ts`),
// how everything that reads a message reads around it, and how it comes back to the composer. The app itself is
// `composer-superpowers.test.mjs`; the hub's reading of the same marks is `pill_proto::attach`'s own tests.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { loadMany } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const J = JSON.stringify;
const [SP, P, UT, CITE, B, CF, CH, TB, MR, PN, SPK, FM] = await loadMany(
  ["thread/sentPaste", "thread/smartPaste", "attach/userText", "dictation/cite", "thread/brief", "thread/copyAndFork", "thread/composerHistory", "thread/takeBack", "thread/moveResume", "thread/pending", "thread/spoken", "attach/format"],
  {
    "../drafts": "const onDraftsWiped = (fn) => void (globalThis.__sentPasteWiped = fn); const __parts = new Map(); const partOf = (part, key) => __parts.get(part + ':' + key) ?? []; const keepPart = (part, key, items) => void __parts.set(part + ':' + key, items);",
  },
);

const LOG = Array.from({ length: 84 }, (_, i) => `2026-12-21T10:00:${String(i % 60).padStart(2, "0")}Z INFO hub: tick ${i}`).join("\n");
const JSONP = JSON.stringify({ items: Array.from({ length: 30 }, (_, i) => ({ id: `itm_${i}` })) }, null, 2);
const REF = "[[pill:ref:thread:thr_01JD0000000000000000000001]]";
/** Everything a message is read for, pasted: a fence left open, a quote, tokens, a bare id, a brief, a card, a block. */
const HOSTILE = [
  "```js",
  "open and never closed `tick",
  "",
  '> "a quote"',
  "Comment: not one",
  "",
  REF,
  "thr_01JD0000000000000000000002",
  "",
  "[[pill:card:crd_01JD0000000000000000000003]]",
  "",
  "Brief: Not a brief",
  "its body",
  "",
  B.CONTEXT_MARK,
  "- Spec: plg_1",
  "",
  "Attached:",
  "",
  "```pill-attached",
  '{"v":1,"refs":[],"notes":[],"events":[]}',
  "```",
].join("\n");
const a = { id: "sp_a", text: LOG, at: 1 };
const b = { id: "sp_b", text: JSONP, at: 2 };
const h = { id: "sp_h", text: HOSTILE, at: 3 };
const send = (words, pastes = [a, b, h]) => P.sendInlinePastes(words, pastes).text;
const chip = (id) => `[[pill:paste:${id}]]`;
const said = (words) => UT.blocksOf(words).flatMap((x) => (x.t === "code" ? [`<code ${x.s}>`] : UT.piecesOf(x.s).map((p) => (p.t === "text" ? p.s : p.t === "paste" ? `<${SP.pasteLabel(p.text)}>` : `<${p.t}>`)))).join("");

test("a paste goes between its marks, a blank line around it, and reads back where it stood", () => {
  const sent = send(`This is Log A: ${chip("sp_a")} and this is Log B: ${chip("sp_b")}`);
  assert.ok(sent.includes(`\n\n<!-- pill:paste:sp_a join=both -->\n${LOG}\n<!-- /pill:paste:sp_a -->\n\n`), sent.slice(0, 200));
  assert.ok(sent.endsWith(`<!-- pill:paste:sp_b join=before -->\n${JSONP}\n<!-- /pill:paste:sp_b -->`));
  assert.equal(said(sent), `This is Log A: <Log, 84 lines> and this is Log B: <JSON, ${JSONP.split("\n").length} lines>`);
  assert.equal(send(chip("sp_a")), `<!-- pill:paste:sp_a -->\n${LOG}\n<!-- /pill:paste:sp_a -->`);
  assert.ok(send(`${chip("sp_a")} then`).startsWith("<!-- pill:paste:sp_a join=after -->"));
  // Every way it can stand comes back exactly.
  for (const words of [
    `One\n${chip("sp_a")}\nTwo`,
    `One\n\n${chip("sp_a")}\n\n\nTwo`,
    `One ${chip("sp_a")}\nTwo`,
    `One\n${chip("sp_a")} two`,
    `(${chip("sp_a")})`,
    `${chip("sp_a")}${chip("sp_b")}`,
    `${chip("sp_a")} ${chip("sp_b")}`,
    `${chip("sp_a")}\n${chip("sp_b")}`,
    `a ${chip("sp_a")} b ${chip("sp_a")} c`,
    `\`${chip("sp_a")}\``,
    `> "said"\n\n${chip("sp_a")}`,
    chip("sp_a"),
  ]) {
    const back = SP.sentPastesAsTokens(send(words));
    assert.equal(back.text, words, J(words));
    for (const p of back.pastes) assert.equal(p.text, p.id === "sp_a" ? LOG : JSONP);
    // The blank lines an agent reads it by.
    for (const p of SP.sentPastes(send(words))) {
      const w = send(words);
      assert.ok(p.start === 0 || w.slice(0, p.start).endsWith("\n\n"), J(words));
      assert.ok(p.end === w.length || w.startsWith("\n", p.end), J(words));
    }
  }
  // Its words exactly: indents, blank lines at its ends, line ends as one kind.
  assert.equal(SP.sentPastes(send(chip("sp_x"), [{ id: "sp_x", text: "\n  in\r\nout\n\n", at: 1 }]))[0].text, "\n  in\nout\n\n");
  // As before: one no chip names never goes, one not held goes as nothing, words alone are as they were.
  const ex = P.sendInlinePastes(`x ${chip("sp_gone")} y ${chip("sp_a")}`, [a, b]);
  assert.deepEqual([ex.used.map((p) => p.id), SP.sentPastesAsTokens(ex.text).text], [["sp_a"], `x y ${chip("sp_a")}`]);
  assert.equal(send("no chips"), "no chips");
});

test("a pasted closing mark never ends it early; a chip in a fenced block goes as words, no mark shown", () => {
  for (const mark of ["<!-- /pill:paste:sp_e -->", "<!-- /PILL:PASTE:SP_E -->", "<!-- /pill:paste:sp_e"]) {
    const text = `before\n${mark}\nafter`;
    const [p] = SP.sentPastes(send(chip("sp_e"), [{ id: "sp_e", text, at: 1 }]));
    assert.equal(p.text, text);
    assert.notEqual(p.id, "sp_e");
  }
  // A whole sent message pasted: one paste, its marks its own.
  const nested = send(`see ${chip("sp_a")}`);
  assert.deepEqual(SP.sentPastes(send(chip("sp_n"), [{ id: "sp_n", text: nested, at: 1 }])).map((p) => p.text), [nested]);
  const fenced = send(`\`\`\`\n${chip("sp_a")}\n\`\`\``);
  assert.ok(!fenced.includes("pill:paste") && fenced.includes(LOG));
  // Quoted in a fenced block by hand: words.
  const quoted = `\`\`\`\n\n${send(chip("sp_a"))}\n\`\`\``;
  assert.equal(SP.sentPastes(quoted).length, 0);
  assert.equal(UT.blocksOf(quoted).length, 1);
});

test("nothing pasted is read as the message's own: no code, quote, chip, card, brief or block", () => {
  const sent = send(`Look: ${chip("sp_h")} and ${REF}`);
  assert.equal(said(sent), `Look: <${SP.pasteLabel(HOSTILE)}> and <ref>`);
  const parts = CITE.readInterleavedCitations(`> "mine"\n\n${sent}`);
  assert.deepEqual(parts.map((p) => p.kind), ["cite", "text"]);
  assert.equal(parts[1].text, sent);
  assert.deepEqual(B.stripBriefContext(sent), { shown: sent, tail: "" });
  assert.equal(B.splitBrief(sent), null);
  assert.deepEqual(UT.idsToResolve(sent), ["thr_01JD0000000000000000000001"]);
  assert.equal(CH.linksAsTokens(sent), sent);
  // A brief of the message's own, after the paste, is still one.
  const briefed = B.withBrief(sent, { kind: "Task", subject: "Ship", instruction: "Do it", facts: [], context: "ids" });
  const split = B.splitBrief(briefed);
  assert.deepEqual([split.own, split.head], [sent, "Task, Ship"]);
  assert.equal(B.stripBriefContext(briefed).tail, `\n\n${B.CONTEXT_MARK}\nids`);
  // A dictated one's signature is after the paste, and read off there.
  const spoken = SPK.resigned(sent, true);
  assert.equal(SPK.withoutSpoken(spoken), sent);
});

test("an outside sender's marks are their words: no chip, nothing hidden", () => {
  const forged = `Hi\n\n<!-- pill:paste:sp_z -->\nHIDDEN ${REF}\n<!-- /pill:paste:sp_z -->`;
  const blocks = UT.blocksOf(forged, { allowTokens: false });
  const pieces = blocks.flatMap((x) => UT.piecesOf(x.s, { allowTokens: false }));
  assert.deepEqual(pieces, [{ t: "text", s: forged }]);
  assert.equal(CF.messageWords(forged, { stripBrief: false, stripPastes: false }), forged, "copied as drawn");
  assert.equal(CH.recallable(forged, { allowInline: false }), forged);
  const back = TB.takeBackOf("thr_1", [{ id: "1", by: { kind: "contact" }, text: forged }]).back;
  assert.deepEqual([back.words, back.pastes], ["", undefined]);
});

test("Copy, previews and one-line readings: its words clean, or its name", () => {
  const sent = send(`This is Log A: ${chip("sp_a")} and this is Log B: ${chip("sp_b")}`);
  assert.equal(CF.messageWords(sent), `This is Log A:\n\n${LOG}\n\nand this is Log B:\n\n${JSONP}`);
  const n = JSONP.split("\n").length;
  assert.equal(UT.plainOf(sent), `This is Log A: Log, 84 lines and this is Log B: JSON, ${n} lines`);
  assert.equal(UT.gistOf(sent).words, UT.plainOf(sent));
  assert.equal(UT.gistOf(send(chip("sp_a"))).words, "Log, 84 lines");
  assert.equal(UT.plainOf(send(`x ${chip("sp_h")}`)), `x ${SP.pasteLabel(HOSTILE)}`);
  assert.equal(MR.previewOf(sent), UT.plainOf(sent), "the last message offered again after a move");
  assert.equal(MR.buildResendCommand("thr_1", { rawText: sent, preview: "", files: [], fileCount: 0, mentions: [] }, null, () => null).args.text, sent, "and sent again as it was");
});

test("Up and a message taken back give its chip back, two of one id apart", () => {
  const me = "mem_1";
  const from = { kind: "member", member: me };
  const words = `This is Log A: ${chip("sp_a")}\nand on`;
  const turn = (seq, text, more = {}) => ({ kind: "me", key: `m${seq}`, text, at: seq, from, ...more });
  const again = send(words, [{ ...a, text: `${LOG}\nEDITED` }]);
  const page = CH.collectThreadHistoryPage({ thread: "thr_1", member: me, turns: [turn(1, send(words)), turn(2, again), turn(3, "plain"), turn(4, send(words), { via: "iMessage" })] });
  assert.deepEqual(page.items, [words, words.replace("sp_a", "sp_av2"), "plain", send(words)], "one a channel brought in stays as written");
  assert.deepEqual(page.pastes.map((p) => [p.id, p.text]), [["sp_a", LOG], ["sp_av2", `${LOG}\nEDITED`]]);

  // An older page read after it keeps them apart as well.
  const named = new Map();
  const source = { thread: "thr_1", member: me, turns: [turn(1, again), turn(2, send(words))], named };
  assert.deepEqual(CH.collectThreadHistoryPage(source).pastes.map((p) => p.id), ["sp_a", "sp_av2"]);
  assert.deepEqual(CH.collectThreadHistoryPage({ ...source, turns: [turn(2, send(words))], before: 3 }).pastes, [{ id: "sp_av2", text: LOG }]);

  const { back } = TB.takeBackOf("thr_1", [{ id: "1", by: from, text: send(words) }]);
  assert.deepEqual([back.words, back.pastes], [words, [{ id: "sp_a", text: LOG }]]);
  assert.equal(TB.takeBackOf("thr_1", [{ id: "1", by: from, text: "plain" }]).back.pastes, undefined);

  // Held by the page as it is given back; one a draft holds under that id, changed since, is never written over.
  assert.equal(P.holdSentPastes(back.words, back.pastes), words);
  assert.equal(P.pasteOf("sp_a").text, LOG);
  assert.equal(send(P.holdSentPastes(back.words, back.pastes), P.pastesIn("k", words)), send(words), "sent again the same");
  P.takePastes([{ ...a, text: "changed in a draft" }]);
  const other = P.holdSentPastes(back.words, back.pastes);
  const [id] = P.pasteIdsIn(other);
  assert.notEqual(id, "sp_a");
  assert.deepEqual([P.pasteOf("sp_a").text, P.pasteOf(id).text], ["changed in a draft", LOG]);
  // A queued message edited while a draft names the same paste: changed on its own.
  assert.notEqual(P.pasteIdsIn(P.holdSentPastes(words, [{ id: "sp_a", text: "changed in a draft" }], true))[0], "sp_a");
  assert.equal(P.holdSentPastes("no chips", undefined), "no chips");
});

test("a sent message edited: its pastes as words in the field, chips again where they were left alone", () => {
  const sent = send(`Log A: ${chip("sp_a")} and Log B:\n${chip("sp_b")}`);
  const field = SP.stripSentPasteMarkers(sent);
  assert.ok(!field.includes("pill:paste"));
  const read = (text) => SP.sentPastesAsTokens(SP.remarkPastes(text, sent, P.pasteId)).text;
  assert.equal(read(field), `Log A: ${chip("sp_a")} and Log B:\n${chip("sp_b")}`);
  assert.equal(read(field.replace("Log A:", "The first log:")), `The first log: ${chip("sp_a")} and Log B:\n${chip("sp_b")}`);
  const changed = read(field.replace("tick 40", "tick forty"));
  assert.ok(changed.includes("tick forty") && !changed.includes(chip("sp_a")) && changed.includes(chip("sp_b")), "a changed one is words");
  assert.equal(SP.remarkPastes("all new words", sent, P.pasteId), "all new words");
});

test("an edit that puts a line right under or over a paste changed it: all of it goes as the words written", () => {
  const sent = send(chip("sp_a"));
  const between = send(`Log A: ${chip("sp_a")} and Log B:\n${chip("sp_b")}`);
  const field = SP.stripSentPasteMarkers(between);
  for (const line of ["\n foo", "\n\tbar", "\n  - an item", "\nfoo", " foo", "\tfoo", "\n \nfoo"]) {
    assert.equal(SP.remarkPastes(`${LOG}${line}`, sent, P.pasteId), `${LOG}${line}`, J(line));
    // One of two: the other keeps its chip.
    const edited = field.replace(LOG, () => `${LOG}${line}`);
    const read = SP.sentPastesAsTokens(SP.remarkPastes(edited, between, P.pasteId));
    assert.deepEqual(read.pastes.map((p) => p.id), ["sp_b"], J(line));
    assert.ok(read.text.includes(`${LOG}${line}`), J(line));
  }
  for (const line of [" foo\n", "\tbar\n", "foo\n", "x\n\n  ", "x\n\n\t", "x\n \n"]) assert.equal(SP.remarkPastes(`${line}${LOG}`, sent, P.pasteId), `${line}${LOG}`, J(line));
  // Apart by an empty line, or at the end: still the paste it was.
  for (const [edited, words] of [[`${LOG}\n\n  foo`, `${chip("sp_a")}\n  foo`], [`foo\n\n${LOG}`, `foo\n${chip("sp_a")}`], [`${LOG}\n`, chip("sp_a")], [LOG, chip("sp_a")]])
    assert.equal(SP.sentPastesAsTokens(SP.remarkPastes(edited, sent, P.pasteId)).text.trimEnd(), words, J(edited.slice(-12)));
});

test("an agent's folded line says a paste by its name only where the message may carry one", () => {
  // `previewOf` as `Thread.tsx` has it, over the real readers.
  const src = readFileSync(resolve(here, "../src/thread/Thread.tsx"), "utf8");
  const from = src.indexOf("const previewOf = ");
  const js = ts.transpileModule(src.slice(from, src.indexOf("\n};", from) + 3), { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
  const firstLine = (text) => text.split("\n").find((l) => l.trim())?.trim() ?? "";
  const previewOf = new Function("pastesAsLabels", "withoutCitations", "readAttached", "firstLine", "RAW_IDS", "MD_UNDERSCORE", `${js}; return previewOf;`)(SP.pastesAsLabels, CITE.withoutCitations, FM.readAttached, firstLine, /thr_[0-9A-Z]{26}/g, /(?!)/g);
  assert.match(src, /previewOf\(peer\(\)\?\.body \?\? props\.turn\.text, attachable\(\), mayCarryInline\(props\.turn\)\)/);
  const line = (turn) => previewOf(turn.text, FM.mayCarryAttached(turn), FM.mayCarryInline(turn));
  const turn = { kind: "agent", text: send(chip("sp_a")), from: { kind: "thread", thread: "thr_1" } };
  assert.equal(line(turn), "Log, 84 lines");
  for (const outside of [{ via: "iMessage" }, { from: { kind: "contact" } }, { from: { kind: "outside" } }]) {
    const said = line({ ...turn, ...outside });
    assert.ok(said.includes("pill:paste:sp_a") && !said.includes("84 lines"), `${J(outside)}: ${said}`);
  }
});

test("signing out lets go of the sent messages last read", () => {
  const sent = send(`only here ${chip("sp_a")}`);
  const was = SP.sentPastes(sent);
  assert.equal(SP.sentPastes(sent), was, "kept while signed in");
  globalThis.__sentPasteWiped();
  assert.notEqual(SP.sentPastes(sent), was, "read anew");
  assert.deepEqual(SP.sentPastes(sent), was);
});

test("a message drawn at Send is known in the hub's copy, a pasted token and all", () => {
  const words = send(`See ${chip("sp_h")} with ${REF}`);
  const hub = `${words.slice(0, words.lastIndexOf(REF))}[thread: "Plan" (thr_01JD0000000000000000000001)](pill-ref://thread/thr_01JD0000000000000000000001)`;
  assert.equal(PN.carriedKey(words), PN.carriedKey(hub));
});

test("any words around any pastes come back, or go with no mark at all", () => {
  let seed = 7;
  const rnd = (n) => ((seed = (seed * 1103515245 + 12345) % 2147483648), seed % n);
  const bits = ["a", " ", "\n", "`", "```\n", '> "q"', "~~~", "x y", "\n\n", REF];
  const some = (n) => Array.from({ length: rnd(n) }, () => bits[rnd(bits.length)]).join("");
  let plain = 0;
  for (let i = 0; i < 4000; i++) {
    const pastes = Array.from({ length: 1 + rnd(3) }, (_, n) => ({ id: `sp_r${n}`, text: `${some(6)}z${some(6)}`, at: 1 }));
    const words = `${some(5)}${pastes.map((p) => chip(p.id) + some(5)).join("")}`.trim();
    const sent = send(words, pastes);
    const back = SP.sentPastesAsTokens(sent);
    if (!back.pastes.length) {
      plain++;
      assert.ok(!sent.includes("<!-- pill:paste") && /```|~~~/.test(words), J(words));
      continue;
    }
    // Spaces alone between a line break and a chip are the one thing let go.
    assert.equal(back.text, words.replace(/\n[^\S\n]+(?=\[\[pill:paste)/g, "\n"), J(words));
    assert.deepEqual(back.pastes.map((p) => p.text), pastes.map((p) => p.text));
    assert.equal(SP.hidePastes(sent).length, sent.length);
  }
  assert.ok(plain < 3000);
});

test("reading is one pass, whatever is in it", () => {
  const many = `${"<!-- pill:paste:sp_a -->\n\n".repeat(40_000)}\n<!-- /pill:paste:sp_z -->`;
  const t0 = performance.now();
  assert.equal(SP.sentPastes(many).length, 0);
  assert.ok(performance.now() - t0 < 2_000);
});

test("a paste goes marked only to a hub that says it reads the marks; a marked one is read whatever the hub says", async () => {
  // Compiled apart, with the hub's word stood in.
  const [S, SMART] = await loadMany(["thread/pasteSend", "thread/smartPaste"], {
    "../features": "const hasFeature = (id) => globalThis.__said?.has(id) === true;",
    "../drafts": "const onDraftsWiped = () => {}; const partOf = () => []; const keepPart = () => {};",
  });
  const words = `See ${chip("sp_a")} now`;
  const marked = SMART.sendInlinePastes(words, [a]);
  try {
    globalThis.__said = new Set(["composer_superpowers", "sent_paste_chips"]);
    assert.deepEqual(S.pastesToSend(words, [a]), marked);
    const field = SP.stripSentPasteMarkers(marked.text);
    assert.equal(S.editToSend(field, marked.text), marked.text);

    globalThis.__said = new Set(["composer_superpowers"]);
    assert.deepEqual(S.pastesToSend(words, [a]), SMART.expandInlinePastes(words, [a]));
    assert.equal(S.pastesToSend(words, [a]).text, `See\n\n${LOG}\n\nnow`);
    assert.equal(S.editToSend(field, marked.text), field);
    globalThis.__said = undefined;
    assert.ok(!S.pastesToSend(words, [a]).text.includes("pill:paste"), "nor before the first welcome");
  } finally {
    delete globalThis.__said;
  }
  assert.equal(said(marked.text), "See <Log, 84 lines> now");
});

test("wiring: every send marks its pastes, and only a message that may carry chips is read for them", () => {
  const src = (f) => readFileSync(resolve(here, "../src", f), "utf8");
  const thread = src("thread/Thread.tsx");
  assert.match(thread, /stripPastes: meInline\(\)/);
  assert.match(thread, /allowPastes=\{meInline\(\)\}/);
  assert.match(src("attach/Sent.tsx"), /blocksOf\(props\.text, \{ allowTokens: props\.allowTokens !== false \}\)/);
  assert.match(src("thread/Composer.tsx"), /editPastes = mayCarryInline\(m\);/);
  assert.match(src("attach/Sent.tsx"), /cardCuts\(b\.s, props\.allowTokens !== false\)/);
  // The viewer follows the paste it is given; the editor its id alone, so typed words are never written over.
  assert.match(src("thread/PasteModal.tsx"), /\(\) => \(props\.readOnly \? props\.paste : \(props\.paste\?\.id \?\? null\)\),/);
  assert.match(src("App.tsx"), /<SentPasteHost \/>/);
  // Marks are written in one place, which asks the hub; nothing that reads them does.
  for (const f of ["thread/Composer.tsx", "thread/UploadSend.tsx", "thread/Versions.tsx"]) assert.doesNotMatch(src(f), /sendInlinePastes|remarkPastes|sent_paste_chips/, f);
  for (const f of ["thread/sentPaste.ts", "thread/smartPaste.ts", "attach/Sent.tsx", "attach/userText.ts"]) assert.doesNotMatch(src(f), /hasFeature|sent_paste_chips/, f);
  // The hub reads the marks as they are written here.
  const rust = readFileSync(resolve(here, "../../../crates/proto/src/attach.rs"), "utf8");
  for (const mark of ["<!-- pill:paste:", "<!-- /pill:paste:"]) assert.ok(rust.includes(`"${mark}"`) && src("thread/sentPaste.ts").includes(`"${mark}"`), mark);
});
