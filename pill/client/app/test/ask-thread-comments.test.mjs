// In a thread, the ask card takes a comment beside its answer (#17930): "Add a comment" sits in the row before
// Dismiss (Dismiss stays last; no More and no Answer in words there, the composer is below), opens the comment
// field inside the card with the focus in it, and every kind that takes a note (an approval, a choice, a file, a script
// approval) sends what was typed as the answer's `note`, which the card then shows under the part's decision. At 1440
// (mouse), 834 and 390 (finger), in Dark and in Light. `PILL_SHOTS=<dir>` keeps a picture of each cell: the card at
// rest, the comment field open with words in it, and the script approval's field open.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { bareControls } from "./controls.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(HERE, "../../../target/release/pill-hub");
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const SHOTS = process.env.PILL_SHOTS || "";
const CROP = process.env.PILL_SHOTS_CROP === "1";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
/** A command as the member, or as `thread` when named; refused, what the hub said, as `{ ok: false, said }`. */
const cmd = (hub, name, args, thread) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    const said = `${e.stdout ?? ""}${e.stderr ?? ""}`;
    try {
      return { ok: false, ...JSON.parse(String(e.stdout ?? "")), said };
    } catch {
      return { ok: false, said };
    }
  }
};
const askRow = (hub, title) => rows(hub, "ask").find((a) => a.title === title);
const partAnswer = (hub, title, i = 0) => askRow(hub, title)?.parts?.[i]?.answer ?? null;

const waitFor = async (what, get, ms = 15_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await new Promise((r) => setTimeout(r, 120));
  }
};

const CONTEXT = "The venue wrote back this morning and needs our answers before Friday, or both dates go to another booking.";

// The source holds the wiring the browser test reads below; checked without Chrome too.
test("the card in a thread wires Add a comment apart from Answer in words, before the trail", () => {
  const src = readFileSync(resolve(HERE, "../src/asks/AskCard.tsx"), "utf8");
  assert.match(src, /words=\{props\.inThread \? false : wordsTaken\(a\(\), p\(\)\)\}\s*note=\{wordsTaken\(a\(\), p\(\)\)\}/, "Part: no Answer in words in a thread, a comment wherever words are taken");
  assert.match(src, /asker=\{askerName\(thread\(\), role\(\)\)\}\s*note=\{wordsTaken\(a\(\), p\(\)\)\}/, "ScriptPart: the same comment");
  // Each row draws its toggle before its trail, so Dismiss stays the row's last button.
  for (const [name, re] of [
    ["Acts", /<Show when=\{note\(\)\}>\s*<NoteToggle ask=\{props\.ask\} part=\{props\.part\} \/>\s*<\/Show>\s*\{props\.trail\}/],
    ["Choose", /<Show when=\{props\.note \?\? props\.words !== false\}>\s*<NoteToggle ask=\{props\.ask\} part=\{props\.part\} \/>\s*<\/Show>\s*\{props\.trail\}/],
    ["FileAnswer", /<Show when=\{props\.note \?\? props\.words\}>\s*<NoteToggle ask=\{props\.ask\} part=\{props\.part\} \/>\s*<\/Show>\s*\{props\.trail\}/],
    ["ScriptPart", /<Show when=\{props\.note\}>\s*<NoteToggle ask=\{props\.ask\} part=\{props\.part\} \/>\s*<\/Show>\s*\{props\.trail\?\.\(\)\}/],
  ]) assert.match(src, re, name);
  // Left out by the ask's own screen, a comment goes where words do, as before.
  assert.match(src, /const note = \(\) => props\.note \?\? props\.words !== false;/, "Acts");
  assert.match(src, /const note = \(\) => props\.note \?\? props\.words;/, "PartControls");
  assert.match(src, /<NoteField ask=\{props\.ask\} part=\{props\.part\} \/>\s*<div class="acts akb-acts">/, "ScriptPart's field above its row");
  // No reading rule (#19888): the script's blocks are only shown, never watched to their end, so nothing measures what
  // the thread's sticky bar (comment field and all) covers, inside its scroller or out.
  const blocks = readFileSync(resolve(HERE, "../src/asks/ReviewBlocks.tsx"), "utf8");
  const program = blocks.slice(blocks.indexOf("function ProgramBlock("), blocks.indexOf("export function usePlaceNames("));
  assert.ok(program.length > 0, "ProgramBlock is there");
  for (const gone of ["IntersectionObserver", "MutationObserver", "ResizeObserver", "onRead", "const bar = ", "const article = ", "const root = ", "barHeight", "akv-prog-end"]) assert.ok(!program.includes(gone), `ProgramBlock: no ${gone}`);
  assert.match(program, /<KitCode code=\{p\(\)\.text\}/, "the program is drawn whole by the kit's code block");
  const fixes = readFileSync(resolve(HERE, "../src/design/asks-fixes.css"), "utf8");
  assert.match(fixes, /\.bd \.ask-scp \.akb>\.anote,\.bd \.ask-scp \.akb>\.anote\+\.acts\{margin:0\}/, "the margin reset only in the script bar");
  assert.match(fixes, /\.bd \.phn \.ask-scp \.akb\{position:static;margin-inline:0;padding-bottom:16px;border-radius:var\(--u-r-panel\)\}/, "on the phone the thread's script bar is not docked");
  // Nor on a short screen (a phone on its side): with its comment open the sticky bar grew taller than the scroller.
  assert.match(fixes, /@media \(max-height:560px\)\{\.bd \.ask-scp \.akb\{position:static;border-radius:var\(--u-r-panel\)\}\}/, "on a short screen the thread's script bar is not docked");
  // The hint names its asker inside a sentence: "The assistant" from a small letter.
  assert.match(src, /Decline tells \{whoMid\(props\.asker\)\} no, and it is not offered in that thread again\./, "the script hint's asker mid-sentence");
});

