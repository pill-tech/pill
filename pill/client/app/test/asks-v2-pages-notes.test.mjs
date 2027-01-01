// Asks v2, slice 2b. A page an ask brings is drawn where the ask is, on its card and on its reading page, from a
// thread that takes no messages too (a routine's run). Add notes, a paragraph clicked, its words: kept on the page
// (`note.add`), numbered on it in ink (never orange) and listed under it; the main button becomes "Send notes"
// and Approve steps down. The agent's version 2 addresses the note: Version 1 / Version 2 switch between them, and the
// note says "Fixed in v2" with what was done. A note dismissed counts no more. Send notes answers `no`, with the notes
// on the page and nothing stuffed in the answer's comment. At 1440, 834 and 390, in Dark and in Light.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { bareControls } from "./controls.mjs";
import { srOutside } from "./sr-in-card.mjs";
import { load } from "./ts.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const J = JSON.stringify;

/** Opens an ask from Needs you's list, as the member does: it fills the column. */
async function inFocus(app, title) {
  const all = rows(app.hub, "ask").filter((x) => x.title === title);
  const a = all.find((x) => x.state === "open") ?? all[0];
  const list = `__pill.go({ project: ${J(a?.project ?? null)}, screen: { kind: "needs" } })`;
  await app.run(list);
  const row = `[...document.querySelectorAll('.main .ar')].find((r) => r.querySelector('.l1 .pal-t')?.textContent === ${J(title)})`;
  // An ask answered a moment ago may still open the next by itself: back to the list until the row is there.
  await app.until(`(() => { if (!document.querySelector('.main.akn')) ${list}; for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.main .gp .sa')) b.click(); return !!${row}; })()`, 20_000);
  await app.run(`${row}.scrollIntoView({ block: 'center' }); ${row}.click()`);
  await app.until(`!!${card(title)}`, 15_000);
}

const step = (what) => console.log(`step: ${what}`);
const SHOTS = process.env.PILL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const waitFor = async (what, get, ms = 15_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await sleep(150);
  }
};

test("page notes, as pure functions: numbers, places in words, how each stands, the main button", async () => {
  const N = await load("asks/pageNotes", { "../sync": "const send = () => ({ answer: Promise.resolve({ ok: true }) });", "./pageCache": "const isPendingNote = () => false, optimisticAddNote = () => \"pending-note-1\", optimisticDismissNote = () => {}, reconcilePageNote = () => {}, rollbackPageNote = () => {};" });
  const el = (extra) => J({ on: "element", name: "Plan", page: "pag_x", version: 1, selector: "div > p:nth-of-type(2)", html: "<p class=\"a\">We ship</p>", ...extra });
  const notes = N.shownOf([
    { id: "not_b", page: "pag_x", version: 2, anchor: "", kind: "text", body: " Whole page ", state: "dismissed", addressed: { by: {}, at: 2, version: 2, how: "Out of scope" }, created_rev: 9 },
    { id: "not_a", page: "pag_x", version: 1, anchor: el({ quote: "We ship in the spring" }), kind: "highlight", body: "Which week?", state: "addressed", addressed: { by: {}, at: 1, version: 2, how: "Week 3 of April." }, created_rev: 4 },
    { id: "not_c", page: "pag_x", version: 2, anchor: J({ on: "image", name: "Plan", shape: { shape: "box", x: 0.1, y: 0.1, w: 0.2, h: 0.2 } }), kind: "draw", body: "", state: "open", created_rev: 11 },
  ]);
  assert.deepEqual(notes.map((n) => [n.id, n.n]), [["not_a", 1], ["not_b", 2], ["not_c", 3]], "numbered oldest first");
  assert.equal(N.placeWords(notes[0]), "“We ship in the spring”");
  assert.equal(N.placeWords({ anchor: N.anchorOf(el({})), kind: "highlight" }), "Paragraph", "an element's kind, never its selector");
  assert.equal(N.placeWords(notes[1]), "Whole deliverable");
  assert.equal(N.placeWords(notes[2]), "Box");
  assert.equal(N.placeWords({ anchor: null, kind: "draw" }), "Drawing", "a drawing the hub cut short");
  assert.equal(N.placeWords({ anchor: N.anchorOf(J({ on: "image", name: "Plan", shape: { shape: "box", x: 0, y: 0, w: 1, h: 1 } })), kind: "draw" }), "Whole deliverable");
  assert.equal(N.placeWords({ anchor: N.anchorOf(el({ quote: "🙂".repeat(60) })), kind: "highlight" }), `“${"🙂".repeat(47)}…”`, "cut on a character's edge, an emoji one character");
  assert.equal(N.standing(notes[0]), "Fixed in v2");
  assert.equal(notes[0].how, "Week 3 of April.");
  assert.equal(N.standing(notes[1]), "Dismissed");
  assert.equal(N.standing(notes[2]), "");
  assert.equal(N.kindFor(null, false), "text");
  assert.equal(N.kindFor(null, true), "voice");
  assert.equal(N.kindFor(N.anchorOf(el({})), false), "highlight");
  assert.equal(N.kindFor(notes[2].anchor, false), "draw");
  assert.equal(N.anchorOf("main > p"), null, "a selector alone is no anchor");
  assert.equal(N.sendBackLabel(1), "Send notes");
  assert.equal(N.sendNotesLabel(1), "Send notes");
  assert.equal(N.sendNotesLabel(0), "Send notes");
  assert.equal(N.sendBackLabel(3), "Send notes (3)");
  const A = await load("asks/askNotes");
  assert.equal(
    A.askNotesText([{ id: "n1", anchor: { on: "image", name: "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FAV", shape: { shape: "pin", x: 0.5, y: 0.25 } }, text: " Too dark " }]),
    "A note on what the ask brings:\n1. Picture, a pin at 50% across, 25% down: Too dark",
    "an attachment never by its id",
  );
  assert.equal(
    A.askNotesText([{ id: "n2", anchor: { on: "image", name: "sha256:497790947d4666760ce38f3c00e852c71fdb66cae849bae8e9ede352719e1581", shape: { shape: "box", x: 0, y: 0, w: 1, h: 1 } }, text: "Legend" }]),
    "A note on what the ask brings:\n1. The whole picture: Legend",
    "a picture the hub keeps by its hash is never named by it",
  );
  assert.equal(A.askNotesText([]), "");
});

