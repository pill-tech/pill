// A queued row says each entity its message cites once. The hub writes one cited inline as a link in the words and
// lists it in the `pill-attached` block too (`render_with`, crates/proto/src/attach.rs), so a row that said the words
// and then the list read "See Payments, Payments". `plain()` is private to Composer.tsx, which needs a page: its own
// source is compiled here over the real modules it reads with.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import ts from "typescript";
import { loadMany } from "./ts.mjs";

const [U, F, B, S, C, T] = await loadMany(["attach/userText", "attach/format", "thread/brief", "thread/spoken", "dictation/cite", "i18n/t"]);

const source = readFileSync(new URL("../src/thread/Composer.tsx", import.meta.url), "utf8");
const fn = (name) => {
  const got = new RegExp(`^function ${name}\\([\\s\\S]*?^\\}`, "m").exec(source);
  assert.ok(got, `${name}() is in Composer.tsx`);
  return got[0];
};
const deps = { ...U, ...F, ...B, ...S, ...C, ...T };
const js = ts.transpileModule(["chipWords", "unsigned", "plain"].map(fn).join("\n"), { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
const names = ["plainOf", "unsaidRefs", "queuedParts", "stripBriefContext", "readAttached", "placeShown", "choicesOf", "readInterleavedCitations", "t"];
for (const n of names) assert.equal(typeof deps[n], "function", n);
const plain = new Function(...names, `${js}\nreturn plain;`)(...names.map((n) => deps[n]));

const ID = "01JD0000000000000000000001";
// Each as the hub resolves it (`kind`), with the word its link names it by where that differs (`RefKind::word`): a
// Task's is `item`, a project's thread's `thread`. A Deliverable is a `page`.
const OUT = { kind: "outcome", id: `out_${ID}`, title: "Payments" };
const VIEW = { kind: "view", id: `spg_${ID}`, title: "Launch board" };
const WIKI = { kind: "wiki", id: `wk_${ID}`, title: "Runbook" };
const DELIVERABLE = { kind: "page", id: `pag_${ID}`, title: "Teaser cut" };
const TASK = { kind: "task", id: `itm_${ID}`, title: "Fix the [login] (again)" };
const THREAD = { kind: "discussion", id: `thr_${ID}`, title: "Standup" };
const WORD = { task: "item", discussion: "thread" };

/** An inline citation as the hub writes it in the words (`chip_words`, `link_words`). */
const link = (r) => {
  const word = WORD[r.kind] ?? r.kind;
  return `[${word}: "${r.title.replace(/[\\[\]()`"]/g, "\\$&")}" (${r.id})](pill-ref://${word}/${r.id})`;
};
const inline = (r) => ({ ...r, inline: true });
/** The message as the hub queues it: its words, its plain list, its block. */
const sent = (words, refs, more = {}) => `${words}\n\nAttached:\n- listed\n\n\`\`\`pill-attached\n${JSON.stringify({ v: 1, notes: [], refs, events: [], ...more })}\n\`\`\``;
const titled = (titles, run) => {
  U.setTitles((id) => titles[id] ?? "");
  try {
    return run();
  } finally {
    U.setTitles(() => "");
  }
};

test("an entity cited inline is said once, where it stands, whatever its kind", () => {
  for (const r of [OUT, VIEW, WIKI, DELIVERABLE, TASK, THREAD]) {
    assert.equal(plain(sent(`See ${link(r)} first`, [inline(r)])), `See ${r.title} first`, r.kind);
    assert.equal(plain(sent(link(r), [inline(r)])), r.title, `${r.kind} alone`);
  }
});

test("one only listed is still said after the words; of several, each once", () => {
  for (const r of [OUT, VIEW, WIKI, DELIVERABLE, TASK, THREAD]) {
    assert.equal(plain(sent("Look", [r])), `Look, ${r.title}`, r.kind);
    assert.equal(plain(sent("", [r])), r.title, `${r.kind} alone`);
  }
  assert.equal(plain(sent(`See ${link(OUT)}`, [inline(OUT), VIEW])), "See Payments, Launch board");
  assert.equal(plain(sent(`${link(OUT)} or ${link(VIEW)}`, [inline(OUT), inline(VIEW)])), "Payments or Launch board");
  // Told apart by what they are, not by what they are called.
  const twin = { ...TASK, title: OUT.title };
  assert.equal(plain(sent(`See ${link(OUT)}`, [inline(OUT), twin])), "See Payments, Payments");
});

test("comments and choices beside an inline citation are still said", () => {
  const events = [{ view: "v", event: "pick", data: {} }];
  const note = { anchor: { on: "check", path: "a.ts", line: 3 }, text: "red" };
  assert.equal(plain(sent(`See ${link(OUT)}`, [inline(OUT)], { notes: [note], events })), `See Payments, a.ts:3, ${F.choicesOf(1)}`);
});

test("the composer's own token and a bare id: once by title; the list still says what the words could not", () => {
  const token = `[[pill:ref:outcome:${OUT.id}]]`;
  titled({ [OUT.id]: "Payments" }, () => {
    assert.equal(plain(sent(`See ${token}`, [OUT])), "See Payments");
    assert.equal(plain(sent(`See \`${token}\``, [OUT])), "See Payments", "in code, read by its title as anywhere else");
    assert.equal(plain(sent(`See ${OUT.id}`, [OUT])), "See Payments");
  });
  assert.equal(plain(sent(`See ${token}`, [OUT])), "See Outcome, Payments", "no title known yet: its kind's word is not its name");
  assert.equal(plain(sent(`See ${OUT.id}`, [OUT])), `See ${OUT.id}, Payments`);
});

test("a message that may not carry inline chips keeps its words as written and its whole list", () => {
  const words = `See ${link(OUT)}`;
  assert.equal(plain(sent(words, [inline(OUT)]), true, true, false), `${words}, Payments`);
});

test("with no block, the words read as before", () => {
  assert.equal(plain(`See ${link(OUT)} now`), "See Payments now");
  assert.equal(plain("Just words"), "Just words");
});
