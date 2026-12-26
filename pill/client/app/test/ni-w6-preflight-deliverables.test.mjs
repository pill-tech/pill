// NI-W6, DocuSign and finance pre-flight cards (waves/active #50016): a Deliverable's signature status as the member's
// app reads it (`deliverables.signature_status`): its state words and tones, signers in order and the signed count, the
// token the thread's Deliverables and files list appends, Refresh's floor, and the store that reads a thread's files in
// one call (each id once, at most 50 a read, nothing read again while fresh). Then the pre-flight card's NI-W6 polish (a
// document to sign says Approve to sign; an empty ledger is never approved) and the wiring: the bar's slot right after
// `Rev N`, the card's batch read, the drawer's token, the badge's design rules (pills, no dot, no mid-dot, no raw id,
// no table, 44px under a finger). No page.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(HERE, "../src");
const source = (rel) => readFileSync(resolve(SRC, rel), "utf8");
/** A file's source without its comments. */
const code = (rel) => source(rel).replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`\\])\/\/[^\n]*/g, "$1");

const S = await load("deliverables/deliverableSignature");
const P = await load("asks/preflightApproval");
const A = await load("thread/threadAssetsModel");

const NOW = 1_800_000_000_000;
const SENT = {
  deliverable: "dlv_01MAW6000000000000000000A1",
  provider: "docusign",
  status: "sent",
  signers: [
    { name: "Lee Park", email: "lee@northfield.example", role: "Counter-signer", order: 2, status: "sent" },
    { name: "Dana Ruiz", email: "dana@northfield.example", role: "Client", order: 1, status: "completed" },
  ],
  signed_count: 1,
  signer_count: 2,
  updated_at: NOW - 120_000,
  terminal: false,
  ask_id: "ask_01MAW6000000000000000000B1",
  refresh_after: NOW - 1,
};

// ── reading the hub's answer ───────────────────────────────────────────────────────────────────────────────────

test("a status reads its state, its signers in signing order and how many signed", () => {
  const st = S.readSignatureStatus(SENT);
  assert.equal(st.status, "sent");
  assert.deepEqual(st.signers.map((x) => x.name), ["Dana Ruiz", "Lee Park"]);
  assert.equal(st.signedCount, 1);
  assert.equal(st.signerCount, 2);
  assert.equal(st.askId, "ask_01MAW6000000000000000000B1");
  assert.equal(S.signerCountWord(st), "1/2");
  assert.equal(S.signatureLabel(st), "Signature, Sent, 1 of 2 signed");
  // Counted from the signers when the hub leaves the counts out.
  const bare = S.readSignatureStatus({ ...SENT, signed_count: undefined, signer_count: undefined });
  assert.deepEqual([bare.signedCount, bare.signerCount], [1, 2]);
  // A signed count is never more than the signers.
  assert.equal(S.readSignatureStatus({ ...SENT, signed_count: 9 }).signedCount, 2);
});

test("a status the hub cannot vouch for is dropped: no file, a state it never says, a raw id", () => {
  assert.equal(S.readSignatureStatus({ ...SENT, deliverable: "" }), null);
  assert.equal(S.readSignatureStatus({ ...SENT, deliverable: "not an id!" }), null);
  assert.equal(S.readSignatureStatus({ ...SENT, status: "exploded" }), null);
  assert.equal(S.readSignatureStatus({ ...SENT, ask_id: "ask 1; drop" }).askId, "");
  const many = S.readSignatureStatuses({ statuses: [SENT, { ...SENT, status: "signed" }, null, { status: "sent" }] });
  assert.equal(many.length, 1, "one per file, the first said");
  assert.deepEqual(S.readSignatureStatuses(null), []);
  assert.deepEqual(S.readSignatureStatuses({ statuses: "x" }), []);
});

test("state words and tones: Draft, Sent, Delivered wait; Signed is done; Declined and Voided are faults", () => {
  const words = ["created", "sent", "delivered", "signed", "declined", "voided"].map((x) => [S.signatureWord(x), S.signatureTone(x)]);
  assert.deepEqual(words, [
    ["Draft", "quiet"],
    ["Sent", "quiet"],
    ["Delivered", "quiet"],
    ["Signed", "ok"],
    ["Declined", "fault"],
    ["Voided", "fault"],
  ]);
  assert.equal(S.providerWord("docusign"), "DocuSign");
  assert.deepEqual(S.signerStateWord("completed"), { word: "Signed", tone: "ok" });
  assert.deepEqual(S.signerStateWord("declined"), { word: "Declined", tone: "fault" });
  assert.deepEqual(S.signerStateWord("delivered"), { word: "Opened", tone: "quiet" });
  assert.deepEqual(S.signerStateWord(""), { word: "", tone: "quiet" });
  // Signed whole: the state says it, no count beside it.
  assert.equal(S.signerCountWord(S.readSignatureStatus({ ...SENT, status: "signed", signed_count: 2 })), "");
  assert.equal(S.signerCountWord(S.readSignatureStatus({ ...SENT, signers: [], signer_count: 0 })), "");
  // An envelope that ended says how in its word alone; its popover still says how many had signed.
  for (const status of ["declined", "voided"]) {
    const ended = S.readSignatureStatus({ ...SENT, status, terminal: true });
    assert.equal(S.signerCountWord(ended), "");
    assert.equal(S.signatureLabel(ended), `Signature, ${S.signatureWord(status)}`);
    assert.equal(S.signedOfAll(ended), "1/2");
  }
  assert.equal(S.signedOfAll({ signedCount: 0, signerCount: 0 }), "");
});

test("a terminal envelope is never refreshed; an open one only past the hub's floor", () => {
  const st = S.readSignatureStatus(SENT);
  assert.equal(S.canRefresh(st, NOW), true);
  assert.equal(S.canRefresh({ ...st, refreshAfter: NOW + 5_000 }, NOW), false);
  assert.equal(S.canRefresh(S.readSignatureStatus({ ...SENT, status: "signed", terminal: true }), NOW), false);
  // Terminal follows the state when the hub leaves it out.
  assert.equal(S.readSignatureStatus({ ...SENT, status: "voided", terminal: undefined }).terminal, true);
  assert.equal(S.readSignatureStatus({ ...SENT, status: "delivered", terminal: undefined }).terminal, false);
});

test("no word drawn carries a mid-dot or an id", () => {
  const st = S.readSignatureStatus(SENT);
  const drawn = [S.signatureWord(st.status), S.signerCountWord(st), S.signatureLabel(st), S.signatureToken(st), S.providerWord(st.provider), ...st.signers.map((x) => S.signerStateWord(x.status).word)];
  for (const w of drawn) {
    assert.ok(!w.includes("\u00b7"), `mid-dot in ${w}`);
    assert.ok(!/\b(dlv|ask|oac|thr)_[0-9A-Z]/.test(w), `raw id in ${w}`);
  }
});

// ── reading many in one call ───────────────────────────────────────────────────────────────────────────────────

test("ids are read each once, well formed, at most 50 a read", () => {
  const ids = Array.from({ length: 120 }, (_, i) => `dlv_${String(i).padStart(4, "0")}`);
  const chunks = S.chunkIds([...ids, ids[3], "bad id!", "", null, 7]);
  assert.deepEqual(chunks.map((c) => c.length), [50, 50, 20]);
  assert.equal(new Set(chunks.flat()).size, 120);
  assert.deepEqual(S.chunkIds([]), []);
});

test("the store reads every file asked in one tick in one call, and never again while fresh", async () => {
  let t = NOW;
  const calls = [];
  const queue = [];
  const store = S.createSignatureStore({
    now: () => t,
    defer: (fn) => queue.push(fn),
    read: async (args) => {
      calls.push(args);
      return { statuses: (args.deliverables ?? [args.deliverable]).filter((id) => id.endsWith("1")).map((id) => ({ ...SENT, deliverable: id })) };
    },
  });
  let told = 0;
  store.subscribe(() => told++);
  const release = store.hold(["dlv_a1", "dlv_b2"]);
  store.want(["dlv_a1", "dlv_c1"]);
  assert.equal(queue.length, 1, "one flush for the whole tick");
  await queue.shift()();
  assert.equal(calls.length, 1);
  assert.deepEqual(calls[0], { deliverables: ["dlv_a1", "dlv_b2", "dlv_c1"] });
  assert.equal(store.get("dlv_a1").status, "sent");
  assert.equal(store.get("dlv_b2"), null, "no envelope: null, kept so it is not asked again");
  assert.equal(store.get("dlv_zz"), undefined, "never read: undefined");
  assert.equal(told, 1);
  // Fresh: nothing goes out.
  store.want(["dlv_a1", "dlv_b2"]);
  assert.equal(queue.length, 0);
  // Stale: read again.
  t += S.SIGNATURE_STALE_MS + 1;
  store.want(["dlv_a1"]);
  await queue.shift()();
  assert.equal(calls.length, 2);
  // Forced (the sweep): read again whatever its age.
  store.want(store.held(), true);
  await queue.shift()();
  assert.deepEqual(calls[2], { deliverables: ["dlv_a1", "dlv_b2"] });
  release();
  release();
  assert.deepEqual(store.held(), []);
});

test("the store reads more than 50 files in reads of 50, and a failed read keeps what it had", async () => {
  const calls = [];
  let fail = false;
  const queue = [];
  const store = S.createSignatureStore({
    defer: (fn) => queue.push(fn),
    read: async (args) => {
      calls.push(args.deliverables.length);
      if (fail) throw new Error("offline");
      return { statuses: [] };
    },
  });
  store.want(Array.from({ length: 101 }, (_, i) => `dlv_${i}`));
  await queue.shift()();
  assert.deepEqual(calls, [50, 50, 1]);
  fail = true;
  store.want(["dlv_new"], true);
  await queue.shift()();
  assert.equal(store.get("dlv_new"), null);
});

test("Refresh reads one file at its provider and keeps the answer", async () => {
  const calls = [];
  const store = S.createSignatureStore({
    defer: () => {},
    read: async (args) => {
      calls.push(args);
      return { statuses: [{ ...SENT, deliverable: args.deliverable, status: "signed", signed_count: 2, terminal: true }] };
    },
  });
  const st = await store.refresh("dlv_01MAW6000000000000000000A1");
  assert.deepEqual(calls, [{ deliverable: "dlv_01MAW6000000000000000000A1", refresh: true }]);
  assert.equal(st.status, "signed");
  assert.equal(store.get("dlv_01MAW6000000000000000000A1").terminal, true);
  assert.equal(await store.refresh("bad id!"), null);
});

test("a sweep that answers after a newer refresh never puts the older status back (m4)", async () => {
  const ID = "dlv_01MAW6000000000000000000A1";
  let answerSweep;
  const store = S.createSignatureStore({
    defer: (fn) => void fn(),
    read: (args) =>
      args.refresh
        ? Promise.resolve({ statuses: [{ ...SENT, deliverable: ID, status: "signed", signed_count: 2, terminal: true }] })
        : new Promise((ok) => {
            answerSweep = () => ok({ statuses: [{ ...SENT, deliverable: ID, status: "delivered" }] });
          }),
  });
  store.want([ID]);
  await store.refresh(ID);
  assert.equal(store.get(ID).status, "signed");
  answerSweep();
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(store.get(ID).status, "signed", "the sweep started first and answered last: dropped");
});

test("a session keeps a bounded number of statuses, never one still shown", async () => {
  let t = 0;
  const store = S.createSignatureStore({ defer: (fn) => void fn(), now: () => (t += 1), read: async (args) => ({ statuses: (args.deliverables ?? []).map((d) => ({ ...SENT, deliverable: d })) }) });
  const id = (n) => `dlv_01MAW60000000000000000${String(n).padStart(4, "0")}`;
  const release = store.hold([id(0)]);
  for (let n = 1; n <= S.SIGNATURE_KEPT_MOST + 20; n += 50) {
    store.want(Array.from({ length: 50 }, (_, i) => id(n + i)));
    await new Promise((r) => setTimeout(r, 0));
  }
  assert.ok(store.get(id(0)), "a file still shown is kept");
  assert.equal(store.get(id(1)), undefined, "the oldest not shown went first");
  release();
});

test("F7: a finger's 44px target holds a round 24px face, never one cut by borders; waiting reads as a clock", () => {
  const css = readFileSync(resolve(SRC, "deliverables/deliverables.css"), "utf8");
  const ours = css.slice(css.indexOf("a signature's state (NI-W6"));
  // A control's height: 44px on a phone and under a finger (unified.css). Never a finger's block of its own here: three
  // tests of the surface's chrome read the sheet's last one as theirs.
  assert.match(ours, /\.dlv-sig-btn\{[^}]*min-height:var\(--u-tap\)/);
  assert.ok(!/@media[^{]*pointer:coarse/.test(ours), "sized by --u-tap");
  assert.match(ours, /\.dlv-sig-face\{[^}]*height:24px;[^}]*border-radius:var\(--u-r-pill\)/);
  // A pill clipped to its padding box inside uneven borders has squashed ends (an oval), so the target is never made so.
  for (const rule of ours.match(/\.dlv-sig-(?:btn|face)\{[^}]*\}/g) ?? []) assert.ok(!/background-clip|border(?:-block|-inline)?:\d+px solid transparent/.test(rule), rule);
  assert.match(ours, /\.dlv-sig-kv>div\{[^}]*justify-content:space-between/);
  assert.equal(S.signatureIcon("sent"), "i-clock");
  assert.equal(S.signatureIcon("delivered"), "i-clock");
  assert.equal(S.signatureIcon("signed"), "i-check");
  assert.equal(S.signatureIcon("declined"), "i-fault");
  assert.equal(S.signatureIcon("created"), "i-sign");
});

test("a signed file's bar is its own at every width, and never drops its word or a failed save; its count goes last", () => {
  // Where its parts land (one start edge in either direction, nothing cut, nothing under the actions) is measured on the
  // real app by ni-w6-preflight-shots.mjs (`BAR`); here, only what no picture shows.
  const css = readFileSync(resolve(SRC, "deliverables/deliverables.css"), "utf8");
  const ours = css.slice(css.indexOf("a signature's state (NI-W6")).replace(/\/\*[\s\S]*?\*\//g, "");
  const narrow = [...ours.matchAll(/@container dlv (?:\(min-width:\d+px\) and )?\(max-width:\d+px\)\{((?:[^{}]*\{[^{}]*\})*)\s*\}/g)].map((m) => m[1]).join("\n");
  const sels = [...narrow.matchAll(/([^{}]+)\{/g)].map((m) => m[1].trim());
  assert.ok(sels.length > 12, `the narrow rules: ${sels.length}`);
  for (const sel of sels) assert.match(sel, /^(?:\.dlv(?:\[data-placement=panel\])?>)?\.dlv-bar:has\(\.dlv-sig-btn\)/, "a file with no signature keeps its bar");
  // What gives way for want of room: the signature's mark, and what another place says too (the proposals' words beside
  // their count, Compare in Version history, the studio in More). Its count only where proposals share the line with a
  // way back to the head or a word that needs the member. Never its word, the file's name or the sidebar's toggle.
  const goes = [...narrow.matchAll(/([^{}]+)\{[^{}]*display:none/g)].map((m) => m[1].trim());
  const lone = "\\.dlv-(?:sig-ic|pill-word|pill-review|compare-word|studio-btn|compare-btn\\[aria-pressed=false\\])";
  const crowded = ".dlv-bar:has(.dlv-sig-btn):has(.dlv-proposal-pill):has(.dlv-head-btn,.dlv-save:is(.is-conflict,.is-error)) .dlv-sig-n";
  assert.ok(goes.includes(crowded));
  // The count goes in two ranges and no other: under 360px, and from 600 to 759px. Anywhere else it is drawn.
  const ranges = [...ours.matchAll(/@container dlv ([^{]+)\{((?:[^{}]*\{[^{}]*\})*)\s*\}/g)].filter((m) => /\.dlv-sig-n(?![\w-])[^{}]*\{[^{}]*display:none/.test(m[2])).map((m) => m[1].trim());
  assert.deepEqual(ranges, ["(max-width:359px)", "(min-width:600px) and (max-width:759px)"]);
  assert.equal([...ours.matchAll(/\.dlv-sig-n(?![\w-])[^{}]*\{[^{}]*display:none/g)].length, ranges.length, "never outside them");
  for (const sel of goes) if (sel !== crowded) assert.match(sel, new RegExp(` (?:${lone}|:is\\(${lone}(?:,${lone})*\\))$`), "never the word, the name or a control with no other place");
  // Hidden from sight alone (still read out): a word at rest and Edit Rev H's words, never Conflict or Save failed.
  for (const m of narrow.matchAll(/([^{}]+)\{[^{}]*clip-path/g)) assert.match(m[1], / \.dlv-(?:head-word|save:not\(\.is-error,\.is-conflict,\.is-uploading\))$/);
  // A finger's pressed `Rev N`: the same clear edge on every side, or its face is an oval.
  assert.ok(!/\.dlv-rev-btn\{[^}]*border-(?:inline|block|top|right|bottom|left)/.test(narrow));
});

test("a phone's Find, open on a signed file, is the bar's last line", () => {
  // Every part of the narrow bar takes a place in its order; one left at the start (0) stands beside Back, before the name.
  const css = readFileSync(resolve(SRC, "deliverables/deliverables.css"), "utf8");
  const ours = css.slice(css.indexOf("a signature's state (NI-W6")).replace(/\/\*[\s\S]*?\*\//g, "");
  const narrow = ours.match(/@container dlv \(max-width:599px\)\{((?:[^{}]*\{[^{}]*\})*)\s*\}/)[1];
  const order = (sel) => Number(narrow.match(new RegExp(`${sel.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\{[^}]*order:(\\d+)`))?.[1]);
  const find = order(".dlv>.dlv-bar:has(.dlv-sig-btn)>.dlv-find-row");
  const others = [...narrow.matchAll(/order:(\d+)/g)].map((m) => Number(m[1])).filter((n) => n !== find);
  assert.ok(others.length >= 6 && others.every((n) => n < find), `Find ${find}, the rest ${others}`);
  assert.match(css, /\.dlv-bar>\.dlv-find-row\{[^}]*flex:0 0 calc\(100% \+ 2\*var\(--u-gutter\)\)/, "a line of its own");
  // Its face stays the 32px pill every Find has under a finger, in a target of the finger's full height.
  assert.match(css, /\.dlv-find-row \.dlv-find-input\{--_edge:calc\(\(var\(--u-tap\) - 32px\)\/2\);[^}]*padding-block:0;border:var\(--_edge\) solid transparent;background-clip:padding-box\}/);
});

// ── the thread's Deliverables and files ─────────────────────────────────────────────────────────────────────────

test("the drawer appends the signature's word as one token, nothing for a file with no envelope", () => {
  const list = A.buildAssets({
    deliverables: [
      { id: "dlv_1", name: "Order form.pdf", media_type: "application/pdf", revision_count: 2, updated_at: 3, signature: S.signatureToken(S.readSignatureStatus(SENT)) },
      { id: "dlv_2", name: "Notes.md", media_type: "text/markdown", revision_count: 1, updated_at: 2, signature: S.signatureToken(null) },
    ],
    turns: [],
  });
  assert.deepEqual(list[0].tokens, ["Rev 2", "Sent"]);
  assert.deepEqual(list[1].tokens, []);
  for (const a of list) for (const tk of a.tokens) assert.ok(!tk.includes("\u00b7") && !/_[0-9A-Z]{4,}/.test(tk), tk);
});

// ── the pre-flight card's polish ───────────────────────────────────────────────────────────────────────────────

test("a document to sign says Approve to sign; any other keeps Approve; an asker's own label wins", () => {
  assert.equal(P.readPreflight({ category: "signature", action: "Send for signature" }).approveLabel, "Approve to sign");
  assert.equal(P.readPreflight({ category: "finance" }).approveLabel, "Approve");
  assert.equal(P.readPreflight({ category: "signature", approve_label: "Send envelope" }).approveLabel, "Send envelope");
});

test("a ledger with nothing posted is never approved, as the hub refuses it", () => {
  const empty = P.balanceOf(P.readPreflight({ line_items: [{ description: "Nothing", debit: 0 }, { description: "Nothing", credit: 0 }], totals: { currency: "USD" } }));
  assert.equal(empty.balanced, false);
  assert.equal(P.balanceFault(empty, "USD"), "Nothing to post");
  const ok = P.balanceOf(P.readPreflight({ line_items: [{ description: "Rent", debit: 120_000 }, { description: "Bank", credit: 120_000 }], totals: { currency: "USD", debit_total: 120_000, credit_total: 120_000 } }));
  assert.equal(ok.balanced, true);
  const off = P.balanceOf(P.readPreflight({ line_items: [{ description: "Rent", debit: 120_000 }, { description: "Bank", credit: 100_000 }], totals: { currency: "USD" } }));
  assert.equal(P.balanceFault(off, "USD"), `Out of balance ${P.money(20_000, "USD")}`);
});

// ── wiring and design rules ────────────────────────────────────────────────────────────────────────────────────

test("the bar draws the badge right after Rev N; the view reads it for a shown file, never for a card's crop", () => {
  const surface = code("deliverables/DeliverableSurface.tsx");
  const rev = surface.indexOf('chrome().left.includes("revision")');
  const slot = surface.indexOf("{props.signature}");
  const pill = surface.indexOf("waitingPill()}>");
  assert.ok(rev > 0 && slot > rev && pill > slot, "signature slot between the revision and the proposals pill");
  const view = code("deliverables/DeliverableView.tsx");
  assert.match(view, /useSignature\(\(\) => \(!isCard\(\) && isDeliverable\(\)/);
  assert.match(view, /signature=\{/);
  const card = code("thread/DeliverableCard.tsx");
  assert.match(card, /useSignature\(/);
  assert.ok(!/read\(\s*["']deliverables\.signature_status/.test(card), "a card never reads on its own");
  const thread = code("thread/Thread.tsx");
  assert.match(thread, /useSignatures\(/);
  assert.match(thread, /signature: signatureToken\(/);
});

test("the badge keeps the design rules: pills, a popover held 8px in, no table, dot, mid-dot or orange", () => {
  const badge = code("deliverables/DeliverableSignatureBadge.tsx");
  assert.match(badge, /class=\{`dlv-sig-btn/);
  assert.match(badge, /"pop upop dlv-sig-pop"/);
  assert.match(badge, /collisionPadding=\{8\}/);
  assert.ok(!/<table|\u00b7|-dot/.test(badge), "no table, mid-dot or dot");
  const css = readFileSync(resolve(SRC, "deliverables/deliverables.css"), "utf8");
  const ours = css.slice(css.indexOf("a signature's state (NI-W6"));
  assert.ok(ours.length > 100);
  assert.ok(!/subgrid|orange|#f[0-9a-f]9|1px solid|inset 0 0 0 1px/i.test(ours), "no subgrid, orange, box border or ring");
  assert.match(ours, /\.dlv-sig-btn\{[^}]*border-radius:var\(--u-r-pill\)/);
  assert.match(ours, /\.dlv-sig-act\{[^}]*border-radius:var\(--u-r-pill\)/);
  assert.match(ours, /\.upop\.pop\.dlv-sig-pop\{[^}]*border:0/, "no hairline: `.bd .upop` draws one unless outranked");
  assert.match(ours, /\.dlv-sig-act\{[^}]*height:var\(--u-tap\)/);
  assert.match(ours, /\.dlv-sig-row\{[^}]*min-height:44px/);
  const lineage = readFileSync(resolve(SRC, "thread/thread-lineage.css"), "utf8");
  assert.match(lineage, /\.dlc-sig\{[^}]*border-radius:var\(--u-r-pill\)/);
});