/** A tree of plain objects with what `review/marks.ts` reads of an element, for its paths alone. */
function grow([tag, cls, ...kids], parent = null) {
  const el = { tagName: tag.toUpperCase(), id: "", classList: { contains: (c) => c === cls }, parentElement: parent, children: [] };
  el.children = kids.map((k) => grow(k, el));
  return el;
}
/** The same tree with no isolates: their children in their place. */
const bare = ([tag, cls, ...kids]) => [tag, cls, ...kids.map(bare).flatMap((k) => (k[1] === "md-own" ? k.slice(2) : [k]))];
const under = (el) => el.children.flatMap((k) => [k, ...under(k)]);
/** How a path was written before there were isolates (marks.ts at 24086032). */
function pathBefore(el, root) {
  const parts = [];
  for (let at = el; at && at !== root; at = at.parentElement) {
    const tag = at.tagName.toLowerCase();
    const same = Array.from(at.parentElement.children).filter((c) => c.tagName === at.tagName);
    parts.unshift(same.length > 1 ? `${tag}:nth-of-type(${same.indexOf(at) + 1})` : tag);
  }
  return parts.join(" > ");
}

test("a note's path on a to-do or a cell is what it was before their words were isolated, and finds the same element", async () => {
  const M = await load("review/marks");
  let seed = 7;
  const rnd = (n) => (seed = (seed * 48271) % 2147483647) % n;
  const inline = (deep = 0) => Array.from({ length: rnd(4) }, () => [["strong", "a", "code", "em"][rnd(4)], "", ...(deep < 1 ? inline(deep + 1) : [])]);
  const own = () => ["bdi", "md-own", ...inline()];
  const list = (deep) => ["ul", "", ...Array.from({ length: 1 + rnd(3) }, () => item(deep))];
  // Tight, loose and plain items; a tight one may have words again after a list or code in it.
  const item = (deep) => {
    const more = deep < 2 && rnd(2) ? [list(deep + 1)] : [];
    return [
      ["li", "md-todo", ["input", ""], own(), ...more, ...(rnd(2) ? [own()] : [])],
      ["li", "md-todo", ["p", "md-todo", ["input", ""], own()], ...more, ["p", "", ...inline()]],
      ["li", "", ...inline(), ...more],
    ][rnd(3)];
  };
  const row = (cell) => ["tr", "", ...Array.from({ length: 3 }, () => [cell, "", own()])];
  let read = 0;
  for (let i = 0; i < 300; i++) {
    const page = ["div", "", ["div", "", ["h1", ""], list(0), ["p", "", ...inline()], list(0), ["div", "", ["table", "", ["thead", "", row("th")], ["tbody", "", row("td"), row("td")]]]]];
    const now = grow(page), before = grow(bare(page));
    const els = under(now).filter((e) => !e.classList.contains("md-own")), was = under(before);
    assert.equal(els.length, was.length);
    els.forEach((el, k) => {
      const path = pathBefore(was[k], before);
      assert.equal(M.selectorOf(el, now, false), path);
      assert.equal(M.elementAt(now, path), el, path);
      read += 1;
    });
    for (const o of under(now).filter((e) => e.classList.contains("md-own"))) {
      assert.equal(M.heldBy(o), o.parentElement, "a note is on what holds the words");
      assert.equal(M.selectorOf(o, now, false), M.selectorOf(o.parentElement, now, false));
    }
  }
  assert.ok(read > 5000, `${read} elements read`);
  const small = grow(["div", "", ["ul", "", ["li", "md-todo", ["input", ""], ["bdi", "md-own", ["strong", ""]]]]]);
  for (const none of ["ul > li > strong:nth-of-type(2)", "ul > li > em", "ol > li", "ul > li:nth-of-type(2) > strong"]) assert.equal(M.elementAt(small, none), null, none);
});