const BROWSER = !!process.env.CHROME;
const card = (title) => `document.querySelector(${J(`.th article.ask[aria-label="${title}"]`)})`;
const pt = (title, i) => `${card(title)}.querySelectorAll('.pt')[${i}]`;
const typeInto = (el, text) => `(() => { const f = ${el}; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(f), 'value').set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
const click = (scope, sel, text) => `(() => { const all = [...${scope}.querySelectorAll(${J(sel)})]; const b = all.find((b) => b.textContent.trim() === ${J(text)}); if (!b) throw new Error('no ' + ${J(text)} + ' in ' + ${J(sel)} + ': ' + JSON.stringify(all.map((x) => x.textContent.trim().slice(0, 40)))); b.click(); })()`;
/** A row's buttons in order: their words, and which is Dismiss. */
const rowOf = (scope) => `(() => { const a = ${scope}.querySelector('.acts'); return [...a.querySelectorAll('button')].filter((b) => b.getClientRects().length).map((b) => b.classList.contains('ask-dms') ? 'Dismiss' : b.textContent.trim()); })()`;
const PNG = "base64:iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
const pickFile = (scope) => `(() => { const i = ${scope}.querySelector('.akfu input[type=file]'); const d = new DataTransfer(); const t = ${J(PNG)}; d.items.add(new File([Uint8Array.from(atob(t.slice(7)), (c) => c.charCodeAt(0))], 'plan.png', { type: 'image/png' })); i.files = d.files; i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`;
/** Nothing in an ask card runs past its edges. */
// What runs past its card. What a scroller or a clip inside the card holds (a script's long lines in its code block) is
// cut there and never painted past the card: it is left out, and the scroller itself is measured.
const overflow = `(() => { const out = []; for (const c of document.querySelectorAll('.th article.ask')) { const r = c.getBoundingClientRect(); const held = (e) => { for (let a = e.parentElement; a && a !== c; a = a.parentElement) if (getComputedStyle(a).overflowX !== 'visible') return true; return false; }; for (const e of c.querySelectorAll('*')) { const b = e.getBoundingClientRect(); if (b.width && (b.right > r.right + 0.5 || b.left < r.left - 0.5) && !held(e)) out.push(e.tagName + '.' + e.className); } } return out; })()`;

/** The ask a routine proposal raised, by a word only its script holds. */
const scriptAsk = (hub, marker) => rows(hub, "ask").find((a) => a.state === "open" && J(a.parts ?? []).includes(marker));

for (const [width, height, finger] of [
  [1440, 900, false],
  [834, 1194, true],
  [390, 844, true],
]) {
  const cell = finger ? (width < 600 ? "phone" : "tablet") : "desktop";
  test(`in a thread at ${width} (${cell}): Add a comment beside every answer, Dismiss last`, { skip: !BROWSER && "CHROME is not set" }, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      if (finger) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
      }
      const title = `Venue answers ${width}`;
      const made = cmd(app.hub, "thread.create", { title, harness: "claude-code" });
      assert.ok(made.ok !== false, J(made).slice(0, 400));
      const thread = rows(app.hub, "thread").find((t) => t.title === title && !t.project)?.id;
      assert.ok(thread, "a thread outside any project");

      for (const mode of ["ink", "paper"]) {
        const tag = `(${width} ${mode})`;
        // The whole window as PNG; with `PILL_SHOTS_CROP=1`, the window's full width over the card (`el`) and 32px round
        // it, at 0.6 of the device's pixels, as WebP at two qualities (`.q60.webp`, `.q35.webp`): all 18 cells small enough
        // to carry out of a sandbox in a job's output.
        const shot = async (what, el, block = "center") => {
          if (!SHOTS) return;
          const name = join(SHOTS, `${cell}-${mode === "ink" ? "dark" : "light"}-${what}`);
          if (!CROP) return app.shot(`${name}.png`);
          // The clip is in the page's coordinates (the window's scroll added) and never empty; a capture that does not
          // come back in 20s fails here, named, rather than hold the test until its own time runs out.
          // The thread may still be following its end (an ask just arrived): the card is brought to the middle again until it
          // is in the window and has stood still there for two frames, and only then measured.
          const r = await app.run(`(async () => { const e = ${el}; const frame = () => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))); let last = ''; for (let i = 0; i < 30; i++) { e.scrollIntoView({ block: ${J(block)} }); await frame(); const b = e.getBoundingClientRect(); const inView = b.top >= 0 && (b.bottom <= innerHeight || b.height > innerHeight); const k = Math.round(b.top) + ',' + Math.round(b.bottom); if (inView && k === last) break; last = inView ? k : ''; } const b = e.getBoundingClientRect(); const top = Math.max(0, Math.floor(b.top - 32)); const bottom = Math.min(innerHeight, Math.ceil(b.bottom + 32)); return { x: scrollX, y: scrollY + top, width: innerWidth, height: Math.max(1, bottom - top), scale: 0.6 }; })()`);
          const capture = (params, what) => Promise.race([app.send("Page.captureScreenshot", params), new Promise((_, no) => setTimeout(() => no(new Error(`${tag}: the ${what} picture of ${name} did not come back in 20s`)), 20_000))]);
          for (const q of [60, 35]) {
            const g = await capture({ format: "webp", quality: q, clip: r, captureBeyondViewport: false }, `q${q}`);
            writeFileSync(`${name}.q${q}.webp`, Buffer.from(g.data, "base64"));
          }
        };
        const raise = (t, parts) => {
          const out = cmd(app.hub, "ask.raise", { thread, title: t, context: CONTEXT, parts }, thread);
          assert.ok(out.ok !== false, J(out).slice(0, 400));
          return t;
        };
        const rest = raise(`Hold the old hall ${tag}`, [{ kind: "approve", action: "Hold the old hall", does: "Holds the date for a week.", where: "The old hall", undo: "Release it by Friday." }]);
        const trio = raise(`Book the launch ${tag}`, [
          { id: "go", kind: "approve", action: "Book the hall", does: "Pays the deposit.", where: "The old hall", undo: "Refundable until the 30th." },
          { id: "when", kind: "choice", question: "Which day?", options: [{ id: "fri", label: "Friday", consequence: "The day before the press." }, { id: "sat", label: "Saturday", consequence: "A weekend crowd." }], recommended: "fri" },
          { id: "plan", kind: "file", question: "Upload the floor plan", accept: ["image/*", ".pdf"] },
          // Left open: a loose card leaves the thread once its ask is answered, so the file's saved comment is read here.
          { id: "invite", kind: "approve", action: "Send the invitations", does: "Emails the guest list.", where: "The guest list", undo: "None once sent." },
        ]);
        const marker = `unique-marker-${width}-${mode}`;
        const proposed = cmd(app.hub, "routine.propose", { scope: { kind: "workspace" }, name: `Fatal errors ${tag}`, when: { kind: "watch", script: { kind: "inline", interpreter: "bash", content: `tail -F /var/log/app.log | grep --line-buffered 'FATAL: ${marker}'` } }, does: { kind: "turn", text: "Look at the fatal error." } }, thread);
        const script = proposed.ok === false ? null : scriptAsk(app.hub, marker);
        // The only browser check of the script approval's comment: refused, it fails here rather than skip.
        assert.ok(script, `${tag}: a script approval to answer (routine.propose said ${J(proposed).slice(0, 300)})`);

        if (mode === "paper") {
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
        }
        await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
        await app.until(`!!${card(rest)} && !!${card(trio)}`, 30_000);

        step(`${tag} at rest: Add a comment in the row, before Dismiss, which is last; no Answer in words, no More`);
        await app.run(`${card(rest)}.scrollIntoView({ block: 'center' })`);
        assert.equal(await app.run(`!!${card(rest)}.closest('.mc-ask')`), true, "the card is on the thread's shell");
        const row = await app.run(rowOf(card(rest)));
        assert.ok(row.includes("Add a comment"), J(row));
        assert.ok(!row.includes("Answer in words"), `no Answer in words in a thread: ${J(row)}`);
        assert.equal(row.at(-1), "Dismiss", `Dismiss last: ${J(row)}`);
        assert.ok(row.indexOf("Add a comment") < row.indexOf("Dismiss"), J(row));
        assert.ok(!row.includes("Discuss"), `no Discuss: ${J(row)}`);
        assert.equal(await app.run(`${card(rest)}.querySelector('.ask-end .ask-copy')?.getAttribute('aria-label') ?? null`), "Copy ask ID", "Copy ID in its head");
        assert.equal(await app.run(`!!${card(rest)}.querySelector('.akd-more')`), false, "no More on a card in a thread");
        assert.equal(await app.run(`!!${card(rest)}.querySelector('.anote')`), false, "no field until asked for");
        await shot("rest", `${card(rest)}.closest('.mc-ask')`);

        step(`${tag} Add a comment opens the field inside the card, with the focus`);
        await app.run(click(card(rest), ".acts .lk", "Add a comment"));
        await app.until(`!!${card(rest)}.querySelector('.anote textarea')`);
        await app.until(`document.activeElement === ${card(rest)}.querySelector('.anote textarea')`, 5_000);
        const open = await app.run(`(() => { const c = ${card(rest)}; const f = c.querySelector('.anote'); const m = c.closest('.mc-ask').getBoundingClientRect(); const b = f.getBoundingClientRect(); return { inShell: !!f.closest('.mc-ask'), inside: b.left >= m.left - 0.5 && b.right <= m.right + 0.5, above: !!(f.compareDocumentPosition(c.querySelector('.acts')) & Node.DOCUMENT_POSITION_FOLLOWING), label: f.querySelector('textarea').getAttribute('aria-label') }; })()`);
        assert.deepEqual(open, { inShell: true, inside: true, above: true, label: "Comment with your answer" });
        const after = await app.run(rowOf(card(rest)));
        assert.ok(!after.includes("Add a comment"), `the toggle gives way to the field: ${J(after)}`);
        assert.equal(after.at(-1), "Dismiss", `Dismiss still last: ${J(after)}`);
        await app.run(typeInto(`${card(rest)}.querySelector('.anote textarea')`, "Hold it under the launch name, please."));
        await shot("open", `${card(rest)}.closest('.mc-ask')`);
        await app.run(click(card(rest), ".acts .btn", "Approve"));
        const held = await waitFor("the approval answered", () => partAnswer(app.hub, rest));
        assert.deepEqual([held.value, held.note], [{ kind: "yes" }, "Hold it under the launch name, please."]);

        step(`${tag} three parts: an approval, a choice and a file, each with its comment, shown under its decision`);
        await app.run(`${card(trio)}.scrollIntoView({ block: 'center' })`);
        await app.run(click(pt(trio, 0), ".acts .lk", "Add a comment"));
        await app.until(`!!${pt(trio, 0)}.querySelector('.anote textarea')`);
        await app.run(typeInto(`${pt(trio, 0)}.querySelector('.anote textarea')`, "Use the company card."));
        await app.run(click(pt(trio, 0), ".acts .btn", "Approve"));
        const go = await waitFor("the booking answered", () => partAnswer(app.hub, trio, 0));
        assert.deepEqual([go.value, go.note], [{ kind: "yes" }, "Use the company card."]);
        await app.until(`[...${card(trio)}.querySelectorAll('.anote-s')].some((n) => n.textContent.includes('Use the company card.'))`, 15_000);

        const choicePart = `[...${card(trio)}.querySelectorAll('.pt')].find((p) => [...p.querySelectorAll('.acts .btn')].some((b) => b.textContent.trim() === 'Choose'))`;
        await app.until(`!!${choicePart}`);
        await app.run(click(choicePart, ".acts .lk", "Add a comment"));
        await app.until(`!!${choicePart}.querySelector('.anote textarea')`);
        await app.run(typeInto(`${choicePart}.querySelector('.anote textarea')`, "Friday, unless the press moves."));
        await app.run(click(choicePart, ".acts .btn", "Choose"));
        const when = await waitFor("the day chosen", () => partAnswer(app.hub, trio, 1));
        assert.deepEqual([when.value, when.note], [{ kind: "chosen", options: ["fri"] }, "Friday, unless the press moves."]);
        await app.until(`[...${card(trio)}.querySelectorAll('.anote-s')].some((n) => n.textContent.includes('Friday, unless the press moves.'))`, 15_000);

        const filePart = `[...${card(trio)}.querySelectorAll('.pt')].find((p) => !!p.querySelector('.akfu input[type=file]'))`;
        await app.until(`!!${filePart}`);
        const fileRow = await app.run(rowOf(filePart));
        assert.ok(fileRow.includes("Add a comment") && !fileRow.includes("Answer in words") && !fileRow.includes("Dismiss"), `the file's row: ${J(fileRow)}`);
        const lastRow = await app.run(rowOf(pt(trio, 3)));
        assert.ok(lastRow.includes("Add a comment") && lastRow.at(-1) === "Dismiss", `Dismiss ends the last open part's row: ${J(lastRow)}`);
        await app.run(pickFile(filePart));
        await app.until(`!!${filePart}.querySelector('.akfu-f[data-state="done"]')`, 20_000);
        await app.run(click(filePart, ".acts .lk", "Add a comment"));
        await app.until(`!!${filePart}.querySelector('.anote textarea')`);
        await app.run(typeInto(`${filePart}.querySelector('.anote textarea')`, "The second floor is not final yet."));
        await app.run(click(filePart, ".acts .btn", "Send file"));
        const plan = await waitFor("the file sent", () => partAnswer(app.hub, trio, 2));
        assert.equal(plan.value.kind, "files", J(plan));
        assert.equal(plan.note, "The second floor is not final yet.");
        await app.until(`[...${card(trio)}.querySelectorAll('.anote-s')].some((n) => n.textContent.includes('The second floor is not final yet.'))`, 15_000);

        step(`${tag} a script approval in the thread: Add a comment before Dismiss, and Decline sends it`);
        const sc = `${card(script.title)}?.querySelector('.ask-scp')`;
        await app.until(`!!${sc}`, 30_000);
        await app.run(`${sc}.querySelector('.akb-acts').scrollIntoView({ block: 'center' })`);
        const sRow = await app.run(`[...${sc}.querySelectorAll('.akb-acts button')].filter((b) => b.getClientRects().length).map((b) => b.classList.contains('ask-dms') ? 'Dismiss' : b.textContent.trim())`);
        assert.ok(sRow.includes("Add a comment"), J(sRow));
        if (sRow.includes("Dismiss")) assert.equal(sRow.at(-1), "Dismiss", `Dismiss last: ${J(sRow)}`);
        assert.ok(sRow.indexOf("Decline") < sRow.indexOf("Add a comment"), J(sRow));
        await app.run(click(sc, ".akb-acts .lk", "Add a comment"));
        await app.until(`!!${sc}.querySelector('.akb > .anote textarea')`);
        await app.until(`document.activeElement === ${sc}.querySelector('.anote textarea')`, 5_000);
        const gap = await app.run(`(() => { const f = ${sc}.querySelector('.akb > .anote'); const a = ${sc}.querySelector('.akb-acts'); return { top: getComputedStyle(f).marginTop, acts: getComputedStyle(a).marginTop, above: !!(f.compareDocumentPosition(a) & Node.DOCUMENT_POSITION_FOLLOWING) }; })()`);
        assert.deepEqual(gap, { top: "0px", acts: "0px", above: true }, "the bar's own gap spaces the field");
        await app.run(typeInto(`${sc}.querySelector('.anote textarea')`, "Not on the shared box, please."));
        // With its comment open, the thread's script bar (sticky, and drawn edge to edge on a phone) stays in its card.
        assert.deepEqual(await app.run(overflow), [], `${tag}: nothing runs past a card while the script's comment is open`);
        if (cell === "phone") {
          // The phone's script bar ends its card in the flow: never docked over the script's last rows (Step 3, #17930).
          const bar = await app.run(`(() => { const b = ${sc}.querySelector('.akb'); const p = b.previousElementSibling.getBoundingClientRect(); const r = b.getBoundingClientRect(); return { position: getComputedStyle(b).position, clear: r.top >= p.bottom - 1 }; })()`);
          assert.deepEqual(bar, { position: "static", clear: true }, `${tag}: the script bar sits under the script, not over it`);
          // Its foot at the window's foot: the script's last rows, then the bar with its open comment under them.
          await shot("script", sc, "end");
        } else await shot("script", `${sc}.closest('.mc-ask') ?? ${sc}`);
        await app.run(click(sc, ".akb-acts .btn", "Decline"));
        const no = await waitFor("the script declined", () => rows(app.hub, "ask").find((a) => a.id === script.id)?.parts?.[0]?.answer);
        assert.deepEqual([no.value, no.note], [{ kind: "no" }, "Not on the shared box, please."]);
        // Its one part answered, the script's loose card leaves the thread (only open asks are drawn loose), so its comment
        // is read from the hub above; a card a thread keeps shows it under its decision, as the trio's parts do.

        assert.deepEqual(await app.run(overflow), [], `${tag}: nothing runs past a card`);
        assert.deepEqual(await app.run(bareControls), [], `${tag}: a bare control`);
      }
    } finally {
      await app.close();
    }
  });
}

