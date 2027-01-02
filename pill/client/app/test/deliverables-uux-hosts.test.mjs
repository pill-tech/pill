// DL-2C Step 4 (board #13256, #13266): where the Deliverable Surface is hosted. The pure parts are compiled and run (an
// ask's answer and what it carries, a thread's cards kept by id, the file beside a thread and its close steps, a
// reader's trouble words); the wiring that needs a page is read from its source (every file an ask pins, the pin's
// window and its Escape, Notice Focus's ways out and Delivered, Start thread with the replies that wait, links to
// files outside a thread, the retired words).

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const read = (f) => asEnglish(readFileSync(resolve(SRC, f), "utf8"), { tr: "" });
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "").replace(/\{\/\*[\s\S]*?\*\/\}/g, "");
// A rule inside an `@media (hover:hover)` block, however many rules (or selector lists) that block holds; comments never count.
const underHover = (css, sel, decl) => [...css.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/@media \(hover:hover\)\{((?:[^{}]*\{[^{}]*\})*)\s*\}/g)].some(([, body]) =>
  [...body.matchAll(/([^{}]+)\{([^{}]*)\}/g)].some(([, s, d]) => s.split(",").map((x) => x.trim()).includes(sel) && d.split(";").map((x) => x.trim()).includes(decl)));

const [pins, cards, beside, explorer] = await loadMany(["asks/askPin", "thread/deliverablePlacement", "thread/besideStore", "files/explorer"]);

const ME = { kind: "member", member: "mem_owner" };
const OTHER = { kind: "member", member: "mem_other" };