/** The ask on its own screen (Asks v2, slice 4, Focus): Needs you opens it in the column. */
const card = (title) => `[...document.querySelectorAll('.main.akv')].find((v) => v.querySelector('h1')?.textContent.trim() === ${J(title)})`;
const typeInto = (el, text) => `(() => { const f = ${el}; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(f), 'value').set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
const click = (scope, sel, text) => `[...${scope}.querySelectorAll(${J(sel)})].find((b) => b.textContent.trim() === ${J(text)}).click()`;
/** The labels of the answer bar's buttons, the filled one marked: its comment icon (`.akb-cm`, no words) aside. */
const buttons = (scope) => `[...${scope}.querySelectorAll('.akb .acts > button:not(.akb-cm)')].map((b) => (b.classList.contains('pri') ? '*' : '') + b.textContent.trim())`;
/** Whether a colour is the logo's orange (or near it): never a note's. */
const orangeish = `((c) => { const m = c.match(/\\d+(\\.\\d+)?/g)?.map(Number) ?? []; const [r, g, b] = m; return r > 180 && b < 120 && r - b > 90 && g > 60 && g < 200; })`;

const V1 = "# Launch plan\n\nWe ship in the spring, with the whole team.\n\nThe budget is set at the start of the quarter.";
const V2 = "# Launch plan\n\nWe ship in week 3 of April, with the whole team.\n\nThe budget is set at the start of the quarter.";

for (const [width, height] of [
  [1440, 900],
  [834, 1112],
  [390, 844],
]) {
  test(`a page in an ask at ${width}: inline, noted, sent back, fixed in v2`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    await app.listen();
    try {
      const project = app.world.projects[0];
      const routines = rows(app.hub, "routine");
      const routine = routines.find((r) => r.scope?.project === project) ?? routines[0];
      assert.ok(routine, "the seed has a routine");
      // A routine's run: a thread that takes no messages.
      const ran = madeId(cmd(app.hub, "thread.create", { project, title: `Routine run with a page ${width}`, origin: { kind: "routine", routine: routine.id } }));
      assert.ok(ran, "the run");

      for (const mode of ["ink", "paper"]) {
        const tag = `(${width} ${mode})`;
        if (mode === "paper") {
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
        }
        const page = madeId(cmd(app.hub, "page.create", { project, title: `launch-plan ${tag}.md`, kind: "markdown", content: V1 }));
        assert.ok(page, "the page");
        const TITLE = `Sign off the launch plan ${tag}`;
        const raised = cmd(app.hub, "ask.raise", { thread: ran, title: TITLE, context: "The plan for the spring launch, for you to read before it goes to the team.", parts: [{ kind: "page", page }] });
        assert.ok(rows(app.hub, "ask").some((a) => a.title === TITLE && a.state === "open"), J(raised).slice(0, 600));
        const ask = rows(app.hub, "ask").find((a) => a.title === TITLE);
        const part = ask.parts[0];

        step(`${tag} Needs you: the page is drawn on the ask's own screen`);
        await inFocus(app, TITLE);
        const c = card(TITLE);
        await app.until(`(${c}?.querySelector('.pgr .pgc [data-markdown=h1]')?.textContent ?? '').startsWith('Launch plan')`, 20_000);
        assert.deepEqual(await app.run(buttons(c)), ["*Approve", "Request changes", "Answer in words"], "nothing noted: Approve leads");
        assert.equal(await app.run(`${c}.querySelector('.pgr .pgr-b')?.textContent.trim()`), "v1");
        assert.equal(await app.run(`!!${c}.querySelector('.pgr .pgr-vs')`), false, "one version: no switch");

        step(`${tag} Add notes, a paragraph, its words: a note on the page, numbered in ink`);
        await app.run(click(`${c}.querySelector('.pgr-a')`, "button", "Add notes"));
        await app.until(`${c}.querySelector('.pgr .rvpg')?.classList.contains('on')`);
        await app.run(`${c}.querySelector('.pgr .rvpg [data-markdown=p], .pgr .rvpg p').scrollIntoView({ block: 'center' })`);
        await app.run(`${c}.querySelector('.pgr .rvpg p').click()`);
        await app.until(`!!${c}.querySelector('.pgr .cmb textarea')`);
        assert.equal(await app.run(`${c}.querySelector('.pgr .cmb textarea').getAttribute('aria-label')`), "Note");
        await app.run(typeInto(`${c}.querySelector('.pgr .cmb textarea')`, "Say which week."));
        await app.run(click(`${c}.querySelector('.pgr .cmb')`, "button", "Add note"));
        await app.until(`${c}.querySelectorAll('.pgr .pgn li').length === 1 && !!${c}.querySelector('.pgr .rvpg .rvn.el')`, 15_000);
        const mark = await app.run(`(() => { const m = ${c}.querySelector('.pgr .rvpg .rvn.el'); const s = getComputedStyle(m); return { text: m.textContent.trim(), bg: s.backgroundColor, color: s.color, ring: s.boxShadow }; })()`);
        assert.equal(mark.text, "1");
        assert.equal(await app.run(`${orangeish}(${J(mark.bg)})`), false, `a note's mark is never orange: ${J(mark)}`);
        assert.ok(/2px/.test(mark.ring), `a hard 2px ring: ${J(mark)}`);
        const listed = await app.run(`${c}.querySelector('.pgr .pgn li').textContent`);
        assert.ok(listed.includes("We ship in the spring") && listed.includes("Say which week.") && listed.includes("v1"), listed);
        assert.ok(!/pag_|not_|nth-of-type|>/.test(listed), `no ids or selectors in the list: ${listed}`);
        await app.until(`${J(J(["*Send notes", "Approve", "Answer in words"]))} === JSON.stringify(${buttons(c)})`, 10_000);
        if (SHOTS) await app.shot(join(SHOTS, `ask-page-noted-${width}-${mode}.png`));
        // Drawn at once, before the hub has it (Wave Instant-Client, #33256): the hub's read follows.
        let read1;
        for (const end = Date.now() + 15_000; ; await sleep(150)) {
          read1 = await app.run(`__pill.the().page(${J(page)})`);
          if (read1.open_notes === 1 || Date.now() > end) break;
        }
        assert.equal(read1.open_notes, 1);
        const note1 = read1.notes[0];
        assert.deepEqual([note1.kind, note1.state, note1.version, note1.body], ["highlight", "open", 1, "Say which week."]);
        const anchor1 = JSON.parse(note1.anchor);
        assert.equal(anchor1.on, "element");
        assert.ok(!anchor1.selector.includes("#"), anchor1.selector);

        step(`${tag} the agent's version 2 addresses it: Version 1 / Version 2, Fixed in v2, Approve leads again`);
        const v2 = cmd(app.hub, "page.add_version", { page, content: V2 });
        assert.ok(v2.ok !== false, J(v2).slice(0, 300));
        const addressed = cmd(app.hub, "note.address", { note: note1.id, version: 2, how: "Week 3 of April." });
        assert.ok(addressed.ok !== false, J(addressed).slice(0, 300));
        // Coming back to the app reads the page again.
        await app.run(`window.dispatchEvent(new Event('focus'))`);
        await app.until(`${c}.querySelector('.pgr .pgr-b')?.textContent.trim() === 'v2'`, 15_000);
        await app.until(`(${c}.querySelector('.pgr .pgc')?.textContent ?? '').includes('week 3 of April')`);
        const vs = await app.run(`[...${c}.querySelectorAll('.pgr .pgr-vs button')].map((b) => [b.textContent.trim(), b.getAttribute('aria-pressed')])`);
        assert.deepEqual(vs, [["Version 1", "false"], ["Version 2", "true"]]);
        const fixed = await app.run(`${c}.querySelector('.pgr .pgn li').textContent`);
        assert.ok(fixed.includes("Fixed in v2") && fixed.includes("Week 3 of April."), fixed);
        await app.until(`${J(J(["*Approve", "Request changes", "Answer in words"]))} === JSON.stringify(${buttons(c)})`, 10_000);
        assert.equal(await app.run(`!!${c}.querySelector('.pgr .rvpg .rvn.el')`), false, "a v1 note is not marked on v2");
        await app.run(click(`${c}.querySelector('.pgr .pgr-vs')`, "button", "Version 1"));
        await app.until(`(${c}.querySelector('.pgr .pgc')?.textContent ?? '').includes('in the spring') && !!${c}.querySelector('.pgr .rvpg .rvn.el.done')`, 15_000);
        assert.equal(await app.run(`!!${c}.querySelector('.pgr .pgr-a button[aria-pressed]')`), false, "an earlier version is read, never noted");
        if (SHOTS) await app.shot(join(SHOTS, `ask-page-v1-${width}-${mode}.png`));
        await app.run(click(`${c}.querySelector('.pgr .pgr-vs')`, "button", "Version 2"));
        await app.until(`(${c}.querySelector('.pgr .pgc')?.textContent ?? '').includes('week 3 of April')`);

        step(`${tag} a note dismissed counts no more`);
        await app.run(click(`${c}.querySelector('.pgr-a')`, "button", "Add notes"));
        await app.until(`${c}.querySelector('.pgr .rvpg')?.classList.contains('on')`);
        await app.run(`${c}.querySelectorAll('.pgr .rvpg p')[1].click()`);
        await app.until(`!!${c}.querySelector('.pgr .cmb textarea')`);
        await app.run(typeInto(`${c}.querySelector('.pgr .cmb textarea')`, "Name the budget's owner."));
        await app.run(click(`${c}.querySelector('.pgr .cmb')`, "button", "Add note"));
        await app.until(`${c}.querySelectorAll('.pgr .pgn li').length === 2`, 15_000);
        await app.until(`JSON.stringify(${buttons(c)}).includes('*Send notes')`);
        // Drawn at once, it can be dismissed once the hub has named it (Wave Instant-Client, #33256).
        await app.until(`!!${c}.querySelector('.pgr .pgn button[aria-label="Dismiss note 2"]')`, 15_000);
        await app.run(`${c}.querySelector('.pgr .pgn button[aria-label="Dismiss note 2"]').click()`);
        await app.until(`(${c}.querySelectorAll('.pgr .pgn li')[1]?.textContent ?? '').includes('Dismissed')`, 15_000);
        await app.until(`${J(J(["*Approve", "Request changes", "Answer in words"]))} === JSON.stringify(${buttons(c)})`, 10_000);
        // Drawn dismissed at once, before the hub has it (Wave Instant-Client, #33256): the hub's read follows.
        let read2;
        for (const end = Date.now() + 15_000; ; await sleep(150)) {
          read2 = await app.run(`__pill.the().page(${J(page)})`);
          if (read2.notes[1]?.state !== "open" || Date.now() > end) break;
        }
        assert.deepEqual(read2.notes.map((n) => n.state), ["addressed", "dismissed"]);
        assert.equal(read2.open_notes, 0);

        step(`${tag} one more note, and Send back: the answer is no, its comment free of the notes`);
        await app.run(`${c}.querySelector('.pgr .rvpg h1').click()`);
        await app.until(`!!${c}.querySelector('.pgr .cmb textarea')`);
        await app.run(typeInto(`${c}.querySelector('.pgr .cmb textarea')`, "A shorter title."));
        await app.run(click(`${c}.querySelector('.pgr .cmb')`, "button", "Add note"));
        await app.until(`JSON.stringify(${buttons(c)}).includes('*Send notes')`, 15_000);
        const overflow = await app.run(`(() => { const out = []; const r = ${c}.getBoundingClientRect(); for (const e of ${c}.querySelectorAll('*')) { const b = e.getBoundingClientRect(); if (b.width && (b.right > r.right + 0.5 || b.left < r.left - 0.5) && !e.closest('.pgr-c, .pgr-vs')) { const o = e.offsetParent; out.push(e.tagName + '.' + (e.getAttribute('class') ?? '') + ' ' + b.left + '..' + b.right + ' (card ' + r.left + '..' + r.right + '; placed by ' + (o ? o.tagName + '.' + (o.getAttribute('class') ?? '') : 'none') + ')'); } } return out; })()`);
        assert.deepEqual(overflow, [], `${tag}: nothing runs past the card`);
        assert.deepEqual(await app.run(srOutside(c)), [], `${tag}: every screen reader's words placed on the card`);
        assert.deepEqual(await app.run(bareControls), [], `${tag}: a bare control`);
        if (SHOTS) await app.shot(join(SHOTS, `ask-page-sendback-${width}-${mode}.png`));
        await app.run(click(`${c}.querySelector('.akb .acts')`, "button", "Send notes"));
        const answer = await waitFor("sent back", () => rows(app.hub, "ask").find((a) => a.title === TITLE)?.parts?.[0]?.answer ?? null);
        assert.deepEqual(answer.value, { kind: "no" });
        assert.equal(answer.note ?? "", "", "the page's notes are on the page, not in the comment");
        assert.equal(part.spec.page, page);

        step(`${tag} read in full: the same page, its notes and versions, on a large ask`);
        const page2 = madeId(cmd(app.hub, "page.create", { project, title: `release-notes ${tag}.md`, kind: "markdown", content: V1 }));
        const BIG = `Ship the plan and its notes ${tag}`;
        cmd(app.hub, "ask.raise", {
          thread: ran,
          title: BIG,
          context: "Two things to settle before Friday.",
          parts: [
            { id: "page", kind: "page", page: page2 },
            { id: "go", kind: "approve", action: "Send it to the team", does: "Posts it in the team channel.", where: "The team channel", undo: "Delete the post." },
          ],
        });
        await inFocus(app, BIG);
        const pane = card(BIG);
        await app.until(`(${pane}?.querySelector('[data-part="page"] .pgr.full .pgc [data-markdown=h1]')?.textContent ?? '').startsWith('Launch plan')`, 20_000);
        await app.run(click(`${pane}.querySelector('[data-part="page"] .pgr.full .pgr-a')`, "button", "Add notes"));
        await app.until(`${pane}.querySelector('[data-part="page"] .pgr.full .rvpg')?.classList.contains('on')`);
        await app.run(`${pane}.querySelector('[data-part="page"] .pgr.full .rvpg p').click()`);
        await app.until(`!!${pane}.querySelector('[data-part="page"] .pgr.full .cmb textarea')`);
        await app.run(typeInto(`${pane}.querySelector('[data-part="page"] .pgr.full .cmb textarea')`, "Read in full, noted here."));
        await app.run(click(`${pane}.querySelector('[data-part="page"] .pgr.full .cmb')`, "button", "Add note"));
        await app.until(`[...${pane}.querySelectorAll('[data-part="page"] .pgr.full .pgn li')].some((li) => li.textContent.includes('Read in full, noted here.'))`, 15_000);
        // On a page among several questions, its verdict rows count the same note.
        await app.until(`[...${pane}.querySelectorAll('[data-part="page"] .aop-o')].some((o) => o.textContent.includes('Send notes'))`, 15_000);
      }
      const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
      assert.deepEqual(errors, [], "no errors on the console");
    } finally {
      await app.close();
    }
  });
}

