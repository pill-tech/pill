// The drawers of the tools every turn uses (thread/actionUi) on the real app and a real hub (demo/nativeCoreTools.mjs),
// in a headless Chrome: each opens to a view of its own; a file listed on another machine opens on that machine, one
// of the thread's own on its own; and code read keeps each line whole inside its own ground.
//
//   CHROME=… node --test test/action-ui-core-tools-live.test.mjs   (needs pill/target/release/pill-hub, stand_in_node, a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { NATIVE_CORE_ASK, NATIVE_CORE_END, OTHER_NODE, nativeCoreWork } from "../demo/nativeCoreTools.mjs";
import { openAppWithRoom as openApp, rows } from "./browser.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";

const J = JSON.stringify;
/** The nth line that says `words`: two may say the same of two machines. */
const LINE = (words, n = 0) => `[...document.querySelectorAll('.th .al')].filter((l) => l.querySelector('.alh')?.textContent.includes(${J(words)}))[${n}]`;

test("each tool opens to its own view, and a listed file opens on the machine it is on", async (t) => {
  const app = await withHubEnv({ PILL_HUB_FEATURES: "native_action_ui" }, () => openApp({ width: 1440, height: 900, listen: true, signal: t.signal }));
  try {
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    const project = rows(app.hub, "project").find((r) => r.state !== "archived")?.id ?? null;
    const made = await app.run(`__pill.the().send("thread.create", { project: ${J(project)}, title: "Settlement handover", harness: "claude-code" }).answer`);
    assert.equal(made.ok, true, J(made));
    const thread = made.output.row.id;
    await app.until(`!!__pill.the().row('thread', ${J(thread)})`);
    const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(thread)}, text: ${J(`Please ${NATIVE_CORE_ASK}.`)} }).answer`);
    assert.equal(sent.ok, true, J(sent));
    const go = async () => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
      await app.until(`document.querySelectorAll('.th article.ag .btw .wkh .fold').length >= 4`, 60_000);
      await app.run(`(() => { for (const b of document.querySelectorAll('.th article.ag .btw .wkh .fold[aria-expanded=false]')) b.click(); return true; })()`);
      await app.until(`!!${LINE("Searched the web with Perplexity")}`, 10_000);
    };
    await app.until(`(__pill.the().thread(${J(thread)})?.pieces ?? []).some((p) => p.entry?.text === ${J(NATIVE_CORE_END)})`, 60_000).catch(() => {});
    await go();
    // Pressed only while it is folded: a thread left for another screen is kept mounted, its opened lines open.
    const open = (words, n = 0) =>
      app.until(`(() => { const l = ${LINE(words, n)}; if (l?.querySelector('.na')) return true; const b = l?.querySelector('.alh-t') ?? l?.querySelector('button.alh'); if (b?.getAttribute('aria-expanded') === 'false') b.click(); return false; })()`, 10_000);

    const seen = {};
    for (const s of nativeCoreWork("x", "m")) {
      if (s.entry.kind !== "action") continue;
      const n = (seen[s.entry.label] = (seen[s.entry.label] ?? -1) + 1);
      const words = s.entry.label.startsWith("Read rounding") ? "rounding.rs" : s.entry.label;
      await open(words, n);
      assert.ok(await app.run(`${LINE(words, n)}.querySelectorAll('.na-sec > *').length > 0`), `${s.block}: something is drawn`);
    }

    // Code keeps each line whole: it scrolls in its own ground, and the page is no wider for it.
    await app.until(`!!${LINE("rounding.rs", 1)}.querySelector('.na-diff .pz-d[data-scroll-x]')`, 10_000);
    assert.equal(await app.run(`document.documentElement.scrollWidth <= innerWidth && [...document.querySelectorAll('.th .na')].every((e) => e.scrollWidth <= e.clientWidth + 1)`), true);

    // Read from its tenth line, it is numbered from there, and nothing of it is called unmodified: that is a change's word.
    const told = (words, n) => app.run(`(() => { const all = (r) => [r, ...[...r.querySelectorAll('*')].flatMap((e) => (e.shadowRoot ? all(e.shadowRoot) : []))]; const roots = all(${LINE(words, n)}.querySelector('.na-diff')); return { text: roots.map((r) => r.textContent).join(' '), numbers: roots.flatMap((r) => [...r.querySelectorAll('[data-column-number]')]).map((e) => Number(e.textContent)) }; })()`);
    await app.until(`!!${LINE("Edited 4 files")}.querySelector('.na-diff .pz-d[data-scroll-x]')`, 10_000);
    const [part, change] = [await told("rounding.rs", 1), await told("Edited 4 files", 0)];
    assert.deepEqual(part.numbers, Array.from({ length: 15 }, (_, i) => 10 + i));
    assert.doesNotMatch(part.text, /unmodified/);
    assert.match(change.text, /unmodified/, "a change still says what it left out");

    // Four files of one patch, each its own head.
    assert.deepEqual(await app.run(`[...${LINE("Edited 4 files")}.querySelectorAll('.na-fhead')].map((h) => h.querySelector('.na-mono').textContent + ' ' + (h.querySelector('.na-add')?.textContent ?? '') + (h.querySelector('.na-del')?.textContent ?? ''))`), ["crates/ledger/src/entry.rs +3−2", "crates/ledger/tests/residue.rs +6−0", "docs/settlement/rounding.md ", "crates/ledger/src/legacy.rs +0−3"]);
    assert.equal(await app.run(`${LINE("Found files matching rounding")}.querySelectorAll('.na-fr:not(button)').length`), 1, "a folder is no press");

    assert.deepEqual(await app.run(`[...${LINE("Edited 4 files")}.querySelectorAll('.na-fhead')].map((h) => !!h.querySelector('button'))`), [true, true, true, false], "what is gone is no press");

    // A file its line cannot name (no ending) still says which it is, over what was read of it, and opens.
    assert.equal(await app.run(`${LINE("Read Makefile")}.querySelector('.na .ald-file')?.title`), "/srv/settlement/Makefile");
    assert.equal(await app.run(`[...document.querySelectorAll('.th .na')].filter((n) => n.querySelectorAll('.ald-file').length > 1).length`), 0, "never two bars");

    // A page's links are pages: read from its own address, and none a file's or the app's.
    const links = (words) => app.run(`[...${LINE(words)}.querySelectorAll('.na-paper a')].filter((a) => a.hasAttribute('href')).map((a) => [a.textContent, a.getAttribute('href')])`);
    await app.until(`!!${LINE("Read an install page")}.querySelector('.na-paper a[href]')`, 10_000);
    const from = "https://docs.example.com/guide/start";
    assert.deepEqual(await links("Read an install page"), [
      ["Install", "https://docs.example.com/docs/install"], ["the next page", "https://docs.example.com/guide/next"], ["its options", `${from}#options`], ["the key", "https://docs.example.com/guide/~/.ssh/id_ed25519"],
      ["its source", `${from}#pill-file:%2Fsrv%2Fsettlement%2FREADME.md`], ["Settings", `${from}#/files/${OTHER_NODE}//srv/settlement/README.md`], ["write to us", "mailto:help@docs.example.com"],
    ]);
    // What Pill keeps is read as it always was: a path in it is a file.
    const kept = await links("Read wiki settlement/rounding");
    assert.equal(kept.length, 1);
    assert.match(kept[0][1], /^#(?:pill-file:|\/files\/)/, "links are as they were where nothing says the words are the web's");

    // A long post beside them breaks no short column's words: each is one line, and the table no wider than its drawer.
    const table = `${LINE("Read agent board")}.querySelector('.na-table')`;
    const lines = (cell) => `(() => { const r = document.createRange(); r.selectNodeContents(${cell}); return new Set([...r.getClientRects()].map((b) => Math.round(b.top))).size; })()`;
    assert.ok(await app.run(`${table}.querySelectorAll('[data-fit]').length`) > 8, "its short columns");
    assert.deepEqual(await app.run(`[...${table}.querySelectorAll('[data-fit]')].filter((c) => ${lines("c")} > 1).map((c) => c.textContent)`), []);
    assert.ok(await app.run(`${table}.getBoundingClientRect().width <= ${table}.parentElement.getBoundingClientRect().width`));

    // What the line says whole is not said again under it: how it stands is.
    assert.deepEqual(await app.run(`[...${LINE("Filed task")}.querySelectorAll('.na-sec[data-kind=card] .na-t')].map((e) => e.textContent)`), ["In progress"]);

    // Where a press goes: the address Files is opened at, which names the machine and the file.
    const home = rows(app.hub, "node").find((n) => n.name === "Home server")?.id;
    assert.ok(home, "the demo's second machine");
    const pressed = async (row) => {
      await app.run(`(() => { ${row}.click(); return true; })()`);
      await app.until(`location.hash.startsWith('#/files/')`, 8_000);
      return decodeURIComponent(await app.run("location.hash"));
    };
    assert.equal(await pressed(`${LINE("Found files matching rounding")}.querySelector('button.na-fr')`), `#/files/${home}//srv/settlement/src/rounding.rs`, "on the machine it was found on");
    await go();
    await open("Searched for settle(");
    assert.equal(await pressed(`${LINE("Searched for settle(")}.querySelector('.na-path')`), `#/files/${home}//srv/settlement/src/rounding.rs`, "a match, from the folder that was searched");
    await go();
    await open("Read Makefile");
    assert.equal(await pressed(`${LINE("Read Makefile")}.querySelector('.na .ald-file')`), `#/files/${home}//srv/settlement/Makefile`, "the file its line could not name");
    await go();
    await open("Found files matching **/tests/*.rs");
    // One of the thread's own has no machine named: beside the thread, or in Files on the thread's.
    await app.run(`(() => { ${LINE("Found files matching **/tests/*.rs")}.querySelector('button.na-fr').click(); return true; })()`);
    await new Promise((r) => setTimeout(r, 1500));
    assert.ok(!decodeURIComponent(await app.run("location.href")).includes(home), "a file of the thread's own is never looked for elsewhere");
  } finally {
    await app.close();
  }
});