describe("an ask's answer carries what was written on its files", () => {
  const fresh = pins.askPinModel({ pin: { is_stale: false }, me: ME });
  const edited = pins.askPinModel({ pin: { is_stale: true, moved_by: ME, pinned_state: "committed" }, me: ME });
  const stale = pins.askPinModel({ pin: { is_stale: true, moved_by: OTHER, pinned_state: "committed" }, me: ME, pinnedSeq: 12, headSeq: 13 });
  const compared = pins.askPinModel({ pin: { is_stale: true, moved_by: OTHER, pinned_state: "committed" }, me: ME, pinnedSeq: 12, headSeq: 13, compared: true });

  test("Approve with my edits names the revision edited, with no drafts too", () => {
    assert.deepEqual(pins.carryPlan({ verdict: "yes", lead: { model: edited, head: "rev_14" }, draftIds: [] }), { edited_revision: "rev_14", attached_note_ids: [] });
  });
  test("Approve rev Y, once compared, names rev Y", () => {
    assert.deepEqual(pins.carryPlan({ verdict: "yes", lead: { model: compared, head: "rev_13" }, draftIds: ["dnt_1"] }), { edited_revision: "rev_13", attached_note_ids: ["dnt_1"] });
    assert.equal(pins.carryPlan({ verdict: "yes", lead: { model: stale, head: "rev_13" }, draftIds: [] }), null, "not compared yet: nothing approved");
  });
  test("a fresh Approve or Request changes carries only the drafts; nothing at all sends no review", () => {
    assert.equal(pins.carryPlan({ verdict: "yes", lead: { model: fresh, head: "rev_3" }, draftIds: [] }), null);
    assert.deepEqual(pins.carryPlan({ verdict: "no", lead: { model: edited, head: "rev_14" }, draftIds: ["dnt_1", "dnt_2"] }), { attached_note_ids: ["dnt_1", "dnt_2"] });
    assert.deepEqual(pins.carryPlan({ verdict: null, lead: { model: edited, head: "rev_14" }, draftIds: ["dnt_1"] }), { attached_note_ids: ["dnt_1"] }, "an ask of several questions");
  });

  test("the ask's screen sends it only once the answer is ready, never before", () => {
    const view = code(read("asks/AskView.tsx"));
    const verdict = view.indexOf("if (list.length === 1 && verdict) {");
    const carried = view.indexOf("await carried(", verdict);
    const answered = view.indexOf("ok = await sendDraft(", verdict);
    assert.ok(verdict > 0 && carried > verdict && carried < answered, "the verdict path: carried before it answers, after the checks");
    assert.ok(view.indexOf("if (uploading()) return;") < verdict, "a file still uploading stops it first");
    const several = view.indexOf("if (missing.length) return showMissing(asRead(missing, ([pid]) => pid));");
    const carriedMany = view.indexOf("await carried(", several);
    assert.ok(several > 0 && carriedMany > several && carriedMany < view.indexOf('send("ask.answer_many"'), "several questions: carried after the checks");
    assert.match(view, /onCarry=\{\(c\) => \(carry = c\)\}/);
    const pin = code(read("asks/AskPin.tsx"));
    const press = pin.slice(pin.indexOf("const press = (e: MouseEvent"), pin.indexOf("const answerable = () =>"));
    assert.ok(press.includes("props.onAnswer(e"), "a press answers through the ask's screen");
    assert.doesNotMatch(press, /answer_review|sendDeliverableCommand/, "the pin never sends the review on its own");
    // Every file's replies go IN the one review (#36396 B1), and leave the queue once it is taken.
    assert.match(pin, /\.\.\.\(allReplies\.length \? \{ replies: allReplies \} : \{\}\)/, "replies in the review, every file's together");
    // Taken for the answer, released with it: taken by the hub, they leave the queue; refused, they wait (#36396 P2-1).
    // Let go in a `finally` (#36396 m-B): a throw anywhere after the take never leaves them on their way.
    assert.match(pin, /let answered = false;\s*try \{/);
    assert.match(pin, /answered = true;\s*\} finally \{\s*for \(const r of replies\) r\.done\(answered\);\s*\}/);
    // Sent at once (Wave Instant-Client, #33256) only when nothing is carried: a pinned ask waits for its carry, but one
    // with nothing of the member's on its files, whose check then runs ahead of the answer (`AnswerCarry.clean`).
    assert.equal((view.match(/const ahead = [^\n]*goesAtOnce\([^\n]* \? aheadOf\([^\n]*\) : false;\s*if \(ahead !== false\) \{/g) ?? []).length, 2, "both paths that go at once ask the carry first");
    assert.match(view, /const aheadOf = \(verdict: "yes" \| "no" \| null\) => \(carry \? \(carry\.clean\(verdict\) \?\? false\) : null\);/, "anything to carry: it waits");
    const clean = pin.slice(pin.indexOf("const clean = "), pin.indexOf("createEffect(", pin.indexOf("const clean = ")));
    assert.match(clean, /if \(totalNotes\(\) > 0 \|\| list\.some\(\(p\) => queuedReplies\(p\.deliverable\)\.size > 0\)\) return null;/, "a note or a reply waiting");
    assert.match(clean, /if \(pinsUnsaved\([^\n]*\.edits\)\) return null;/, "an edit");
    assert.match(clean, /if \(list\.some\(\(p\) => modelOf\(p\)\.state !== "fresh"\)\) return null;/, "a file that moved");
    assert.ok(clean.indexOf("await readPins({ ask })") > 0 && clean.indexOf("await readPins({ ask })") < clean.indexOf("approvalCheck("), "a yes is checked with the hub before it is sent");
    assert.ok(clean.indexOf("approvalCheck(") < clean.indexOf('"deliverable.answer_review"'), "and before anything else is");
  });

  test("every file the ask pins is shown, and the foot is drawn only with answers in it", () => {
    const pin = code(read("asks/AskPin.tsx"));
    assert.doesNotMatch(pin, /deliverables\?\.\[0\]/);
    assert.match(pin, /<For each=\{opened\(\) \? pins\(\)\.map\(\(p\) => p\.deliverable\) : \[\]\}>/);
    assert.match(pin, /foot=\{answerable\(\) \? answers\(true\) : undefined\}/);
    assert.match(pin, /foot=\{props\.open !== "panel" \? props\.foot : undefined\}/);
  });
});

describe("a pinned file over the window", () => {
  test("Escape from Compare goes back through the file's close steps, from Expanded it closes nothing; what is behind is inert", () => {
    const frame = code(read("asks/PinFrame.tsx"));
    assert.match(frame, /sib\.setAttribute\("inert", ""\)/);
    assert.match(frame, /e\.key !== "Escape"/);
    for (const f of ["asks/AskPin.tsx", "asks/NoticeView.tsx"]) {
      const v = code(read(f));
      assert.match(v, /<PinFrame placement=/, f);
      assert.match(v, /if \(check && !\(await check\(\)\)\) return;/, `${f}: the close steps first`);
      // Each host keeps the close steps of its newest mount alone; Notice Focus hands them up (`newest`), Dismiss running them all.
      if (f === "asks/NoticeView.tsx") assert.match(v, /const closeOf = newest<\(\) => Promise<boolean>>\(\(c\) => \{\s*check = c;/, f);
      else assert.match(v, /if \(c\) mine = check = c;\s*else if \(mine && check === mine\) check = null;[\s\S]*?const closeCheck = closeCheckOf\(\);[\s\S]*?closeCheck=\{closeCheck\}/, f);
      assert.match(v, /const back = \(\) => \{\s*props\.onOpen\("panel"\);\s*setMount\(\(n\) => n \+ 1\);/, `${f}: mounted again after Compare's close steps, no frame latched to a released session`);
      // Expanded and back is the one mount (#59658): no close step, and nothing mounted again.
      assert.match(v, /const collapse = \(\) => props\.onOpen\("panel"\);/, f);
      assert.match(v, /const escape = async \(\) => \{\s*if \(expanded\(\)\) return collapse\(\);\s*if \(check && /, `${f}: Escape from Expanded`);
      // Close is that same way back, and runs no close step where nothing closes; a step along the files keeps each mounted.
      assert.match(v, /onClose=\{[^\n]*\? \(\) => \(expanded\(\) \? collapse\(\) : back\(\)\) : undefined\}\s*closeKeeps=\{expanded\(\)\}/, `${f}: Close from Expanded`);
      assert.match(v, /keeps: expanded\(\),/, f);
      assert.doesNotMatch(v, /trail=\{/, f);
      // One frame lets go, and the focus with it, before the next covers the page, with nothing painted between.
      assert.match(v, /setTab\(next\);\s*setOpen\(null\);\s*flush\(\);\s*letFocusGo\(\);\s*setOpen\(\{ deliverable: next, placement: "fullpage" \}\);\s*flush\(\);/, f);
      assert.match(v, /if \(placementCloses\(from, pl\)\) setMount\(\(n\) => n \+ 1\);/, f);
      assert.equal((v.match(/setMount\(/g) ?? []).length, 3, `${f}: Back from Compare, a placement that closes, a step from Compare; nothing else mounts it again`);
    }
  });
});

describe("Notice Focus", () => {
  const view = code(read("asks/NoticeView.tsx"));
  test("Delivered stays in Compare; More has the ways out Expanded and compared", () => {
    assert.match(view, /pin=\{props\.pin\}\s*delivered\s/);
    assert.match(view, /onOpenThread=\{fromThread\(\) \?/);
    assert.match(view, /onOpenInFiles=\{inFilesOf\(id\) \?/);
  });
  test("Start thread carries the replies that wait, counted in its words, sent only on Start", () => {
    assert.match(view, /queuedReplies: repliesToSend\(id, l\?\.draftIds \?\? \[\]\)/);
    // Start's own count is its brief's: a reply that stays back is in neither. Dismiss still asks about every one.
    assert.match(view, /const startTakes = \(id: string\) => \(loadedOf\(id\)\?\.drafts \?\? 0\) \+ repliesToSend\(id, loadedOf\(id\)\?\.draftIds \?\? \[\]\);/);
    assert.match(view, /noticePinModel\(\{[^}]*drafts: startTakes\(p\.deliverable\)/);
    // As the file's own tray says it, live; as last read for a file not drawn.
    assert.match(view, /const sendsBackOf = \(id: string\) => !!sendBackThread\(id\) && \(pending\(\)\.get\(id\)\?\.waiting\(\) \?\? \(waitingHere\(id\) > 0 \|\| !!loadedOf\(id\)\?\.edits\)\);/);
    assert.match(view, /const waitingHere = \(id: string\) => \(loadedOf\(id\)\?\.drafts \?\? 0\) \+ queuedReplies\(id\)\.size;/);
    // A file's own Start thread (`DeliverableView`) says the same of its brief.
    assert.match(code(read("deliverables/DeliverableView.tsx")), /draftIds,\s*queuedReplies: t\.kind === "deliverable" \? repliesToSend\(r\.id, draftIds\) : 0,/);
    // Flushed by the composer once Start made the thread (`deliverables/carry.ts`), never from Notice Focus.
    assert.doesNotMatch(view, /flushReplies\(/);
  });
  test("the Inbox's cards read their pins in one read", () => {
    assert.match(view, /readManyPins\(\{ notices \}\)/);
    assert.match(view, /usePins\(\(\) => props\.notice, true, undefined, \(\) => row\(\)\?\.rev\)/);
  });
});

describe("a thread's cards", () => {
  test("kept by id: a list read again with the same files draws nothing again", () => {
    const a = [{ id: "del_b", rev: 2, updated_at: 2, created_at: 2, name: "b", revision_count: 1 }, { id: "del_a", rev: 1, updated_at: 1, created_at: 1, name: "a", revision_count: 1 }];
    const first = cards.keepRecords([], a);
    assert.equal(cards.keepRecords(first, a.map((d) => ({ ...d }))), first, "new objects, same ids: the same array");
    const placed = cards.placeDeliverables([], first, { hasEarlier: false });
    assert.deepEqual(placed.loose.map((d) => d.id), ["del_a", "del_b"], "oldest change first");
    assert.equal(cards.keepPlacement(placed, cards.placeDeliverables([], a.map((d) => ({ ...d })), { hasEarlier: false })), placed);
    const card = code(read("thread/DeliverableCard.tsx"));
    assert.match(card, /<For each=\{props\.placed \?\? \[\]\} keyed=\{\(p\) => p\.key\}>/);
    assert.match(card, /<For each=\{props\.list\} keyed=\{\(d\) => d\.id\}>/);
  });
  test("Compare and Review open Compare on the proposal that waits", () => {
    const card = code(read("thread/DeliverableCard.tsx"));
    // The crop pressed while it shows a proposal opens that proposal, as the head says it (#36396 A1).
    assert.match(card, /const rev = compare \? proposal\(\)\?\.id : \(cropRev\(\) \?\? undefined\);/);
    assert.match(card, /view: "compare" as const \} : \{\}\), \.\.\.\(rev \? \{ rev \} : \{\}\)/);
  });
});

describe("the file beside a thread", () => {
  test("a second file waits for the first one's close steps; a no keeps the first", async () => {
    const t = "thr_x";
    const a = { target: { kind: "deliverable", id: "del_a" } };
    const b = { target: { kind: "deliverable", id: "del_b" } };
    assert.equal(await beside.openBeside(t, a), true);
    let asked = 0;
    beside.setBesideCheck(t, async () => (asked++, false));
    assert.equal(await beside.openBeside(t, a), true, "the same file: nothing asked");
    assert.equal(asked, 0);
    assert.equal(await beside.openBeside(t, b), false);
    assert.equal(beside.besideOf(t).target.id, "del_a");
    assert.equal(await beside.leaveBeside(t), false, "Escape, the scrim, the lineage: stays");
    beside.setBesideCheck(t, async () => true);
    assert.equal(await beside.openBeside(t, b), true);
    assert.equal(beside.besideOf(t).target.id, "del_b");
    beside.setBesideView(t, "expanded");
    assert.equal(beside.besideOf(t).view, "expanded", "Expanded in place: the same file");
    beside.setBesideView(t, undefined);
    assert.equal(beside.besideOf(t).view, undefined);
    assert.equal(await beside.leaveBeside(t), true);
    assert.equal(beside.besideOf(t), null);
    beside.setBesideCheck(t, null);
  });
  test("the thread closes and replaces its file through those steps; a phone shows Full screen; Expand works for any file", () => {
    const thread = code(read("thread/Thread.tsx"));
    assert.match(thread, /closeFile: \(\) => leaveBeside\(props\.id\)/);
    assert.match(thread, /<FileFrame[^>]*onClose=\{\(\) => leaveBeside\(props\.id\)\}/);
    assert.match(thread, /closeCheck=\{\(c\) => setBesideCheck\(props\.id, c\)\}/);
    assert.match(thread, /const surfacePlacement = \(\): DeliverablePlacement => \(phone\(\) \? "mobile" :/);
    assert.match(thread, /placement=\{surfacePlacement\(\)\}/);
    assert.match(thread, /if \(!routed \|\| phone\(\)\) return setBesideView\(props\.id, p === "compare" \? "compare" : "expanded"\);/);
    assert.match(thread, /if \(!\(await mayLeaveBeside\(props\.id\)\)\) return;/);
    assert.match(thread, /<Show when=\{besideKey\(\)\} keyed>/, "kept by which file, not by the object");
    const layout = code(read("thread/ThreadLayout.tsx"));
    assert.match(layout, /void Promise\.resolve\(i\.closeFile\?\.\(\) \?\? true\)\.then\(\(ok\) => \{\s*if \(!ok\) return;/);
    // Escape and the scrim run those steps and no more: the focus goes back once the frame is gone, whatever closed it.
    assert.match(layout, /const close = \(\) => props\.onClose\(\);/);
    assert.match(layout, /return \(\) => queueMicrotask\(\(\) => besideGone\(pane, overEmpty\)\);/);
  });
});

// itm_01MAKTN084: a file a thread's own machine keeps by a path of the thread's (`out/index.html`), its folder not known
// here, has no address in Files. The wiring runs as the source has it, over the real `filesPlaceAt` and `markFile`.
const fileRows = { "thread:thr_loose": { id: "thr_loose", node: "nod_mac" }, "thread:thr_site": { id: "thr_site", node: "nod_mac", folder: "/work/site" } };
const went = [];
const opened = {};
globalThis.__filesAt = { rows: fileRows, went, opened };
const [files, known] = await loadMany(["files/threadFile", "files/explorer"], {
  "../sync": "const the = () => ({ row: (kind, key) => globalThis.__filesAt.rows[kind + ':' + key] }), read = async () => { throw new Error('no'); };",
  "../deliverables/overlayStore": "const openDeliverableOverlay = () => {};",
  "../ui": "const str = (v) => (typeof v === 'string' ? v : v == null ? '' : String(v));",
  "../route": "const go = (p) => globalThis.__filesAt.went.push(p), place = () => ({ project: null, screen: { kind: 'none' } }), onLeave = () => () => {};",
  "../kit/Toast": "const toast = () => {}, dismissToast = () => {};",
  "../thread/besideStore": "const openBeside = (t, b) => ((globalThis.__filesAt.opened[t] = b), true);",
});
const js = (text) => ts.transpileModule(text, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
const cut = (text, from, to) => {
  const a = text.indexOf(from);
  const z = text.indexOf(to, a);
  assert.ok(a > 0 && z > a, `${from} … ${to}`);
  return text.slice(a, z);
};
const thread = read("thread/Thread.tsx");
const WIRING = js(`${cut(thread, "const nodeFilesAt =", "// On a phone a file opens its Full screen")}\n${cut(thread, "const sidebarPin = () =>", "return (\n            <FileFrame")}`);

/** The Side Panel of `thread` showing `target`, its pieces as `Thread.tsx` writes them; what they did is in `did`. */
function panel(threadId, target, { phone = false, stays = false, machines = [{ id: "nod_mac" }], loaded = true } = {}) {
  const did = { views: [], went: [], kept: [], pins: [] };
  const deps = {
    props: { id: threadId },
    b: () => ({ target }),
    phone: () => phone,
    filesPlaceAt: files.filesPlaceAt,
    markFile: known.markFile,
    pairedMachine: known.pairedMachine,
    machines: { rows: () => machines, loaded: () => loaded },
    go: (p) => did.went.push(p),
    setBesideView: (_t, v) => did.views.push(v),
    mayLeaveBeside: async () => !stays,
    keepForBack: (_t, _r, on) => did.kept.push(on),
    readingNow: () => null,
    routeProject: () => null,
    shownRecord: () => null,
    deliverablePin: () => null,
    deliverablePinState: () => null,
    pinScope: () => null,
    views: () => [],
    filePin: (_v, node, path) => did.pins.find((p) => p.node === node && p.path === path) ?? null,
    toggleFilePin: (_v, f) => did.pins.push(f),
    toggleDeliverablePin: () => {},
  };
  return { did, ...new Function(...Object.keys(deps), `${WIRING}\nreturn { routedOf, expand, openFiles, sidebarPin, toggleSidebarPin };`)(...Object.values(deps)) };
}
const node = (path, on = "nod_mac") => ({ kind: "node", node: on, path, thread: "thr_loose" });

describe("a machine's file goes to Files only by a whole path", () => {
  test("a thread's own path with no folder known: Expanded (and Compare) in place; no Open in Files, no pin", async () => {
    const p = panel("thr_loose", node("chong-prototype/index.html"));
    assert.equal(p.routedOf(node("chong-prototype/index.html")), false);
    await p.expand("fullpage");
    await p.expand("compare");
    assert.deepEqual(p.did.views, ["expanded", "compare"]);
    assert.deepEqual(p.did.went, [], "never sent to Files, which can't read it");
    assert.equal(p.openFiles(), undefined);
    assert.equal(p.sidebarPin(), null);
    p.toggleSidebarPin(true);
    assert.deepEqual(p.did.pins, []);
    assert.equal(known.isKnownFile("nod_mac", "chong-prototype/index.html"), false);
  });

  test("the same path once the thread's folder is known: Files, by the whole path, as a file", async () => {
    const p = panel("thr_site", node("out/index.html"));
    const whole = "/work/site/out/index.html";
    assert.equal(p.routedOf(node("out/index.html")), true);
    await p.expand("fullpage");
    assert.deepEqual(p.did.views, []);
    assert.deepEqual(p.did.went, [{ project: null, screen: { kind: "files", node: "nod_mac", path: whole, view: "expanded" } }]);
    assert.equal(known.isKnownFile("nod_mac", whole), true, "no folder read of it first");
    assert.equal(p.did.kept.length, 1);
    assert.equal(p.did.kept[0]({ kind: "files", path: whole }), true, "Back's place is kept while Files shows it");
    assert.equal(p.did.kept[0]({ kind: "files", path: "out/index.html" }), false);
    p.openFiles()();
    assert.deepEqual(p.did.went.at(-1), { project: null, screen: { kind: "files", node: "nod_mac", path: whole } });
    assert.deepEqual(p.sidebarPin(), { pinned: false });
    p.toggleSidebarPin(true);
    assert.deepEqual(p.did.pins, [{ node: "nod_mac", path: whole, name: "index.html" }]);
    assert.deepEqual(p.sidebarPin(), { pinned: true });
  });

  test("a whole path: Files, as it is written (a % is the name's own); its close steps can keep it", async () => {
    const path = "/srv/a%20b.html";
    const p = panel("thr_loose", node(path));
    await p.expand("compare");
    assert.deepEqual(p.did.went, [{ project: null, screen: { kind: "files", node: "nod_mac", path, view: "compare" } }]);
    assert.equal(known.isKnownFile("nod_mac", path), true);
    const held = panel("thr_loose", node("/srv/b.html"), { stays: true });
    await held.expand("fullpage");
    assert.deepEqual(held.did.went, []);
    const nowhere = panel("thr_loose", node("/srv/c.html", null));
    assert.equal(nowhere.routedOf(node("/srv/c.html", null)), false, "no machine known");
    const phone = panel("thr_loose", node(path), { phone: true });
    await phone.expand("fullpage");
    assert.deepEqual([phone.did.views, phone.did.went], [["expanded"], []], "a phone's is in place");
  });

  test("a file on a thread's cloud sandbox link, by a whole path: in place; no Open in Files, no pin, once the machines have come", async () => {
    const path = "/workspace/out/report.html";
    const file = node(path, "nod_sandboxlink");
    const p = panel("thr_loose", file);
    assert.equal(p.routedOf(file), false);
    await p.expand("fullpage");
    await p.expand("compare");
    assert.deepEqual([p.did.views, p.did.went], [["expanded", "compare"], []], "never sent to Files, where no such machine is");
    assert.equal(p.openFiles(), undefined);
    assert.equal(p.sidebarPin(), null);
    p.toggleSidebarPin(true);
    assert.deepEqual(p.did.pins, []);
    // Before the list of machines has come, one named is taken for a machine: nothing flickers away from a paired one.
    assert.equal(panel("thr_loose", node("/srv/a.html"), { machines: [], loaded: false }).routedOf(node("/srv/a.html")), true);
  });

  test("a file opened with no thread: Files by a whole path alone; a page is known a file, a folder a reply links to is not", async () => {
    went.length = 0;
    await files.openThreadFile(null, "out/index.html", null, { node: "nod_mac" });
    assert.deepEqual(went, [], "a relative path never goes to Files");
    await files.openThreadFile(null, "/srv/out/page.html", null, { node: "nod_mac" });
    assert.deepEqual(went.at(-1), { project: null, screen: { kind: "files", node: "nod_mac", path: "/srv/out/page.html" } });
    assert.equal(known.isKnownFile("nod_mac", "/srv/out/page.html"), true);
    for (const folder of ["src", ".github", "pill.dev"]) {
      await files.openThreadFile("thr_site", folder);
      assert.deepEqual(went.at(-1), { project: null, screen: { kind: "files", node: "nod_mac", path: `/work/site/${folder}` } });
      assert.equal(known.isKnownFile("nod_mac", `/work/site/${folder}`), false, `${folder}: Files reads which it is`);
    }
    await files.openThreadFile("thr_loose", "out/index.html");
    assert.deepEqual(opened.thr_loose, { target: { kind: "node", node: "nod_mac", path: "out/index.html", thread: "thr_loose" } });
  });

  test("a notice's Open in Files: a whole path, one its thread's folder makes whole, never a relative one", () => {
    const src = js(cut(read("asks/NoticeView.tsx"), "const inFilesOf =", "const inbox ="));
    const at = (thread, source) => new Function("loadedOf", "filesPlaceAt", `${src}\nreturn inFilesOf("del_1");`)(() => ({ deliverable: { thread, source } }), files.filesPlaceAt);
    assert.equal(at("thr_loose", { kind: "node", node: "nod_mac", path: "out/index.html" }), null);
    assert.equal(at(undefined, { kind: "node", node: "nod_mac", path: "out/index.html" }), null);
    assert.deepEqual(at("thr_site", { kind: "node", node: "nod_mac", path: "out/index.html" }), { node: "nod_mac", path: "/work/site/out/index.html" });
    assert.deepEqual(at(undefined, { kind: "node", node: "nod_mac", path: "/srv/a%20b.html" }), { node: "nod_mac", path: "/srv/a%20b.html" });
    assert.equal(at("thr_site", { kind: "artifact", attachment: "att_1" }), null);
  });
});

// Review 1 P2-1 and Minor 1 (#67042): the frame's own handler, and `escapeTaken` as `PinFrame.tsx` has it, over stand-ins
// for the page: what is open over the file, and what the key was pressed on.
describe("Escape on a file Expanded in place", () => {
  class El {
    constructor(sel = [], inside = []) {
      this.sel = sel;
      this.inside = inside;
    }
    closest(q) {
      return [this, ...this.inside].find((e) => e.sel.some((s) => q.split(",").some((one) => one.trim().startsWith(s)))) ?? null;
    }
    contains(o) {
      return o === this || !!o?.inside?.includes(this);
    }
  }
  const pin = read("asks/PinFrame.tsx");
  const taken = js(cut(pin, "const OVER =", "export function PinFrame(").replace("export function", "function"));
  const layout = read("thread/ThreadLayout.tsx");
  const frame = layout.indexOf("export function FileFrame(");
  const handler = js(cut(layout.slice(frame), "const onKey =", 'if (typeof document !== "undefined")'));

  const pinned = js(cut(pin, "const onKey =", 'document.addEventListener("keydown", onKey)'));

  /**
   * One Escape: what the frame did (`collapse`, `close` or nothing; `back` for a pinned file, `pin`), and whether it took
   * the key. The page refuses a selector with `:popover-open` in it, as a browser that does not know it does (iPadOS 16).
   */
  function escape({ mode = "expanded", target = new El(), open = [], field = false, pin: overAsk = false } = {}) {
    const did = [];
    const box = new El([".dlp"]);
    const known = (q) => {
      if (q.includes(":popover-open")) throw new SyntaxError(`'${q}' is not a valid selector`);
    };
    const document = { querySelectorAll: (q) => (known(q), open), querySelector: (q) => (known(q), null) };
    const deps = { KEEP_LIVE: ".u-toasts, [data-announcer]", Element: El, document, composing: () => false, m: () => mode, paneOwnsKey: () => true, box, typingIn: () => field, props: { onCollapse: () => did.push("collapse"), onEscape: () => did.push("back") }, close: () => did.push("close") };
    const onKey = new Function(...Object.keys(deps), `${taken}\n${overAsk ? pinned : handler}\nreturn onKey;`)(...Object.values(deps));
    const e = { key: "Escape", defaultPrevented: false, target, preventDefault: () => (e.defaultPrevented = true) };
    onKey(e);
    return { did, taken: e.defaultPrevented };
  }

  test("nothing over it: back to the Side Panel; over the thread's end it closes, beside it the key is no one's", () => {
    assert.deepEqual(escape(), { did: ["collapse"], taken: true });
    assert.deepEqual(escape({ mode: "over" }), { did: ["close"], taken: true });
    assert.deepEqual(escape({ mode: "beside" }), { did: [], taken: false });
  });
  test("a toast, a field, a menu, a confirm, a popover or a dialog keeps its own", () => {
    const none = { did: [], taken: false };
    assert.deepEqual(escape({ target: new El([], [new El([".u-toasts"])]) }), none, "the focus on a toast");
    assert.deepEqual(escape({ field: true }), none, "a field");
    for (const s of ['[role="menu"]', '[role="alertdialog"]', '[data-slot="popover-content"]', "dialog[open]"]) assert.deepEqual(escape({ open: [new El([s])] }), none, `${s} open`);
    assert.deepEqual(escape({ target: new El([], [new El(['[role="menu"]'])]) }), none, "a menu that closed on this very key");
    assert.deepEqual(escape({ open: [new El(['[role="menu"]', "[inert]"])] }), { did: ["collapse"], taken: true }, "what is inert is not over it");
  });
  test("a browser with no `:popover-open` (iPadOS 16): Escape still goes back, over the thread and over an ask, and a popover keeps its own", () => {
    assert.deepEqual(escape(), { did: ["collapse"], taken: true });
    assert.deepEqual(escape({ pin: true }), { did: ["back"], taken: true });
    const popover = [new El(['[data-slot="popover-content"]'])];
    for (const over of [false, true]) assert.deepEqual(escape({ pin: over, open: popover }), { did: [], taken: false });
  });
  test("a menu and a confirm are looked for, and a popover only while it is open", () => {
    const over = /const OVER = '([^\n]*)';/.exec(pin)[1];
    for (const s of ['[role="menu"]', '[role="dialog"][aria-modal="true"]', '[role="alertdialog"]', "dialog[open]", '[data-slot="popover-content"][data-open]']) assert.ok(over.includes(s), s);
    assert.doesNotMatch(over, /:popover-open/);
    assert.match(code(pin), /if \(escapeTaken\(e, box\)\) return;/, "a pinned file asks the same");
  });
});

// The sidebar's hold as `SidebarResize.tsx` has it (#67304 D1): each host says whether its file is Expanded now.
describe("the sidebar held folded by a file Expanded", () => {
  function sidebar(kept) {
    const src = js(`${cut(read("shell/SidebarResize.tsx"), "const [focusHolders,", "/** A focus hold is in force now").replaceAll("export function", "function")}`);
    const signal = (v) => [() => v, (n) => (v = typeof n === "function" ? n(v) : n)];
    return new Function("createSignal", "untrack", "collapsed", `${src}\nreturn { folded, hold: holdSidebarFocus, drop: dropSidebarPeek, peek: setFocusPeek };`)(signal, (f) => f(), () => kept);
  }
  test("folded only while the file is; then as the member kept it, folded or not", () => {
    for (const kept of [false, true]) {
      const s = sidebar(kept);
      let expanded = false;
      const release = s.hold(() => expanded);
      assert.equal(s.folded(), kept, "in the Side Panel: the member's own");
      expanded = true;
      assert.equal(s.folded(), true);
      s.peek(true);
      assert.equal(s.folded(), false, "peeked out");
      s.drop();
      assert.equal(s.folded(), false, "a peek lasts while the file is Expanded");
      expanded = false;
      s.drop();
      assert.equal(s.folded(), kept);
      expanded = true;
      assert.equal(s.folded(), true, "the next time it folds afresh");
      release();
      release();
      assert.equal(s.folded(), kept, "its host gone");
    }
  });
  test("one host going as the next comes: held throughout, let go once with the last", () => {
    const s = sidebar(false);
    const a = s.hold();
    const b = s.hold();
    a();
    assert.equal(s.folded(), true);
    b();
    assert.equal(s.folded(), false);
  });
});

describe("the More menu of a file the hub keeps no deliverable of", () => {
  test("Open in new window only by a deliverable's id; Dim paper never on a web page", () => {
    const surface = read("deliverables/DeliverableSurface.tsx");
    const kept = new RegExp(/const HUB_DELIVERABLE = \/(.*)\/;/.exec(surface)[1]);
    assert.ok(kept.test("del_01MAKTN084PK6G8588TDZRCGWG"));
    for (const id of ["file:nod_01MAKTN084PK6G8588TDZRCGWG:/srv/index.html", "file::out/index.html", "page:pag_01MAKTN084PK6G8588TDZRCGWG", "att:att_01MAKTN084PK6G8588TDZRCGWG", "local:index.html"]) assert.ok(!kept.test(id), id);
    assert.match(surface, /const offersPopoutRow = \(\) => HUB_DELIVERABLE\.test\(props\.deliverable\.id\) && popoutMenu\.offers\(/);
    assert.match(surface, /<Show when=\{offersPopoutRow\(\)\}>\s*<MenuItem class="mi" value="popout"/);
    assert.match(surface, /const offersDim = \(\) => props\.theme === "dark" && adapter\(\)\.kind !== "html";/);
    assert.match(surface, /<Show when=\{offersDim\(\)\}>\s*<MenuCheckboxItem class="mi" value="dim"/);
  });
});

describe("the More menu's rows and what says it has any", () => {
  const SURFACE = readFileSync(resolve(SRC, "deliverables/DeliverableSurface.tsx"), "utf8");
  const GROUPS = ["moreHasKind", "moreHasFile", "moreHasOut"];

  /** The menu as it is written: each group's guards between the rules, each rule's guard, and each predicate's terms. */
  const menuOf = (text) => {
    const file = ts.createSourceFile("DeliverableSurface.tsx", text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
    const consts = new Map();
    const menus = [];
    const named = (n) => n.tagName.getText(file);
    const visit = (n) => {
      if (ts.isVariableDeclaration(n) && GROUPS.concat("offersMore").includes(n.name.getText(file))) consts.set(n.name.getText(file), n.initializer.body);
      if (ts.isJsxElement(n) && named(n.openingElement) === "MenuContent" && n.openingElement.attributes.properties.some((a) => a.name?.getText(file) === "class" && a.initializer?.text === "pop upop dlv-menu")) menus.push(n);
      ts.forEachChild(n, visit);
    };
    visit(file);
    assert.equal(menus.length, 1, "one More menu");
    const bare = (n) => {
      while (ts.isParenthesizedExpression(n) || (ts.isPrefixUnaryExpression(n) && n.operator === ts.SyntaxKind.ExclamationToken && ts.isPrefixUnaryExpression(n.operand))) n = ts.isParenthesizedExpression(n) ? n.expression : n.operand.operand;
      return n;
    };
    const terms = (n) => {
      n = bare(n);
      return ts.isBinaryExpression(n) && n.operatorToken.kind === ts.SyntaxKind.BarBarToken ? [...terms(n.left), ...terms(n.right)] : [n.getText(file).replace(/\s+/g, " ")];
    };
    // What a tag holds, its blank lines and comments aside.
    const held = (n) => n.children.filter((c) => !(ts.isJsxText(c) && !c.text.trim()) && !(ts.isJsxExpression(c) && !c.expression));
    // What a guard draws each time it holds: what stands in it, or what its callback does nothing but return.
    const drawn = (n) => {
      if (ts.isJsxExpression(n) || ts.isParenthesizedExpression(n)) return drawn(n.expression);
      return ts.isArrowFunction(n) && !ts.isBlock(n.body) ? drawn(n.body) : n;
    };
    const groups = [[]];
    const rules = [];
    for (const child of held(menus[0])) {
      const said = child.getText(file).slice(0, 80);
      const tag = ts.isJsxElement(child) ? named(child.openingElement) : "";
      assert.ok(tag === "Show" || tag === "For", `every row in More stands in a Show or a For of its own: ${said}`);
      const attrs = child.openingElement.attributes.properties;
      assert.deepEqual(attrs.map((a) => a.name?.getText(file)), [tag === "Show" ? "when" : "each"], `with its guard and nothing else: ${said}`);
      const guard = attrs[0].initializer.expression;
      const inside = held(child).map(drawn).map((n) => {
        const t = ts.isJsxElement(n) ? named(n.openingElement) : ts.isJsxSelfClosingElement(n) ? named(n) : "";
        // Anything else between the two (a Show, `&&`, `? :`, `??`, a callback with an `if`) may draw no row where one is counted.
        assert.match(t, /^Menu.*(Item|Separator)$/, `a row has one guard, the one that is counted: ${said}`);
        return t;
      });
      assert.equal(inside.length, 1, `one row, or one rule, to a guard: ${said}`);
      if (inside[0] === "MenuSeparator") {
        rules.push(guard.getText(file));
        groups.push([]);
      } else groups.at(-1).push(tag === "For" ? `${guard.getText(file)}.length > 0` : bare(guard).getText(file).replace(/\s+/g, " "));
    }
    return { groups, rules, counted: GROUPS.map((g) => terms(consts.get(g))), offers: consts.get("offersMore").getText(file) };
  };
  const complete = (text) => {
    const { groups, counted } = menuOf(text);
    assert.equal(groups.length, GROUPS.length, "a group for each predicate");
    GROUPS.forEach((name, i) => assert.deepEqual([...groups[i]].sort(), [...counted[i]].sort(), `${name} counts the rows of its group, each by its own guard`));
  };

  test("every row is counted by its group's predicate, and nothing else is", () => {
    complete(SURFACE);
    const { rules, offers } = menuOf(SURFACE);
    assert.deepEqual(rules, ["moreHasKind() && moreHasFile()", "(moreHasKind() || moreHasFile()) && moreHasOut()"], "a rule only between two groups that have rows");
    assert.equal(offers, 'chrome().right.includes("overflow") && (moreHasKind() || moreHasFile() || moreHasOut())');
  });

  test("a row added to the menu alone, or counted with no row, or with no guard, is caught", () => {
    const put = (at, row) => {
      assert.equal(SURFACE.split(at).length, 2, `once: ${at}`);
      return SURFACE.replace(at, () => row);
    };
    const COPY = "<Show when={offersCopyPath()}>";
    const row = (guard) => `<Show when={${guard}}><MenuItem class="mi" value="new">New</MenuItem></Show>`;
    assert.throws(() => complete(put(COPY, `${row("offersNew()")}${COPY}`)), /moreHasOut counts/);
    assert.throws(() => complete(put("    offersCompareRow() ||\n", "")), /moreHasFile counts/);
    assert.throws(() => complete(put("    offersCompareRow() ||\n", "    offersCompareRow() ||\n    offersNew() ||\n")), /moreHasFile counts/);
    assert.throws(() => complete(put(COPY, `<MenuItem class="mi" value="new">New</MenuItem>${COPY}`)), /every row in More stands in/);
    assert.throws(() => complete(put(COPY, `<Show when={offersCopyPath()}>${row("offersNew()")}</Show>${COPY}`)), /one guard, the one that is counted/);
  });

  test("a counted row that may still draw nothing is caught, however that is written", () => {
    /** The menu with what stands in one guard written another way: its count is left as it was. */
    const rewrite = (open, close, to) => {
      const [before, rest, ...more] = SURFACE.split(open);
      assert.ok(rest && !more.length, `once: ${open}`);
      const end = rest.indexOf(close);
      return `${before}${open}${to(rest.slice(0, end).trim())}${rest.slice(end)}`;
    };
    const inShow = (to) => rewrite("<Show when={offersCopyPath()}>", "</Show>", to);
    // The row alone, out of the callback it is written in: `{(a) => ( … )}`.
    const inFor = (to) => rewrite("<For each={sidebarRows()}>", "</For>", (was) => to(/^\{\(a\) => \(([\s\S]*)\)\}$/.exec(was)[1].trim()));

    for (const same of [inShow((row) => row), inShow((row) => `{/* said */}{() => (${row})}`), inFor((row) => `{(a) => ${row}}`)]) complete(same);

    for (const [how, text] of Object.entries({
      "&&": inShow((row) => `{cond() && ${row}}`),
      "||": inShow((row) => `{cond() || ${row}}`),
      "??": inShow((row) => `{other() ?? ${row}}`),
      "? :": inShow((row) => `{cond() ? ${row} : null}`),
      "&& in brackets": inShow((row) => `{(cond() && (${row}))}`),
      "&& in a Show's callback": inShow((row) => `{() => cond() && ${row}}`),
      "&& round a wrapper": inShow((row) => `{cond() && <>${row}</>}`),
      "&& in a wrapper": inShow((row) => `<>{cond() && ${row}}</>`),
      "a Switch": inShow((row) => `<Switch><Match when={cond()}>${row}</Match></Switch>`),
      "&& in a For": inFor((row) => `{(a) => a.value && ${row}}`),
      "? : in a For": inFor((row) => `{(a) => (a.value ? ${row} : null)}`),
      "an early return in a For": inFor((row) => `{(a) => { if (!a.value) return null; return ${row}; }}`),
    })) assert.throws(() => complete(text), /one guard, the one that is counted/, how);
  });
});

describe("Files: what went wrong, said, with Try again", () => {
  test("each trouble in its own words", () => {
    assert.deepEqual(explorer.readerTrouble("/w/a.txt: No such file or directory"), { title: "File not found", text: "It may have been moved or removed.", gone: true });
    assert.equal(explorer.readerTrouble("nod_1 is offline", "Studio").title, "Studio is offline");
    assert.equal(explorer.readerTrouble("offline").title, "You're offline");
    assert.equal(explorer.readerTrouble("the line dropped").title, "Connection dropped");
    assert.equal(explorer.readerTrouble("/w/a.txt: Permission denied", "Studio").title, "No permission to read this");
    assert.equal(explorer.readerTrouble("weird").title, "This file did not load");
    for (const why of ["nod_1 is offline", "offline", "the line dropped", "/w/a: Permission denied", "weird"]) assert.equal(explorer.readerTrouble(why).gone, false, why);
  });
  test("the reader and a deliverable's page draw it, with Retry; the way back is the bar's Close; the reader's file closes through its steps", () => {
    const files = code(read("files/Files.tsx"));
    // #17508 Minor 2: the bar over it has the way back to its folder, on a phone too.
    assert.match(files, /fallback=\{\(why, retry, file\) => <ReaderTrouble why=\{why\} machine=\{nameOfNode\(s\.node\)\} file=\{file\} onRetry=\{retry\} \/>\}/);
    assert.match(files, /onClose=\{closeReader\}/);
    assert.match(files, /closeCheck=\{\(c\) => \(readerCheck = c\)\}/);
    assert.match(files, /void leaveFile\(\)/);
    assert.match(code(read("deliverables/DeliverablePage.tsx")), /fallback=\{\(why, retry, file\) => <ReaderTrouble/);
    assert.match(code(read("files/ReaderTrouble.tsx")), /Try again/);
  });
});

describe("links to files, and the retired words", () => {
  test("a link to a file goes to Files outside a thread too; one that can't be made whole is text", () => {
    const words = code(read("md/Words.tsx"));
    assert.match(words, /const BASE: HtmlOptions = \{[\s\S]*?urlTransform: urlTransform\(true\),/);
    assert.doesNotMatch(words, /if \(!inThread\(root\)\) return;/);
    assert.match(words, /a\.removeAttribute\("href"\)/);
  });
  test("Page and Wiki page are Deliverable and Wiki doc", () => {
    assert.match(read("asks/ReviewBlocks.tsx"), /page: "Deliverable"/);
    assert.match(read("asks/AskCard.tsx"), /page: "Deliverable"/);
    assert.match(read("asks/AskAttached.tsx"), /\|\| "Deliverable";/);
    const composer = read("thread/composerModel.ts");
    assert.match(composer, /page: "Deliverable",\s*wiki: "Wiki doc",/);
    for (const f of ["asks/ReviewBlocks.tsx", "asks/AskCard.tsx", "asks/AskAttached.tsx", "thread/composerModel.ts"]) assert.doesNotMatch(code(read(f)), /"Wiki page"|"Page"/, f);
  });
});

// ------------------------------------------------------------------------- DL-3B-UI: Track 3B-B QA fixes (#16553)

describe("DL-3B-UI #4: the pin is read as the file is here (#16423)", () => {
  const rev = (id, seq, actor, state = "committed") => ({ id, seq, actor, state });
  const PIN = { deliverable: "del_1", revision: "rev_2", is_stale: false, pinned_state: "committed" };
  const before = { head: rev("rev_2", 2, OTHER), revisions: [rev("rev_2", 2, OTHER), rev("rev_1", 1, OTHER)] };
  const saved = { head: rev("rev_4", 4, ME), revisions: [rev("rev_4", 4, ME), rev("rev_3", 3, OTHER, "proposed"), rev("rev_2", 2, OTHER), rev("rev_1", 1, OTHER)] };
  const twice = { head: rev("rev_5", 5, ME), revisions: [rev("rev_5", 5, ME), ...saved.revisions] };

  test("nothing read yet, or the head is the pinned revision: the pin as the hub said", () => {
    assert.deepEqual(pins.livePinOf(PIN, null, ME), { pin: PIN, edits: 0 });
    assert.deepEqual(pins.livePinOf(PIN, before, ME), { pin: PIN, edits: 0 });
    assert.equal(pins.livePinOf(PIN, before, ME).pin, PIN, "the very same object: nothing drawn again");
  });

  test("a save here: stale, moved by the member, at the new head, one edit; a second save, two", () => {
    const one = pins.livePinOf(PIN, saved, ME);
    assert.equal(one.pin.is_stale, true);
    assert.equal(one.pin.head_revision, "rev_4");
    assert.deepEqual(one.pin.moved_by, ME);
    assert.equal(one.pin.pinned_state, "committed");
    assert.equal(one.edits, 1, "a proposal by someone else is no edit of the member's");
    assert.equal(pins.livePinOf(PIN, twice, ME).edits, 2);
  });

  test("Approve turns into Approve with my edits (N) at once, Includes your edits over it, and the answer names the live head", () => {
    const fresh = pins.askPinModel({ pin: pins.livePinOf(PIN, before, ME).pin, me: ME });
    assert.equal(fresh.primary.label, "Approve");
    const live = pins.livePinOf(PIN, saved, ME);
    const m = pins.askPinModel({ pin: live.pin, me: ME, edits: live.edits });
    assert.equal(m.state, "edited");
    assert.equal(m.cue, "Includes your edits");
    assert.equal(m.primary.label, "Approve with my edits (1)");
    const two = pins.livePinOf(PIN, twice, ME);
    assert.equal(pins.askPinModel({ pin: two.pin, me: ME, edits: two.edits }).primary.label, "Approve with my edits (2)");
    assert.deepEqual(pins.carryPlan({ verdict: "yes", lead: { model: m, head: saved.head.id }, draftIds: [] }), { edited_revision: "rev_4", attached_note_ids: [] });
  });

  test("someone else moved it: Compare first, never Approve; a notice says it changed since delivery", () => {
    const moved = { head: rev("rev_4", 4, OTHER), revisions: [rev("rev_4", 4, OTHER), ...before.revisions] };
    const live = pins.livePinOf(PIN, moved, ME);
    assert.equal(live.edits, 0);
    const m = pins.askPinModel({ pin: live.pin, me: ME, pinnedSeq: 2, headSeq: 4, edits: live.edits });
    assert.equal(m.state, "stale");
    assert.equal(m.primary.label, "Compare rev 2 with rev 4");
    const n = pins.noticePinModel({ pin: pins.livePinOf(PIN, saved, null).pin, pinnedSeq: 2, headSeq: 4 });
    assert.equal(n.cue, "The file changed since this was delivered");
    assert.equal(n.compare, "Compare rev 2 with rev 4");
  });

  test("the head the member wrote counts once even when the list read holds only the head", () => {
    assert.equal(pins.livePinOf(PIN, { head: rev("rev_9", 9, ME), revisions: [rev("rev_9", 9, ME)] }, ME).edits, 1);
    // The pinned revision not among those listed: the member's older revisions are not counted (Review 1 Minor 3).
    assert.equal(pins.livePinOf(PIN, { head: rev("rev_9", 9, ME), revisions: [rev("rev_9", 9, ME), rev("rev_8", 8, ME), rev("rev_1", 1, ME)] }, ME).edits, 1);
    assert.equal(pins.livePinOf(PIN, { head: rev("rev_9", 9, OTHER), revisions: [rev("rev_9", 9, OTHER), rev("rev_8", 8, ME)] }, ME).edits, 0);
  });

  // Review 1 P1-1: a proposal is never the head; the hub judges it against the head it was proposed on.
  const THREAD = { kind: "thread", thread: "thr_1" };
  const PROPOSAL = { deliverable: "del_1", revision: "rev_2", head_revision: "rev_1", is_stale: false, pinned_state: "proposed" };
  const proposed = { head: rev("rev_1", 1, OTHER), revisions: [rev("rev_2", 2, THREAD, "proposed"), rev("rev_1", 1, OTHER)] };

  test("a fresh proposal pin stays fresh: Approve, no cue, and Approve carries no other revision", () => {
    const live = pins.livePinOf(PROPOSAL, proposed, ME);
    assert.equal(live.pin, PROPOSAL, "the pin as the hub said, the very same object");
    assert.equal(live.edits, 0);
    const m = pins.askPinModel({ pin: live.pin, me: ME, pinnedSeq: 2, headSeq: 1, edits: live.edits });
    assert.equal(m.state, "fresh");
    assert.equal(m.cue, "");
    assert.equal(m.primary.label, "Approve");
    assert.equal(pins.carryPlan({ verdict: "yes", lead: { model: m, head: "rev_1" }, draftIds: [] }), null, "never the base head");
    assert.equal(pins.noticePinModel({ pin: pins.livePinOf(PROPOSAL, proposed, null).pin, pinnedSeq: 2, headSeq: 1 }).cue, "", "a notice: no false cue");
  });

  test("a proposal pin once the head moves past it: stale, Compare first", () => {
    const moved = { head: rev("rev_3", 3, OTHER), revisions: [rev("rev_3", 3, OTHER), ...proposed.revisions] };
    const live = pins.livePinOf(PROPOSAL, moved, ME);
    assert.equal(live.pin.is_stale, true);
    assert.equal(live.pin.head_revision, "rev_3");
    assert.equal(live.pin.pinned_state, "proposed");
    const m = pins.askPinModel({ pin: live.pin, me: ME, pinnedSeq: 2, headSeq: 3, edits: live.edits });
    assert.equal(m.state, "stale");
    assert.equal(m.primary.label, "Compare rev 2 with rev 3");
  });

  test("a pin the hub already says the member moved keeps its count when the pins are read again: (2), never (1)", () => {
    const hubStale = { ...PIN, is_stale: true, moved_by: ME, head_revision: "rev_5" };
    const live = pins.livePinOf(hubStale, twice, ME);
    assert.equal(live.pin, hubStale, "as the hub said");
    assert.equal(live.edits, 2);
    assert.equal(pins.askPinModel({ pin: live.pin, me: ME, edits: live.edits }).primary.label, "Approve with my edits (2)");
    // And before the hub caught up (its head still rev_2), the same (2) from the surface's own read.
    assert.equal(pins.askPinModel({ pin: pins.livePinOf(PIN, twice, ME).pin, me: ME, edits: pins.livePinOf(PIN, twice, ME).edits }).primary.label, "Approve with my edits (2)");
  });

  test("AskPin and Notice Focus read the live pin, and read the pins again when the head moves", () => {
    const ask = code(read("asks/AskPin.tsx"));
    assert.match(ask, /const live = livePinOf\(p, loaded\(\)\.get\(p\.deliverable\), me\(\)\);/);
    assert.match(ask, /askPinModel\(\{ pin: live\.pin, me: me\(\),[^}]*headSeq: seqOf\(p, live\.pin\.head_revision\), edits: live\.edits/);
    // A pin made again (V2 over V1) shows at once (#36396 A3), and one landed while open: `pins_rev` and the count, or
    // the ask's own revision on a row with no count (an older hub's). Also on Try again (#38128).
    assert.match(ask, /const pinsKey = createMemo\(\(\) => pinsKeyOf\(props\.pinnedCount, props\.pinsRev, props\.askRev\)\);/);
    assert.match(code(read("asks/askWarm.ts")), /pinsKeyOf = [^\n]*count === undefined \? `row\|\$\{askRev \?\? ""\}` : `\$\{pinsRev \?\? 0\}\|\$\{count\}`/);
    assert.match(ask, /\(\) => \[props\.ask, link\(\), again\(\), pinsKey\(\), retried\(\)\] as const,/);
    assert.match(ask, /if \(moved\) setAgain\(\(n\) => n \+ 1\);/);
    const notice = code(read("asks/NoticeView.tsx"));
    assert.match(notice, /const live = \(p: DeliverablePinRecord\) => livePinOf\(p, loadedOf\(p\.deliverable\), null\)\.pin;/);
    assert.match(notice, /const modelOf = \(p: DeliverablePinRecord\) => \{\s*const l = live\(p\);[\s\S]*?return noticePinModel\(\{ pin: l\b/);
    // The notice's row revision and a file said changed elsewhere read the pins again (#36396 A3); a pin landed while open (`pins_rev`, the count) and Try again too (#38128).
    assert.match(notice, /\(\) => \[notice\(\), link\(\), again\(\), rev\(\), changed\(\), pinsKey\(\), retried\(\)\] as const,/);
    assert.match(notice, /onLoaded=\{\(l\) => onLoaded\(id, l\)\}/);
    assert.match(notice, /if \(moved\) setAgain\(\(n\) => n \+ 1\);/);
    // Compare compares the pinned revision with the head as it is here, in the ask as in Notice Focus (Review 1 Minor 2).
    assert.match(ask, /head=\{livePinOf\(p\(\), loaded\(\)\.get\(id\), me\(\)\)\.pin\.head_revision \?\? null\}/);
    // A pinned committed revision is before the head; a pinned proposal is after its base (DL-2C follow-up R6).
    // Outside Compare the revision picked in `Rev N ▾` / `View Rev N` (#36396 A3), else the pinned one.
    assert.match(ask, /rev=\{props\.open === "compare" \? compareAfter\(\) : \(props\.picked \?\? props\.pin\.revision \?\? null\)\}/);
    assert.match(ask, /const compareAfter = \(\) => \(proposed\(\) \? \(props\.pin\.revision \?\? null\) : \(props\.head \?\? props\.pin\.head_revision \?\? null\)\);/);
  });
});

describe("DL-3B-UI #3: one surface beside the thread and Expanded (#16411, 2.2, 2.3)", () => {
  test("the app mounts the one shared surface; the thread and Expanded each draw its slot, never a surface of their own", () => {
    const app = code(read("App.tsx"));
    assert.match(app, /const SharedSurfaceHost = host\(\(\) => import\("\.\/deliverables\/sharedSurface"\), "SharedSurfaceHost"\);/);
    assert.match(app, /<SharedSurfaceHost \/>/);
    const thread = code(read("thread/Thread.tsx"));
    assert.match(thread, /<FileFrame[\s\S]*?<SharedSurface\s[\s\S]*?placement=\{surfacePlacement\(\)\}[\s\S]*?<\/FileFrame>/);
    assert.doesNotMatch(thread, /<DeliverableView\s/, "the thread draws no surface of its own");
    const page = code(read("deliverables/DeliverablePage.tsx"));
    assert.match(page, /<SharedSurface\s/);
    assert.doesNotMatch(page, /<DeliverableView\s/);
  });

  test("Panel to Expanded runs no close steps for a deliverable or a page; Files (its own reader) still does", () => {
    const thread = code(read("thread/Thread.tsx"));
    const expand = thread.slice(thread.indexOf("const expand = async"), thread.indexOf("const surfacePlacement ="));
    const toPage = expand.indexOf('if (t.kind === "deliverable") go(');
    const leave = expand.indexOf("if (!(await mayLeaveBeside(props.id))) return;");
    assert.ok(toPage > 0 && leave > toPage, "the close steps only on the way to Files, after the deliverable's and page's own address");
    assert.ok(expand.indexOf("else if (at) {") > toPage && expand.indexOf("else if (at) {") < leave);
    // Expanded in place goes back to the panel as it is (#59658), and at its own address it is the same mount too; only
    // a move in place that ran the close steps (Compare) mounts it again.
    assert.match(thread, /const backToPanel = \(\) => \(b\(\)\.view === "expanded" && !phone\(\) \? \(\) => setBesideView\(props\.id, undefined\) : undefined\);/);
    // Its Close closes it, however it is shown; the steps walk the thread's files in the place this one has.
    assert.match(thread, /onClose=\{\(\) => closeBeside\(props\.id\)\}\s*siblings=\{besideFiles\(\)\}/);
    // Escape from Expanded in place is that same way back; from Compare it runs the close steps first.
    assert.match(thread, /onCollapse=\{collapse\}/);
    assert.match(thread, /if \(back\) return back\(\);\s*if \(await mayLeaveBeside\(props\.id\)\) toPanel\(\);/);
    assert.match(code(read("deliverables/sharedSurface.tsx")), /closeKeeps=\{p\(\)\.closeKeeps\}\s*nameHint=\{p\(\)\.nameHint\}[\s\S]*besideLabel=\{p\(\)\.besideLabel\}[\s\S]*siblings=\{p\(\)\.siblings\}/, "each handed on by the shared surface");
    assert.match(thread, /if \(inPlace\) movedInPlace\(from, p\);/);
    assert.match(thread, /if \(placementCloses\(from, to\)\) remountSurface\(\);/);
    assert.match(code(read("deliverables/DeliverablePage.tsx")), /if \(!t\) return;[\s\S]*?void openBeside\(t, \{ target: file, rev: props\.rev \?\? null \}\)/, "its revision said once, or Back to latest there would do nothing");
  });

  test("the shared surface: kept by its file, moved with its state, handed on, and let go only when no host holds it", () => {
    const s = code(read("deliverables/sharedSurface.tsx"));
    // Kept by which file (and a remount), not by its host: the memo follows the file (`follow`, N9b follow-up), which
    // gives back its `keyOf` key.
    assert.match(s, /function follow\([\s\S]*?\): string \| null \{\s*const k = c \? keyOf\(c\) : null;[\s\S]*?return k;\s*\}/, "follow gives back the file's own key");
    assert.match(s, /const k = follow\(c\);\s*return c \? `\$\{k\}#\$\{mount\(\)\}` : null;/, "kept by which file (and a remount), not by its host");
    assert.match(s, /move\.call\(to, box, null\)/, "moveBefore where the browser has it");
    assert.match(s, /el\.scrollTop = top;/, "scroll offsets put back");
    assert.match(s, /c\.props\(\)\.closeCheck\?\.\(check\)/, "the close steps handed to the host that holds it");
    assert.match(s, /c\.props\(\)\.onLoaded\?\.\(l\.value\)/, "a host that takes it already read is told what it shows");
    assert.match(s, /letGo = setTimeout\(\(\) => \{[\s\S]*?if \(untrack\(claims\)\.length === 0\) \{\s*setCurrent\(null\);/);
    // Review 1 P1-2: a host that closed its file lets it go at once, never parked with a target it can no longer read.
    // Track 3B-B Review 1 Minor 4: and its parked offsets with it.
    // Closed: the ghost collapses onto this file's own card (#41670; the N9b follow-up keeps the card per file) and the
    // card is let go first, then parked and let go as before; the file's phase (`onPhase`, #46950) forgotten with what
    // it read.
    assert.match(s, /if \(frozen\.held === false \|\| !frozen\.target\) \{\s*const shut = frozen\.target \? targetKey\(frozen\.target\) : followed\?\.key \?\? null;\s*const o = opener;\s*opener = null;\s*collapseGhost\(surfaceRect\(\), shrinkTarget\(o && o\.key === shut \? o\.ref\.deref\(\) : null\)\);\s*toPark\(\);\s*parkedAt = null;\s*followed = null;\s*setCurrent\(null\);\s*loaded = null;\s*phaseState = null;\s*parkedScrolls = null;\s*return;/);
    // Review 1 Minor 1: parked at the surface's own size (its slot and box are display: contents, 0 by 0).
    assert.match(s, /const r = box\?\.firstElementChild\?\.getBoundingClientRect\(\);/);
    const thread = code(read("thread/Thread.tsx"));
    assert.match(thread, /const b = \(\): Beside => \(was = beside\(\) \?\? was\)!;/, "never a read of a file that is gone");
    assert.match(thread, /held=\{!!beside\(\)\}/);
    // Review 1 P2-1: Close from Expanded runs the close steps (unsaved Office edits saved), then goes back.
    // A pop-out (Wave N3) has no Back out of itself: no close step there.
    assert.match(code(read("deliverables/DeliverablePage.tsx")), /onClose=\{pop \? undefined : close\}/);
    const css = read("deliverables/sharedSurface.css");
    assert.match(css, /\.dlv-host-slot,\.dlv-shared\{display:contents\}/);
    assert.match(css, /\.dlv-park\{[^}]*visibility:hidden/);
  });
});

describe("DL-3B-UI #1, #2, #5: the boxes that drew nothing", () => {
  test("#1 a notice's file is one line in the words' column, never a card drawn in the list (#16390; owner, 16 Dec 2026)", () => {
    const css = read("design/asks-focus.css");
    // The line stands inside the row's words (`.akno-w`), so it can never be auto-placed in the narrow tap column.
    assert.match(css, /\.bd \.akno-w\{position:relative;grid-area:body;[^}]*min-width:0\}/);
    assert.match(css, /\.bd \.akno-w>\.akno-att\{display:inline-flex;[^}]*justify-self:start;[^}]*max-width:min\(100%,480px\);[^}]*background:var\(--u-control-g\);/);
    assert.ok(underHover(css, ".bd .akno>.ar:hover .akno-att", "background:color-mix(in srgb,var(--u-text) 6%,var(--u-control-g))"), "lifted under a hover");
    assert.match(css, /\.bd \.akno-att>\.akno-att-n\{[^}]*text-overflow:ellipsis;white-space:nowrap;/, "a long name is cut, never wrapped over the row");
    assert.doesNotMatch(css, /\.akn-card|\.dlc-crop/, "no file card in the Inbox's list");
    assert.doesNotMatch(code(read("asks/NeedsYou.tsx")), /<NoticeCard|dlc-crop/);
  });
  test("#2 a file Expanded from Files is one row the height of the pane, never a page's bar row (#16455)", () => {
    const files = code(read("files/Files.tsx"));
    // The reader beside the list is the one Expanded (#59658): the page's class turns, never a second reader.
    assert.match(files, /<section class=\{whole\(\) \? "fx-page dlv-page" : "u-page fx-page"\} data-layout="full">/);
    assert.equal((files.match(/reader\(s, false\)/g) ?? []).length, 1, "one desktop reader");
    assert.match(files, /if \(fileView\(\) === "expanded" && !phone\(\)\) return showFileAs\(null\);\s*if \(!\(await readerLeaves\(\)\)\) return;/, "Escape: the same mount back beside the list; from Compare, by the close steps");
    assert.match(files, /const closeReader = \(\) => \(phone\(\) \? closePhoneFile\(\) : closeFile\(\)\);/, "Close: the file closed, however it is shown");
    // A move that ran the close steps, Back from Compare among them, mounts the file again (#14990 P2-N1); no other does.
    assert.match(files, /if \(placementCloses\(from, p\)\) setReaderMount\(\(n\) => n \+ 1\);/);
    assert.match(files, /when=\{readerAs\(s\) \? `\$\{readerAs\(s\)!\.key\}#\$\{readerMount\(\)\}` : null\}\s*keyed/);
    assert.equal((files.match(/setReaderMount\(/g) ?? []).length, 1);
    assert.doesNotMatch(files, /class="u-page fx-page dlv-page"/);
    assert.match(read("design/files-explorer.css"), /\.u-page\.fx-page\.dlv-page,\s*\.fx-page\.dlv-page \{[^}]*grid-template-rows: minmax\(0, 1fr\);[^}]*height: 100%;/);
  });
  test("#5 a data grid's sort buttons are a control's height, 44px under a finger (#16505)", () => {
    const css = read("deliverables/adapters/adapters.css");
    assert.match(css, /\.dla-grid-head\{[^}]*box-sizing:content-box;height:var\(--u-tap\);/);
    assert.doesNotMatch(css, /\.dla-grid-head\{[^}]*height:32px/);
  });
});

// ---------------------------------------------------- DL-3B Track 3B-B P2-2: the stale approval across tabs (#29370)

describe("P2-2: a yes is checked against the hub's pins before it goes (#29370)", () => {
  const rev = (id, seq, actor, state = "committed") => ({ id, seq, actor, state });
  const PIN = { deliverable: "del_1", revision: "rev_2", is_stale: false, pinned_state: "committed" };
  // Tab A read the file at rev 3 (its own save); Tab B since saved rev 4, and the hub's pins say so first.
  const tabA = { head: rev("rev_3", 3, ME), revisions: [rev("rev_3", 3, ME), rev("rev_2", 2, OTHER), rev("rev_1", 1, OTHER)] };
  const before = { head: rev("rev_2", 2, OTHER), revisions: [rev("rev_2", 2, OTHER), rev("rev_1", 1, OTHER)] };

  test("livePinOf never lays the hub's newer head back to the older one read here", () => {
    const hubMine = { ...PIN, is_stale: true, moved_by: ME, head_revision: "rev_4" };
    const live = pins.livePinOf(hubMine, tabA, ME);
    assert.equal(live.pin, hubMine, "the hub's word, the very same object");
    assert.equal(live.pin.head_revision, "rev_4", "never rev_3");
    assert.equal(live.edits, 1);
    // Read here before any save: still at least the member's one edit the hub says moved it.
    assert.equal(pins.livePinOf(hubMine, before, ME).edits, 1);
    assert.equal(pins.askPinModel({ pin: live.pin, me: ME, edits: live.edits }).primary.label, "Approve with my edits (1)");
    // Someone else's rev 4: stale, theirs, Compare first; no edit of the member's is made up.
    const hubOther = { ...PIN, is_stale: true, moved_by: OTHER, head_revision: "rev_4" };
    const other = pins.livePinOf(hubOther, before, ME);
    assert.equal(other.pin, hubOther);
    assert.deepEqual(other.pin.moved_by, OTHER);
    assert.equal(other.edits, 0);
    assert.equal(pins.askPinModel({ pin: other.pin, me: ME, pinnedSeq: 2, edits: other.edits }).primary.does, "compare");
    // The hub's head listed here but older than the head read here: the newer one read here wins, as before.
    const hubOlder = { ...PIN, is_stale: true, moved_by: OTHER, head_revision: "rev_2" };
    assert.equal(pins.livePinOf(hubOlder, tabA, ME).pin.head_revision, "rev_3");
    // The hub's head listed here and newer than the head read here (the list read after the head): the hub's.
    const listedNewer = { head: rev("rev_3", 3, ME), revisions: [rev("rev_4", 4, OTHER), ...tabA.revisions] };
    assert.equal(pins.livePinOf(hubOther, listedNewer, ME).pin, hubOther);
  });

  const fresh = pins.askPinModel({ pin: { is_stale: false }, me: ME });
  const edited = (n) => pins.askPinModel({ pin: { is_stale: true, moved_by: ME, pinned_state: "committed" }, me: ME, edits: n });
  const staleBy = (compared) => pins.askPinModel({ pin: { is_stale: true, moved_by: OTHER, pinned_state: "committed" }, me: ME, pinnedSeq: 3, headSeq: 4, compared });

  test("nothing moved since this tab drew it: the yes goes", () => {
    assert.equal(pins.approvalCheck({ shown: new Map([["del_1", "rev_2"]]), fresh: [{ deliverable: "del_1", head: "rev_2" }], lead: { deliverable: "del_1", model: fresh } }), null);
    assert.equal(pins.approvalCheck({ shown: new Map([["del_1", "rev_3"]]), fresh: [{ deliverable: "del_1", head: "rev_3" }], lead: { deliverable: "del_1", model: edited(1) } }), null, "the member's own edit, the one shown");
    assert.equal(pins.approvalCheck({ shown: new Map([["del_1", "rev_4"]]), fresh: [{ deliverable: "del_1", head: "rev_4" }], lead: { deliverable: "del_1", model: staleBy(true) } }), null, "compared at this head: Approve rev 4 goes");
    assert.equal(pins.approvalCheck({ shown: new Map(), fresh: [], lead: null }), null);
  });

  test("the member saved in another tab: held, the answers redrawn (Approve with my edits), no Compare forced", () => {
    assert.deepEqual(pins.approvalCheck({ shown: new Map([["del_1", "rev_3"]]), fresh: [{ deliverable: "del_1", head: "rev_4" }], lead: { deliverable: "del_1", model: edited(2) } }), { deliverable: "del_1", compare: false });
    // A fresh pin shown as fresh, now the member's edit from the other tab.
    assert.deepEqual(pins.approvalCheck({ shown: new Map([["del_1", "rev_2"]]), fresh: [{ deliverable: "del_1", head: "rev_4" }], lead: { deliverable: "del_1", model: edited(1) } }), { deliverable: "del_1", compare: false });
    // Any pinned file that moved holds the yes, not only the lead.
    assert.deepEqual(
      pins.approvalCheck({ shown: new Map([["del_1", "rev_2"], ["del_2", "rev_7"]]), fresh: [{ deliverable: "del_1", head: "rev_2" }, { deliverable: "del_2", head: "rev_8" }], lead: { deliverable: "del_1", model: fresh } }),
      { deliverable: "del_2", compare: false },
    );
  });

  test("someone else moved it: held, and Compare is the step; a head past the one compared is compared again", () => {
    assert.deepEqual(pins.approvalCheck({ shown: new Map([["del_1", "rev_3"]]), fresh: [{ deliverable: "del_1", head: "rev_4" }], lead: { deliverable: "del_1", model: staleBy(false) } }), { deliverable: "del_1", compare: true });
    // Compared at rev 4 (`<ask>|<deliverable>|<head>`), then rev 5 lands: not compared at rev 5, so Compare again.
    const compared = new Set(["ask_1|del_1|rev_4"]);
    const at = (head) => pins.askPinModel({ pin: { is_stale: true, moved_by: OTHER, pinned_state: "committed" }, me: ME, pinnedSeq: 3, headSeq: Number(head.slice(4)), compared: compared.has(`ask_1|del_1|${head}`) });
    assert.equal(at("rev_4").primary.label, "Approve rev 4");
    assert.equal(at("rev_5").primary.label, "Compare rev 3 with rev 5");
    assert.deepEqual(pins.approvalCheck({ shown: new Map([["del_1", "rev_4"]]), fresh: [{ deliverable: "del_1", head: "rev_5" }], lead: { deliverable: "del_1", model: at("rev_5") } }), { deliverable: "del_1", compare: true });
  });

  test("AskPin: a yes reads the pins again first; held, it sends nothing and answers nothing", () => {
    const pin = code(read("asks/AskPin.tsx"));
    // Compared is keyed by the head compared, read and written alike.
    assert.match(pin, /const comparedKey = \(ask: string, deliverable: string, head: string \| null \| undefined\) => `\$\{ask\}\|\$\{deliverable\}\|\$\{head \?\? ""\}`;/);
    assert.match(pin, /compared: seen\(\)\.has\(comparedKey\(props\.ask, p\.deliverable, live\.pin\.head_revision\)\)/);
    assert.match(pin, /const k = comparedKey\(props\.ask, p\.deliverable, livePinOf\(p, loaded\(\)\.get\(p\.deliverable\), me\(\)\)\.pin\.head_revision\);/);
    assert.doesNotMatch(pin, /`\$\{props\.ask\}\|\$\{p\.deliverable\}`/, "never a key with no head");
    // The check: what this tab showed, read before the hub is asked; the newest read wins; then held or let go.
    const check = pin.slice(pin.indexOf("const confirmYes = async"), pin.indexOf("const carry = async"));
    assert.ok(check.indexOf("const shown = new Map(pins().map((p) => [p.deliverable, headOf(p)] as const));") < check.indexOf("await readPins({ ask: props.ask })"), "shown before the read");
    assert.match(check, /const asked = \+\+pinsAsked;/, "an older read in flight never lands over it");
    // The newest read: it also settles the block's own read it took the place of (#38128).
    assert.match(check, /if \(asked === pinsAsked\) \{\s*takePins\(fresh\);\s*setReading\(false\);\s*\}/);
    assert.match(check, /const hold = approvalCheck\(\{ shown, fresh: fresh\.map\(\(p\) => \(\{ deliverable: p\.deliverable, head: headOf\(p\) \}\)\), lead: /);
    assert.match(check, /if \(hold\.compare && p\) compare\(p\);\s*else toast\(\{ text: "The file changed since it loaded\. Review the latest revision, then approve\.", tone: "neutral", icon: "i-warn" \}\);\s*return false;/);
    // In carry: before any reply, review or answer; a yes only.
    const carry = pin.slice(pin.indexOf("const carry = async"), pin.indexOf("createEffect(", pin.indexOf("const carry = async")));
    const gate = carry.indexOf('if (verdict === "yes" && pins().length > 0 && !(await confirmYes())) return false;');
    assert.ok(gate > 0 && gate < carry.indexOf("takeBatchReplies(") && gate < carry.indexOf('"deliverable.answer_review"'), "held before anything is sent");
    // The revision approved is the head as it is here, the hub's newer one included.
    assert.match(carry, /head: livePinOf\(l\.pin, loaded\(\)\.get\(l\.pin\.deliverable\), me\(\)\)\.pin\.head_revision \?\? loaded\(\)\.get\(l\.pin\.deliverable\)\?\.head\?\.id/);
    // Back to the tab: the pins read again at once, and the listeners let go with the pin.
    assert.match(pin, /document\.addEventListener\("visibilitychange", refresh\);\s*window\.addEventListener\("focus", refresh\);\s*return \(\) => \{\s*document\.removeEventListener\("visibilitychange", refresh\);\s*window\.removeEventListener\("focus", refresh\);/);
    assert.match(pin, /if \(document\.visibilityState !== "visible" \|\| Date\.now\(\) - refreshedAt < REFRESH_GAP_MS\) return;\s*refreshedAt = Date\.now\(\);\s*setAgain\(\(n\) => n \+ 1\);/);
  });

  test("Review 1 P2-A: a check that cannot reach the hub holds the yes (fails closed) and says so", () => {
    const pin = code(read("asks/AskPin.tsx"));
    const check = pin.slice(pin.indexOf("const confirmYes = async"), pin.indexOf("const carry = async"));
    assert.match(check, /\} catch \{\s*toast\(\{ text: "Couldn't check the file is up to date\. Try again\.", tone: "neutral", icon: "i-warn" \}\);\s*return false;\s*\}/);
    assert.doesNotMatch(check, /catch \{\s*return true;/, "never queued offline to approve whatever head the hub has once back");
  });

  test("Review 1 Minor 1, 2: a read again that fails keeps the last pinned state; a tab switch reads once", () => {
    const pin = code(read("asks/AskPin.tsx"));
    // Only before any read of this ask succeeded is a failure a failure (the ask's own bar then shows): a read again
    // that fails keeps the files read, and so the pinned state, which follows what the block shows (#38128).
    assert.match(pin, /readFor = ask;\s*takePins\(r\.deliverables \?\? \[\]\);/);
    assert.match(pin, /if \(readFor !== ask\) setFailed\(true\);/);
    assert.match(pin, /\(\) => pinsHoldAnswers\(shown\(\), props\.pinnedCount\),\s*\(any\) => \{\s*props\.onPinned\?\.\(any\);/);
    assert.doesNotMatch(pin, /props\.onPinned\?\.\(false\);/);
    // Visible and focused together: one read, at most one a second.
    assert.match(pin, /const REFRESH_GAP_MS = 1000;/);
    assert.match(pin, /let refreshedAt = 0;/);
  });
});
