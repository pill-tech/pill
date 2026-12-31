// UI/UX Audit Wave F2b, with no browser: a peer's answer that came back as a message reads as the answer alone, its
// framing and the question's id left out, and opens as an agent's reply (UX-47); an approval's Does is said once, never
// again over the answer bar (UX-32); "Started from here" says Active, not Running, while a live row only waits (UX-35);
// an ask's trailing buttons wrap as one whenever two or more are drawn (UX-20(2)); and a profile keeps its own case on
// the phone's Integrations list (UX-20(3)). The pure parts run here; the wiring is read from the source. The browser's
// proof is ux-audit-wave-f2b-shots.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"));

/** Anything: callable, any property, iterable. */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/** Imports `src/<rel>.tsx` with no page: its JSX draws nothing, every import stood in for but those named in `real`. */
async function loadTsx(rel, real = {}) {
  const js = ts.transpileModule(read(`${rel}.tsx`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__f2b_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real, stub };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    })
    .replace(/^import\s+(\w+)\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, name) => `const ${name} = globalThis.${deps}.stub;`);
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-f2b-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = () => null; const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

const str = (v) => (typeof v === "string" ? v : "");
const cap = (s) => s.charAt(0).toUpperCase() + s.slice(1);

// ── UX-47: a peer's answer that came back as a message ──────────────────────────────────────────────────────────────

const B = await load("thread/peerConsultBlocks");
const BY = "thr_01MA7WKK3Q4R5S6T7V8W9XYZ0A";
const Q = "01MA7WKKAB3CD4EF5GH6JK7MN8";
const ANSWER = "**Yes.** Two things changed:\n\n1. The gateway sends `network_tag` on every withdrawal.\n2. Since yesterday 14:02.";

test("UX-47: both framings the record puts on a peer's answer read into its words, the question's id kept apart", () => {
  assert.deepEqual(B.parseQueuedPeerAnswer(`Thread ${BY} answered your question \`${Q}\`:\n\n${ANSWER}`), { kind: "answered", by: BY, questionId: Q, body: ANSWER });
  assert.deepEqual(B.parseQueuedPeerAnswer(`Thread ${BY} answered your question \`${Q}\`:\r\n\r\n${ANSWER}`)?.body, ANSWER, "a CRLF framing too");
  assert.deepEqual(B.parseQueuedPeerAnswer(`Your question \`${Q}\` came back: The thread ended before it answered.`), { kind: "returned", by: "", questionId: Q, body: "The thread ended before it answered." });
  for (const [kind, text] of [
    ["answered", `Thread ${BY} answered your question \`${Q}\`:\n\n${ANSWER}`],
    ["returned", `Your question \`${Q}\` came back: ${ANSWER}`],
  ]) {
    const p = B.parseQueuedPeerAnswer(text);
    assert.equal(p.kind, kind);
    assert.ok(!p.body.includes(Q) && !p.body.includes(BY), `${kind}: no id in the words`);
    assert.ok(!/answered your question|came back:/.test(p.body), `${kind}: no framing in the words`);
  }
});

test("UX-47: any other message an agent sent is not one (drawn as it was)", () => {
  for (const t of [
    "",
    "Can you check the gateway logs for the last hour?",
    `Thread ${BY} answered your question \`${Q}\`:`,
    `Thread ${BY} answered your question \`${Q}\`:\n\n   `,
    `Your question \`${Q}\` came back:   `,
    `Re: Thread ${BY} answered your question \`${Q}\`:\n\nquoted`,
    `I saw that Your question \`${Q}\` came back: earlier`,
  ])
    assert.equal(B.parseQueuedPeerAnswer(t), null, JSON.stringify(t));
  assert.equal(B.parseQueuedPeerAnswer(undefined), null);
});