test("a note the hub refuses keeps its words, and notes on a picture go with a choice", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const project = app.world.projects[0];
    const routines = rows(app.hub, "routine");
    const routine = routines.find((r) => r.scope?.project === project) ?? routines[0];
    const ran = madeId(cmd(app.hub, "thread.create", { project, title: "Routine run, refusals and pictures", origin: { kind: "routine", routine: routine.id } }));
    assert.ok(ran, "the run");

    step("a page at its open notes' limit: a note refused keeps its words, and says why");
    const page = madeId(cmd(app.hub, "page.create", { project, title: "full-page.md", kind: "markdown", content: V1 }));
    for (let n = 0; n < 200; n++) {
      const out = cmd(app.hub, "note.add", { page, kind: "text", body: `Note ${n}` });
      assert.ok(out.ok !== false, J(out).slice(0, 200));
    }
    const FULL = "Sign off the full page";
    cmd(app.hub, "ask.raise", { thread: ran, title: FULL, context: "A page with many notes already.", parts: [{ kind: "page", page }] });
    const row = (title) => `[...document.querySelectorAll('.main .ar')].find((r) => r.querySelector('.l1 .pal-t')?.textContent === ${J(title)})`;
    const openRow = async (title) => {
      await inFocus(app, title);
    };
    await openRow(FULL);
    const c = card(FULL);
    await app.until(`!!${c}?.querySelector('.pgr .rvpg p')`, 20_000);
    await app.until(`JSON.stringify(${buttons(c)}).includes('*Send notes (200)')`, 15_000);
    await app.run(click(`${c}.querySelector('.pgr-a')`, "button", "Add notes"));
    await app.until(`${c}.querySelector('.pgr .rvpg')?.classList.contains('on')`);
    await app.run(`${c}.querySelector('.pgr .rvpg p').click()`);
    await app.until(`!!${c}.querySelector('.pgr .cmb textarea')`);
    await app.run(typeInto(`${c}.querySelector('.pgr .cmb textarea')`, "Kept after a refusal."));
    await app.run(click(`${c}.querySelector('.pgr .cmb')`, "button", "Add note"));
    await app.until(`(${c}.querySelector('.pgr .ask-err')?.textContent ?? '').includes('too many open notes')`, 15_000);
    assert.equal(await app.run(`${c}.querySelector('.pgr .cmb textarea')?.value`), "Kept after a refusal.", "the words are still there to send again");
    assert.equal(await app.run(`${c}.querySelectorAll('.pgr .pgn li').length`), 200, "nothing added");

    step("a choice, and two notes on the picture it brings: chips on the ask, one removed");
    const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
    const kept = cmd(app.hub, "picture.upload", { data: PNG });
    const at = kept?.result?.output?.at ?? kept?.output?.at ?? kept?.result?.at ?? null;
    assert.ok(at, J(kept).slice(0, 300));
    const PICK = "Which chart goes on the dashboard";
    const raisedPick = cmd(app.hub, "ask.raise", {
      thread: ran,
      title: PICK,
      context: "Two charts of the same week, for the dashboard's front page.",
      attachments: [{ kind: "picture", at }],
      parts: [{ kind: "choice", question: "Which chart?", options: [{ id: "bars", label: "Bars", consequence: "Shows each week." }, { id: "line", label: "Line", consequence: "Shows the trend." }] }],
    });
    const ask = rows(app.hub, "ask").find((a) => a.title === PICK && a.state === "open");
    assert.ok(ask, J(raisedPick).slice(0, 600));
    await openRow(PICK);
    const k = card(PICK);
    // The ask's own screen is the whole of it: what it brings is listed under Attached.
    const pane = k;
    const picture = `[...${pane}.querySelectorAll('.lge li button.ln')].find((b) => b.textContent.trim() === 'Picture')`;
    await app.until(`!!${picture}`, 20_000);
    for (const [i, words] of ["Label the axes.", "Drop the gridlines."].entries()) {
      await app.run(`${picture}.click()`);
      await app.until(`(() => { const i = document.querySelector('.dlo img.dla-img'); return !!i && i.complete && i.naturalWidth > 0; })()`, 15_000);
      const field = `document.querySelector('.dlo .dlv-notes-field textarea')`;
      if (!(await app.run(`!!${field}`))) await app.run(`document.querySelector('.dlo .dlv-notes-btn').click()`);
      await app.until(`!!${field}`);
      await app.run(typeInto(field, words));
      await app.run(`document.querySelector('.dlo .dlv-notes-field button[type=submit]').click()`);
      await app.until(`(document.querySelector('.dlo .dlo-count')?.textContent ?? '').trim() === ${J(i === 0 ? "1 note" : `${i + 1} notes`)}`);
      await app.run(`document.querySelector('.dlo .dlo-done').click()`);
      await app.until(`!document.querySelector('.dlo')`);
    }
    // Once, under the question the notes go with.
    await app.until(`${k}.querySelectorAll('.akq .ank .ankc').length === 2`, 10_000);
    assert.equal(await app.run(`${k}.querySelectorAll('.ank').length`), 1, "one list of chips on the ask");
    // The chip names the picture and says all of it, as tokens; the answer's words say it as a sentence.
    assert.equal(await app.run(`${k}.querySelector('.ank .ankc .ankw').textContent.endsWith('Whole image')`), true);
    await app.run(`${k}.querySelector('.ank button[aria-label="Remove note 2"]').click()`);
    await app.until(`${k}.querySelectorAll('.akq .ank .ankc').length === 1`);

    step("Choose: the choice, and the note left, in its comment");
    await app.run(`${k}.querySelector('.aop-o input[value="bars"]').click()`);
    await app.until(`${k}.querySelector('.akb .btn.pri')?.textContent.trim() === 'Bars'`);
    await app.run(`${k}.querySelector('.akb .btn.pri').click()`);
    const answer = await waitFor("chosen", () => rows(app.hub, "ask").find((a) => a.title === PICK)?.parts?.[0]?.answer ?? null);
    assert.deepEqual(answer.value, { kind: "chosen", options: ["bars"] });
    assert.match(answer.note ?? "", /1\. The whole picture: Label the axes\./, J(answer));
    assert.ok(!(answer.note ?? "").includes("gridlines"), "the note removed is not sent");
  } finally {
    await app.close();
  }
});