// A phone on its side (844x390, finger: wider than the phone's layout, too short for a docked bar). The thread's script
// bar is in the flow (`asks-fixes.css` `@media (max-height:560px)`), under the script and never over it, and with its
// comment open Approve is on: there is no reading rule (#19888). `PILL_SHOTS=<dir>` keeps the bar, its comment open,
// in Dark and Light (`landscape-{dark,light}-script-bar.png`).
test("in a thread at 844x390 (landscape): the script bar is in the flow, and Approve is on with its comment open", { skip: !BROWSER && "CHROME is not set" }, async (t) => {
  const app = await openApp({ width: 844, height: 390, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    const title = "Script bar 844x390";
    const made = cmd(app.hub, "thread.create", { title, harness: "claude-code" });
    assert.ok(made.ok !== false, J(made).slice(0, 400));
    const thread = rows(app.hub, "thread").find((t) => t.title === title && !t.project)?.id;
    assert.ok(thread, "a thread outside any project");
    const marker = "landscape-marker-844x390";
    // Longer than the code block shows, so the script runs well past the window's height.
    const content = [...Array.from({ length: 39 }, (_, i) => `# step ${i + 1} of the watch`), `tail -F /var/log/app.log | grep --line-buffered 'FATAL: ${marker}'`].join("\n");
    const proposed = cmd(app.hub, "routine.propose", { scope: { kind: "workspace" }, name: "Fatal errors 844x390", when: { kind: "watch", script: { kind: "inline", interpreter: "bash", content } }, does: { kind: "turn", text: "Look at the fatal error." } }, thread);
    const script = proposed.ok === false ? null : scriptAsk(app.hub, marker);
    assert.ok(script, `a script approval to answer (routine.propose said ${J(proposed).slice(0, 300)})`);
    const sc = `${card(script.title)}?.querySelector('.ask-scp')`;
    const approve = `${sc}.querySelector('.akb-acts .btn.pri')`;
    const frames = `new Promise((ok) => { let n = 0; const f = () => (++n > 4 ? ok(true) : requestAnimationFrame(f)); requestAnimationFrame(f); })`;
    const COMMENT = "Not on the shared box.\nRun it on the staging node.\nAnd page me when it fires.";
    /** The thread opened on the script's card, its comment open with three lines in it. */
    const open = async () => {
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
      await app.until(`!!${sc}?.querySelector('.akb') && !!${sc}.closest('.msgs')`, 30_000);
      await app.run(`${sc}.querySelector('.akb-acts').scrollIntoView({ block: 'center' })`);
      await app.run(click(sc, ".akb-acts .lk", "Add a comment"));
      await app.until(`!!${sc}.querySelector('.akb > .anote textarea')`);
      await app.run(typeInto(`${sc}.querySelector('.akb > .anote textarea')`, COMMENT));
    };
    /** The bar in the thread's scroller: its top (`top`) or its foot at the scroller's foot. The thread holds its end until
     *  the reader's own scroll lets go of it (Thread.tsx `stuck`; a scroll the page makes never does), so a wheel up
     *  over the thread first, as a reader's. */
    const barTo = async (top) => {
      const mid = await app.run(`(() => { const r = ${sc}.closest('.msgs').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: mid.x, y: mid.y, deltaX: 0, deltaY: -240 });
      await app.run(frames);
      return app.run(`(async () => { const m = ${sc}.closest('.msgs'); const b = ${sc}.querySelector('.akb'); for (let i = 0; i < 6; i++) { const r = b.getBoundingClientRect(); const s = m.getBoundingClientRect(); const d = ${top} ? r.top - s.top - 8 : r.bottom - s.bottom + 8; if (Math.abs(d) < 1) break; m.scrollTop += d; await ${frames}; } const r = b.getBoundingClientRect(); const s = m.getBoundingClientRect(); return { barTop: r.top, barBottom: r.bottom, msgsTop: s.top, msgsBottom: s.bottom }; })()`);
    };

    for (const mode of ["dark", "light"]) {
      if (mode === "light") {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
      }
      step(`landscape ${mode}: the comment open, the bar in the flow under the script`);
      await open();
      const bar = await app.run(`(() => { const b = ${sc}.querySelector('.akb'); const p = b.previousElementSibling.getBoundingClientRect(); const r = b.getBoundingClientRect(); return { position: getComputedStyle(b).position, clear: r.top >= p.bottom - 1 }; })()`);
      assert.equal(bar.position, "static", `a short screen keeps the thread's script bar in the flow: ${J(bar)}`);
      assert.equal(bar.clear, true, `the bar sits under the script, not over it: ${J(bar)}`);

      step(`landscape ${mode}: Approve is on with the comment open, and the hint names the asker mid-sentence`);
      const on = await app.run(`(() => { const b = ${approve}; return { text: b.textContent.trim(), disabled: b.disabled, aria: b.getAttribute('aria-disabled') }; })()`);
      assert.deepEqual(on, { text: "Approve and turn on", disabled: false, aria: null }, "no reading rule holds Approve");
      const hint = await app.run(`${sc}.querySelector('.akv-scx').textContent`);
      assert.ok(hint.includes("Decline tells the assistant no,"), J(hint));
      assert.deepEqual(await app.run(overflow), [], `landscape ${mode}: nothing runs past a card`);
      if (SHOTS) {
        // The window as it stands at 844x390: the bar's top (its comment), then its foot (Approve, Decline, the hint).
        step(`landscape ${mode}: pictures of the bar, ${J(await barTo(true))}`);
        await app.shot(join(SHOTS, `landscape-${mode}-script-bar.png`));
        step(`landscape ${mode}: its foot, ${J(await barTo(false))}`);
        await app.shot(join(SHOTS, `landscape-${mode}-script-bar-end.png`));
      }
    }

    step("landscape: Approve sends the comment with the answer");
    await app.run(`${approve}.click()`);
    const yes = await waitFor("the script approved", () => rows(app.hub, "ask").find((a) => a.id === script.id)?.parts?.[0]?.answer);
    assert.deepEqual([yes.value, yes.note], [{ kind: "yes" }, COMMENT]);
  } finally {
    await app.close();
  }
});