test("UX-47: AgentMessage reads a peer's answer for its folded line and opens it as a reply; other messages as before", () => {
  const th = read("thread/Thread.tsx");
  assert.match(th, /import \{ batchParts, parseQueuedPeerAnswer \} from "\.\/peerConsultBlocks";/);
  const start = th.indexOf("function AgentMessage(");
  const end = th.indexOf("\nfunction ", start + 10);
  const am = th.slice(start, end);
  assert.ok(start > 0 && end > start, "AgentMessage found");
  assert.match(am, /const peer = createMemo\(\(\) => parseQueuedPeerAnswer\(props\.turn\.text\)\);/);
  assert.match(am, /const preview = createMemo\(\(\) => previewOf\(peer\(\)\?\.body \?\? props\.turn\.text, attachable\(\), mayCarryInline\(props\.turn\)\)\);/, "the folded line from the answer's words");
  assert.match(
    am,
    /<Show when=\{peer\(\)\} fallback=\{<Said text=\{props\.turn\.text\} mentions=\{props\.turn\.mentions\} thread=\{props\.thread\} messageable=\{props\.messageable\} allowAttached=\{attachable\(\)\} allowDictated=\{false\} files=\{props\.turn\.files\} filesLast \/>\}>/,
    "any other message: Said, as it was",
  );
  assert.match(am, /<Reply text=\{p\(\)\.body\} live=\{false\} id=\{body\(\)\} thread=\{props\.thread\} messageable=\{props\.messageable\} \/>/, "the answer as an agent's reply");
  assert.match(am, /<SentFiles files=\{props\.turn\.files \?\? \[\]\} thread=\{props\.thread\} messageable=\{props\.messageable\} \/>/, "its files under it");
  assert.ok(am.indexOf("<Reply ") < am.indexOf("<SentFiles "), "words, then files");
  // The head is as it was: the sender's name and its tag, no kicker, no mid-dot.
  assert.doesNotMatch(am, /·/);
  // The folded line strips ids and markdown marks; an underscore only where it marks emphasis, never inside a word.
  assert.ok(th.includes('return firstLine(words.replace(RAW_IDS, " ").replace(/[`*#>]+/g, " ").replace(MD_UNDERSCORE, "$1 ")).replace(/\\s+/g, " ").trim();'));
  const src = th.match(/const MD_UNDERSCORE = (\/.*\/gu);/)?.[1];
  assert.ok(src, "MD_UNDERSCORE");
  const md = eval(src);
  const strip = (t) => t.replace(/[`*#>]+/g, " ").replace(md, "$1 ").replace(/\s+/g, " ").trim();
  assert.equal(strip("**Yes.** The gateway sends `network_tag` now."), "Yes. The gateway sends network_tag now.");
  assert.equal(strip("__Done__ and _soon_, see snake_case_name"), "Done and soon , see snake_case_name");
});

// ── UX-32: an approval's Does said once ─────────────────────────────────────────────────────────────────────────────

test("UX-32: nextLine never repeats an approval's Does nor a chosen option's consequence, both said over the bar; notes and a draft's recipient stay", async () => {
  const N = await load("asks/askReviewNotes");
  const QK = await load("asks/quick");
  const Qs = await loadTsx("asks/Questions", { "../ui": { str, cap }, "./askReviewNotes": N, "./quick": QK });
  const part = (kind, spec = {}, more = {}) => ({ id: "p", spec: { kind, ...spec }, ...more });
  const q = (p, more = {}) => ({ part: p, skipped: false, sendsNotes: false, value: null, notes: 0, ...more });
  const does = "Merges the branch into main and starts a release build.";
  assert.equal(Qs.nextLine(q(part("approve", { action: "Merge it", does }))), "", "the Does is in PartLead, not again here");
  assert.equal(Qs.nextLine(q(part("approve", { does }), { notes: 2 })), N.NOTES_NEXT(), "notes on an approval: they go back");
  assert.equal(Qs.nextLine(q(part("approve", { does }), { sendsNotes: true })), N.NOTES_NEXT());
  assert.equal(Qs.nextLine(q(part("approve", { does }), { skipped: true })), "");
  const choice = part("choice", { options: [{ id: "a", label: "Ship", consequence: "It goes out tonight." }, { id: "b", label: "Hold" }] });
  assert.equal(Qs.nextLine(q(choice, { value: { kind: "chosen", options: ["a"] } })), "", "a chosen option's consequence is under the option");
  assert.equal(Qs.nextLine(q(choice, { value: { kind: "chosen", options: ["a", "b"] } })), "");
  assert.equal(Qs.nextLine(q(part("draft", { recipient: "Sam" }))), "Goes to Sam as it reads now.", "a draft's recipient");
  assert.equal(Qs.nextLine(q(part("draft", {}))), "");
  const src = read("asks/Questions.tsx");
  assert.doesNotMatch(src, /if \(k === "approve"\) return str\(s\.does\);/);
});

// ── UX-35: Active, not Running, while a live row only waits ─────────────────────────────────────────────────────────

const L = await load("thread/lineage");
const row = (key, state, kind = "helper", children = []) => ({ key, state, kind, at: 0, children, under: children.length });

test("UX-35: running, starting and stopping run; queued, no reply yet and stuck are live without running", () => {
  for (const s of ["running", "starting", "stopping"]) assert.equal(L.isActivelyRunning(s), true, s);
  for (const s of ["queued", "waiting", "stuck", "idle", "done", "failed", "paused"]) assert.equal(L.isActivelyRunning(s), false, s);
});

test("UX-35: the live group's head is Running while every row runs, Active once one waits; Idle stays Idle", () => {
  assert.equal(L.lineageGroupName("running", [row("a", "running"), row("b", "starting"), row("c", "stopping")]), "Running");
  assert.equal(L.lineageGroupName("running", [row("a", "queued"), row("b", "queued")]), "Active", "all queued");
  assert.equal(L.lineageGroupName("running", [row("a", "running"), row("b", "queued")]), "Active", "running and queued");
  assert.equal(L.lineageGroupName("running", [row("a", "running"), row("b", "waiting")]), "Active", "no reply yet");
  assert.equal(L.lineageGroupName("running", [row("a", "stuck")]), "Active", "stuck");
  assert.equal(L.lineageGroupName("idle", [row("a", "done")]), "Idle");
  // The split itself is unchanged: the same two groups, the same keys.
  const g = L.splitLineageNodes([row("1", "queued"), row("2", "done"), row("3", "running")]);
  assert.deepEqual([g.running.map((n) => n.key), g.idle.map((n) => n.key)], [["1", "3"], ["2"]]);
});

test("UX-35: LineageBody names each group from its rows; the keys, data-group and focus order are as they were", () => {
  const lin = read("thread/Lineage.tsx");
  assert.match(lin, /import \{[^}]*\blineageGroupName\b[^}]*\} from "\.\/lineage";/);
  assert.match(lin, /<span id=\{`\$\{props\.scope\}-\$\{g\(\)\.key\}`\}>\{lineageGroupName\(g\(\)\.key, groups\(\)\[g\(\)\.key\]\)\}<\/span>/);
  assert.match(lin, /const GROUPS = \[\s*\{ key: "running", name: "Running" \},\s*\{ key: "idle", name: "Idle" \},\s*\] as const;/);
  assert.match(lin, /<div class="lnb-grp" data-group=\{g\(\)\.key\}>/);
  assert.match(lin, /focusPlan\(s, groups\(\), GROUPS\.map\(\(g\) => g\.key\)\)/);
});

// ── UX-20(2): an ask's trailing buttons wrap as one ─────────────────────────────────────────────────────────────────

test("UX-20(2): Dismiss is always in the .ask-trail each part's row places, after Open when there is one; Open alone stays bare", () => {
  const card = read("asks/AskCard.tsx");
  assert.match(
    card,
    /<Show when=\{canDismiss\(\)\} fallback=\{openButton\(\)\}>\s*<span class="ask-trail">\s*\{openButton\(\)\}\s*\{dismissButton\(\)\}\s*<\/span>/,
  );
  assert.doesNotMatch(card, /discussButton|canDiscuss|noDiscuss/, "no Discuss on a card");
  const css = read("asks/ask-origin.css");
  assert.match(css, /\.ask-trail\{display:inline-flex;flex-wrap:wrap;align-items:center;gap:4px 16px;min-width:0;max-width:100%\}/);
});

// ── UX-20(3): a profile keeps its own case ──────────────────────────────────────────────────────────────────────────

test("UX-20(3): the phone's second line keeps a login's case and capitalizes On only where no profile comes first", async () => {
  const A = await loadTsx("settings/integrations/Area", { "./catalog": { cap, HOSTED_SERVER: () => "Hosted server", YOUR_SERVER: () => "Your server" }, "../../ui": { str } });
  const s = (profiles, on, tier) => A.connectedSecond({ profiles, on, tier });
  assert.equal(s("dev-sam", ""), "dev-sam");
  assert.equal(s("ops-bot", "Mac Studio"), "ops-bot, on Mac Studio");
  assert.equal(s("dev-sam, ops-bot", ""), "dev-sam, ops-bot");
  assert.equal(s("Work and Personal", "Mac Studio"), "Work and Personal, on Mac Studio");
  assert.equal(s("", "Mac mini"), "On Mac mini");
  assert.equal(s("", "Any machine"), "On any machine");
  assert.equal(s("Mac Studio", "Mac Studio"), "On Mac Studio", "a profile named after its machine is said once");
  for (const on of ["mcp.eu.vanta.com", "2 servers", "Hosted server", "Your server"]) assert.equal(s("Northfield", on, "remote"), "Northfield", `${on}: its page says where it is`);
  assert.equal(s("", "mcp.notion.com", "remote"), "On mcp.notion.com", "no profile yet: where it is");
  assert.equal(s("", "Hosted server", "remote"), "On a hosted server");
  assert.equal(s("", "Your server", "remote"), "On your server");
  assert.equal(s("Work", "Mac Studio", "mcp"), "Work, on Mac Studio", "a machine is still said");
  assert.equal(s("", ""), "");
  const area = read("settings/integrations/Area.tsx");
  assert.match(area, /withReason\(connectedSecond\(/, "the phone's row reads it");
  assert.doesNotMatch(area, /return cap\(\[r\.profiles/, "never the whole line capitalized");
});