/** A page of to-dos, tight, nested and loose, and a table, each with bold, a link or code in it. */
const TODOS = [
  "# Rolling back",
  "",
  "- [ ] Drain the **edge** first, read [the guide](https://example.com/guide) and run `drain`.",
  "- [x] Tell the team.",
  "  - [ ] Then **its** twin.",
  "",
  "And after it:",
  "",
  "- [ ] Count **them** again, then `close`.",
  "",
  "- [x] Write it down.",
  "",
  "| Step | Note |",
  "| --- | --- |",
  "| Roll **back** | See [the log](https://example.com/log) |",
  "| Close `it` | Done. |",
].join("\n");
/** Notes' paths as they were kept before the words of a to-do and a cell were isolated, and the words each is on. */
const KEPT = [
  ["div > ul:nth-of-type(1) > li:nth-of-type(1)", "Drain the edge first, read the guide and run drain."],
  ["div > ul:nth-of-type(1) > li:nth-of-type(1) > strong", "edge"],
  ["div > ul:nth-of-type(1) > li:nth-of-type(1) > a", "the guide"],
  ["div > ul:nth-of-type(1) > li:nth-of-type(1) > code", "drain"],
  ["div > ul:nth-of-type(1) > li:nth-of-type(2) > ul > li > strong", "its"],
  ["div > ul:nth-of-type(2) > li:nth-of-type(1) > p", "Count them again, then close."],
  ["div > ul:nth-of-type(2) > li:nth-of-type(1) > p > code", "close"],
  ["div > div > table > tbody > tr:nth-of-type(1) > td:nth-of-type(1) > strong", "back"],
  ["div > div > table > tbody > tr:nth-of-type(1) > td:nth-of-type(2) > a", "the log"],
  ["div > div > table > tbody > tr:nth-of-type(2) > td:nth-of-type(1) > code", "it"],
];

test("notes on a to-do's and a cell's words: those kept before keep their place, a new one is on the item or the cell, its number clear of the box", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const project = app.world.projects[0];
    const routines = rows(app.hub, "routine");
    const routine = routines.find((r) => r.scope?.project === project) ?? routines[0];
    const ran = madeId(cmd(app.hub, "thread.create", { project, title: "Routine run, to-dos noted", origin: { kind: "routine", routine: routine.id } }));
    const page = madeId(cmd(app.hub, "page.create", { project, title: "rolling-back.md", kind: "markdown", content: TODOS }));
    for (const [selector, quote] of KEPT) {
      const out = cmd(app.hub, "note.add", { page, version: 1, kind: "highlight", anchor: J({ on: "element", name: "rolling-back.md", page, version: 1, selector, quote }), body: `On ${quote}` });
      assert.ok(out.ok !== false, J(out).slice(0, 300));
    }
    const TITLE = "Sign off the roll back";
    cmd(app.hub, "ask.raise", { thread: ran, title: TITLE, context: "The steps to roll back, for you to read first.", parts: [{ kind: "page", page }] });
    await inFocus(app, TITLE);
    const c = card(TITLE);
    const pg = `${c}.querySelector('.pgr .rvpg')`;
    await app.until(`${pg}?.querySelectorAll('.pgc input[type=checkbox]').length === 5 && ${pg}.querySelectorAll('.pgc td').length === 4`, 20_000);
    const count = (n) => app.until(`${pg}.querySelectorAll('.rvn.el').length === ${n}`, 15_000).catch(async () => assert.fail(`${await app.run(`${pg}.querySelectorAll('.rvn.el').length`)} of ${n} notes show their number`));

    // Each number stands 8px before its own element, level with its first line; how much of any box it covers. `where`:
    // each note's element, read here from the page as drawn: by its words, among what may be noted.
    const spots = (notes) => app.run(`(() => {
      const pg = ${pg}, words = (e) => e.textContent.replace(/\\s+/g, ' ').trim(), boxes = [...pg.querySelectorAll('.pgc input[type=checkbox]')].map((b) => b.getBoundingClientRect());
      const own = (e) => { const c = e.cloneNode(true); c.querySelectorAll('ul').forEach((u) => u.remove()); return words(c); };
      return ${J(notes)}.map(([n, tag, quote]) => {
        const el = [...pg.querySelectorAll('.pgc ' + tag)].find((e) => own(e) === quote), mark = [...pg.querySelectorAll('.rvn.el')].find((m) => m.textContent.trim() === String(n));
        if (!el || !mark) return { n, tag, quote, el: !!el, mark: !!mark };
        const e = el.getBoundingClientRect(), m = mark.getBoundingClientRect();
        const covers = boxes.some((b) => m.left < b.right - 0.5 && m.right > b.left + 0.5 && m.top < b.bottom - 0.5 && m.bottom > b.top + 0.5);
        return { n, tag, quote, off: [Math.abs(m.right - (e.left - 8)), Math.abs((m.top + m.bottom) / 2 - (e.top + Math.min(e.height, 24) / 2))].map(Math.round), covers };
      });
    })()`);
    const placed = async (notes, where) => {
      // Read once the page's fonts are in and a frame is drawn with them: a number follows its words as they move (the
      // code font arriving makes their lines taller) with the next frame, and between the two it is where they were.
      await app.run("(globalThis.__drawn = false, document.fonts.ready.then(() => requestAnimationFrame(() => requestAnimationFrame(() => (__drawn = true)))), true)");
      await app.until("__drawn", 10_000);
      const got = await spots(notes);
      console.log(`${where}: ${got.filter((s) => s.off && Math.max(...s.off) <= 1).length} of ${notes.length} numbers by their own words, ${got.filter((s) => s.covers).length} over a box`);
      assert.deepEqual(got.filter((s) => !s.off || Math.max(...s.off) > 1), [], `${where}: a number away from its words`);
      // A word's own number stands before that word, as ever; one on an item, a paragraph or a cell is clear of the box.
      assert.deepEqual(got.filter((s) => s.covers && /^(li|p|td|th)$/.test(s.tag)), [], `${where}: a number over a to-do's box`);
    };
    const old = KEPT.map(([path, quote], i) => [i + 1, path.split(" > ").at(-1).replace(/:.*/, ""), quote]);

    step("notes kept before: every one shows its number, by its own words, either way");
    await count(KEPT.length);
    await placed(old, "kept before, left to right");

    step("the words of a to-do or a cell pressed: the item, the paragraph or the cell is outlined, named and kept whole");
    await app.run(click(`${c}.querySelector('.pgr-a')`, "button", "Add notes"));
    await app.until(`${pg}.classList.contains('on')`);
    const PRESSED = [
      ["li", "Drain the edge first, read the guide and run drain.", KEPT[0][0], `.pgc > ul:nth-of-type(1) > li:nth-of-type(1) > .md-own`],
      ["li", "Then its twin.", "div > ul:nth-of-type(1) > li:nth-of-type(2) > ul > li", `.pgc > ul:nth-of-type(1) ul .md-own`],
      ["p", "Count them again, then close.", KEPT[5][0], `.pgc > ul:nth-of-type(2) > li:nth-of-type(1) .md-own`],
      ["td", "Roll back", "div > div > table > tbody > tr:nth-of-type(1) > td:nth-of-type(1)", `.pgc tbody td`],
      ["th", "Note", "div > div > table > thead > tr > th:nth-of-type(2)", `.pgc th:nth-of-type(2)`],
      ["strong", "edge", KEPT[1][0], `.pgc > ul:nth-of-type(1) > li:nth-of-type(1) strong`],
      ["a", "the log", KEPT[8][0], `.pgc td a`],
    ];
    const keep = async (words) => {
      await app.until(`!!${c}.querySelector('.pgr .cmb textarea')`);
      const says = await app.run(`${c}.querySelector('.pgr .cmb').textContent`);
      await app.run(typeInto(`${c}.querySelector('.pgr .cmb textarea')`, words));
      await app.run(click(`${c}.querySelector('.pgr .cmb')`, "button", "Add note"));
      return says;
    };
    let n = KEPT.length;
    for (const [tag, quote, , sel] of PRESSED) {
      const el = `${pg}.querySelector(${J(sel)})`;
      await app.run(`(${el}.dispatchEvent(new PointerEvent('pointerover', { bubbles: true })), true)`);
      await app.until(`!!${pg}.querySelector('.rvr')`);
      const ring = await app.run(`(() => { const r = ${pg}.querySelector('.rvr').getBoundingClientRect(), e = ${el}.closest(${J(tag)}).getBoundingClientRect(); return [r.left - e.left + 2, r.top - e.top + 2, r.width - e.width - 4, r.height - e.height - 4].map((v) => Math.round(Math.abs(v))); })()`);
      assert.ok(ring.every((v) => v <= 4), `${tag} “${quote}”: the outline is round it whole: off by ${J(ring)}`);
      await app.run(`(${el}.click(), true)`);
      const says = await keep(`New on ${quote}`);
      assert.ok(says.includes(`${tag}, “${quote.slice(0, 20)}`), `the box names it: ${says}`);
      await count(++n);
    }

    step("words selected across a to-do's bold: the note is on the item, its quote the words");
    await app.run(`(() => { const own = ${pg}.querySelector('.pgc > ul > li > .md-own'), r = document.createRange(); r.setStart(own.firstChild, 0); r.setEnd(own.querySelector('strong').firstChild, 4); const s = getSelection(); s.removeAllRanges(); s.addRange(r); own.dispatchEvent(new PointerEvent('pointerup', { bubbles: true })); return true; })()`);
    await keep("New on the words");
    await count(++n);
    await app.run(`(getSelection().removeAllRanges(), true)`);

    let read;
    for (const end = Date.now() + 15_000; ; await sleep(150)) {
      read = await app.run(`__pill.the().page(${J(page)})`);
      if (read.notes.length === n || Date.now() > end) break;
    }
    const kept = PRESSED.map(([, quote]) => JSON.parse(read.notes.find((x) => x.body === `New on ${quote}`).anchor));
    kept.forEach((a, i) => assert.deepEqual([a.selector, a.quote], [PRESSED[i][2], PRESSED[i][1]], "the path it would have had before"));
    const across = JSON.parse(read.notes.find((x) => x.body === "New on the words").anchor);
    assert.deepEqual([across.selector, across.quote], [KEPT[0][0], "Drain the edge"]);
    for (const a of [...kept, across]) assert.doesNotMatch(a.html, /bdi|md-own/, `no isolate in what an agent reads: ${a.html}`);
    for (const a of [kept[0], kept[1], kept[2], across]) assert.match(a.html, /^<(li|p)\b[^>]*><input [^>]*type="checkbox"[^>]*> \w/, `the to-do's box with its words: ${a.html}`);
    assert.match(kept[0].html, /Drain the <strong[^>]*>edge<\/strong> first, read <a [^>]*>the guide<\/a> and run <code[^>]*>drain<\/code>\.<\/li>$/);
    assert.match(kept[3].html, /^<td\b[^>]*>Roll <strong[^>]*>back<\/strong><\/td>$/, `the cell whole: ${kept[3].html}`);

    // Numbered as the page numbers them, oldest first.
    const order = [...read.notes].sort((a, b) => a.created_rev - b.created_rev).map((x) => x.body);
    const all = [...old, ...PRESSED.map(([tag, quote]) => [order.indexOf(`New on ${quote}`) + 1, tag, quote]), [order.indexOf("New on the words") + 1, "li", KEPT[0][1]]];
    await placed(all, "kept before and new, left to right");
    const shot = async (dir) => SHOTS && (await app.run(`(${pg}.scrollIntoView({ block: 'start' }), true)`), await sleep(300), await app.shot(join(SHOTS, `ask-page-todos-${dir}.png`)));
    await shot("ltr");
    step("the page turned where it stands, its cells' words isolated since: every number still by its own words, a cell's words pressed are the cell");
    assert.equal(await app.run(`${pg}.querySelectorAll(':is(td, th) > .md-own').length`), 0);
    await app.run(`(document.documentElement.dir = 'rtl', true)`);
    await app.until(`${pg}.querySelectorAll('td > .md-own').length === 4`, 10_000);
    await count(n);
    await placed(all, "turned right to left where it stands");
    await app.run(`(${pg}.querySelector('.pgc tbody tr:nth-of-type(2) td .md-own').click(), true)`);
    await keep("New on a cell turned");
    await count(++n);
    const turnedNote = `(async () => (await __pill.the().page(${J(page)})).notes.find((x) => x.body === "New on a cell turned")?.anchor ?? "")()`;
    await app.until(turnedNote, 15_000);
    const on = JSON.parse(await app.run(turnedNote));
    assert.equal(on.selector, "div > div > table > tbody > tr:nth-of-type(2) > td:nth-of-type(1)", "the path it would have left to right");
    assert.doesNotMatch(on.html, /bdi|md-own/);

    step("the same right to left, the page opened there anew");
    await app.run(`(document.documentElement.dir = 'rtl', __pill.go({ project: ${J(project)}, screen: { kind: "needs" } }), true)`);
    await app.until(`!${c}`, 10_000);
    await inFocus(app, TITLE);
    await count(n);
    await placed(all, "kept before and new, right to left");
    await shot("rtl");
  } finally {
    await app.close();
  }
});
