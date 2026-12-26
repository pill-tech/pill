// Finder interop in the desktop app (Wave N4, `files/desktopNative.ts`): which window offers it, the paths the shell
// takes, what is staged and how, and the drag out itself (a mouse's press that moves 6px; the click after it
// swallowed; a finger, a pen, another button or a modifier never; a file staged only once a drag starts (never for a
// click), one stage at a time, its read capped, reused for 30s,
// "Preparing file…" only while a started drag waits for it, no drag once the button is let go). The wiring that needs
// a page is read from its source: every control is the desktop app's alone, Open in default app sits where the spec
// says, and the drag handles are no stop for the keyboard.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (f) => readFileSync(resolve(SRC, f), "utf8");
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "").replace(/\{\/\*[\s\S]*?\*\/\}/g, "");
const tick = () => new Promise((r) => setTimeout(r, 0));

globalThis.__dn = { toasts: [] };
const N = await load("files/desktopNative");

const fakeApi = (over = {}) => {
  const calls = [];
  const api = {
    calls,
    revealPath: async (p) => (calls.push(["reveal", p]), over.reveal?.(p)),
    openDefault: async (p) => (calls.push(["open", p]), over.open?.(p)),
    stageDragFile: async (req) => {
      calls.push(["stage", req]);
      if (over.stage) return over.stage(req);
      return { path: `/tmp/pill-drag-stage-501/${"a".repeat(32)}/${req.filename}`, filename: req.filename, bytes: 5 };
    },
    startNativeDrag: async (paths) => (calls.push(["drag", paths]), over.drag?.(paths)),
  };
  return api;
};

test("only a window with the shell's four file methods offers Finder interop; a test page stands one in only under __PILL_TEST__", () => {
  assert.equal(N.desktopFiles({}), null, "a browser, the PWA, a phone");
  assert.equal(N.desktopFiles({ __PILL_DESKTOP__: { notifyShow() {} } }), null, "an older shell");
  assert.equal(N.desktopFiles({ __PILL_DESKTOP__: { revealPath() {}, openDefault() {}, stageDragFile() {} } }), null, "three of four");
  const api = fakeApi();
  assert.equal(N.desktopFiles({ __PILL_DESKTOP__: api }), api);
  assert.equal(N.desktopFilesAvailable({ __PILL_DESKTOP__: api }), true);
  assert.equal(N.desktopFiles({ __pillDesktopFiles: api }), null, "never without __PILL_TEST__");
  assert.equal(N.desktopFiles({ __pillDesktopFiles: api, __PILL_TEST__: "yes" }), null, "true itself, nothing like it");
  assert.equal(N.desktopFiles({ __pillDesktopFiles: api, __PILL_TEST__: true }), api);
});

test("a pop-out window (Wave N3) offers no Finder interop: the shell grants files_native to main alone", () => {
  const api = fakeApi();
  const at = (search) => ({ __PILL_DESKTOP__: api, location: { search } });
  assert.equal(N.desktopFiles(at("?popout=1")), null, "a pop-out");
  assert.equal(N.desktopFiles(at("?mode=paper&popout=1")), null, "a pop-out with more in its address");
  assert.equal(N.desktopFilesAvailable(at("?popout=1")), false, "no Reveal, Open with or drag-out drawn");
  assert.equal(N.desktopFiles({ __pillDesktopFiles: api, __PILL_TEST__: true, location: { search: "?popout=1" } }), null, "nor a test page's stand-in");
  assert.equal(N.desktopFiles(at("")), api, "main");
  assert.equal(N.desktopFiles(at("?popout=0")), api, "not a pop-out");
  assert.equal(N.desktopFiles(at("?launch=pill%3A%2F%2Ft%2Fthr_1")), api, "main opened again for a tapped notification");
});

test("this computer is the app's own answer; a test page may name its node only under __PILL_TEST__", () => {
  const yes = () => true, no = () => false;
  assert.equal(N.localNodeOr(() => "nod_a", yes, {})(), true);
  assert.equal(N.localNodeOr(() => "nod_a", no, {})(), false);
  assert.equal(N.localNodeOr(() => "", yes, {})(), false, "no machine named");
  const api = { ...fakeApi(), localNode: "nod_a" };
  assert.equal(N.localNodeOr(() => "nod_a", no, { __pillDesktopFiles: api })(), false, "never without __PILL_TEST__");
  assert.equal(N.localNodeOr(() => "nod_a", no, { __pillDesktopFiles: api, __PILL_TEST__: true })(), true);
  assert.equal(N.localNodeOr(() => "nod_b", no, { __pillDesktopFiles: api, __PILL_TEST__: true })(), false, "another machine");
});

test("the shell takes an absolute path on this computer, never a thread's relative path, a kept file or an address", () => {
  for (const p of ["/Users/me/a.pdf", "~/Desktop/a.pdf", "C:\\Users\\me\\a.txt", "D:/x.txt"]) assert.equal(N.isLocalAbsolutePath(p), true, p);
  for (const p of ["", "notes/plan.md", "att_01M9Y3W4XRCD27B70BFGGBC8JT", "~", "~me/a", "file:///etc/passwd", "/a\u0000b", "/a\nb", null, undefined, 3, `/${"a".repeat(5000)}`]) {
    assert.equal(N.isLocalAbsolutePath(p), false, String(p));
  }
});

test("the shell's refusals in the app's words", () => {
  assert.equal(N.nativeSaid(new Error("that path does not exist")), "Not found");
  assert.equal(N.nativeSaid("that is not a regular file"), "Not a file");
  assert.equal(N.nativeSaid("not allowed"), "No permission");
  assert.equal(N.nativeSaid("the file is too large to drag"), "Too large to drag");
  assert.equal(N.nativeSaid("something odd"), "Try again");
  assert.equal(N.nativeSaid(new Error("that file is a program")), "Cannot open program", "retrying never helps a program (Review 1 M1)");
});

test("a staged file comes from the hub's own stream address, or bytes held here; never another address", async () => {
  const t = "ab".repeat(32);
  assert.equal(N.isStageStreamUrl(`http://127.0.0.1:7420/files/stream/${t}`), true);
  for (const bad of [`https://127.0.0.1:7420/files/stream/${t}`, `http://localhost:7420/files/stream/${t}`, `http://127.0.0.1:7420/files/stream/${t}?x`, `http://u@127.0.0.1:7420/files/stream/${t}`, `http://127.0.0.1:7420/files/upload/${t}`, `http://127.0.0.1/files/stream/${t}`, "https://pill.tail/files/stream/" + t, "blob:http://127.0.0.1:7420/x", 7]) {
    assert.equal(N.isStageStreamUrl(bad), false, String(bad));
  }
  const blob = new Blob(["hello"]);
  const held = (u) => (u === "blob:held" ? blob : null);
  assert.deepEqual(N.stageFromAddress({ url: `http://127.0.0.1:7420/files/stream/${t}`, local: false }, held), { stream_url: `http://127.0.0.1:7420/files/stream/${t}` });
  assert.equal(N.stageFromAddress({ url: "https://elsewhere.example/x", local: false }, held), null);
  assert.deepEqual(N.stageFromAddress({ url: "blob:held", local: true }, held), { blob });
  assert.equal(N.stageFromAddress({ url: "local:range-1", local: true, stream: true }, held), null, "a range read holds nothing to stage");
  assert.equal(N.stageFromAddress(null, held), null);

  assert.deepEqual(await N.stageRequest("a.txt", { stream_url: "http://127.0.0.1:7420/files/stream/" + t }), { filename: "a.txt", stream_url: "http://127.0.0.1:7420/files/stream/" + t });
  assert.deepEqual(await N.stageRequest("a.txt", { blob }), { filename: "a.txt", bytes_b64: "aGVsbG8=" });
  await assert.rejects(N.stageRequest("big.bin", { blob: { size: N.STAGE_B64_MOST + 1 } }), /too large/);
  await assert.rejects(N.stageRequest("x", null), /nothing to stage/);
});

test("a file staged is reused for 30 seconds; a failure is never kept", async () => {
  N.resetStaged();
  const api = fakeApi();
  let reads = 0;
  const src = { kind: "stage", key: "att:1", name: "a.pdf", from: async () => (reads++, { stream_url: "http://127.0.0.1:7420/files/stream/" + "a".repeat(64) }) };
  const a = await N.stageCached(api, src, 1_000);
  const b = await N.stageCached(api, src, 20_000);
  assert.equal(a, b);
  assert.equal(reads, 1, "one read for both");
  await N.stageCached(api, src, 1_000 + N.STAGE_CACHE_MS + 1);
  assert.equal(reads, 2, "read again once 30s passed");
  let fail = true;
  const flaky = { kind: "stage", key: "att:2", name: "b.pdf", from: async () => (fail ? null : { stream_url: "http://127.0.0.1:7420/files/stream/" + "b".repeat(64) }) };
  await assert.rejects(N.stageCached(api, flaky, 0));
  await tick();
  fail = false;
  assert.ok((await N.stageCached(api, flaky, 1)).path.endsWith("/b.pdf"), "asked again after a failure");
});

test("one stage at a time: a new one stops the one on its way, whose read is capped and whose answer is never used", async () => {
  N.resetStaged();
  const api = fakeApi();
  const reads = [];
  let release;
  const slow = { kind: "stage", key: "node:a", name: "big.mov", from: (r) => (reads.push(r), new Promise((ok) => (release = () => ok({ stream_url: "http://127.0.0.1:7420/files/stream/" + "a".repeat(64) })))) };
  const quick = { kind: "stage", key: "node:b", name: "small.txt", from: async (r) => (reads.push(r), { stream_url: "http://127.0.0.1:7420/files/stream/" + "b".repeat(64) }) };
  const first = N.stageCached(api, slow, 0);
  assert.equal(N.stagingNow(), "node:a");
  assert.equal(reads[0].most, N.STAGE_B64_MOST, "a read over the line is held to the cap");
  assert.equal(reads[0].stopped(), false);
  const second = N.stageCached(api, quick, 0);
  assert.equal(reads[0].stopped(), true, "the one on its way is told to stop");
  assert.equal(N.stagingNow(), "node:b");
  release();
  await assert.rejects(first, /superseded/);
  assert.ok((await second).path.endsWith("/small.txt"));
  assert.equal(api.calls.filter((c) => c[0] === "stage").length, 1, "the stopped one never reaches the shell");
  await tick();
  assert.equal(N.stagingNow(), null);
  const again = N.stageCached(api, slow, 1);
  assert.equal(reads.length, 3, "a superseded stage is never kept: asked again");
  release();
  await again;
});

/** A window stand-in: its listeners, and a press's moves, release and click sent to them. */
function fakeWindow() {
  const on = new Map();
  return {
    on,
    addEventListener(type, fn) {
      if (!on.has(type)) on.set(type, new Set());
      on.get(type).add(fn);
    },
    removeEventListener(type, fn) {
      on.get(type)?.delete(fn);
    },
    fire(type, ev = {}) {
      const e = { pointerType: "mouse", buttons: 1, clientX: 0, clientY: 0, prevented: false, stopped: false, preventDefault() { this.prevented = true; }, stopPropagation() { this.stopped = true; }, ...ev };
      for (const fn of [...(on.get(type) ?? [])]) fn(e);
      return e;
    },
    count() {
      let n = 0;
      for (const s of on.values()) n += s.size;
      return n;
    },
  };
}
const press = (o = {}) => ({ pointerType: "mouse", button: 0, clientX: 100, clientY: 100, ...o });

test("a mouse press that moves 6px hands the file to the system's drag and swallows the click; one that moves less is a click", async () => {
  N.resetStaged();
  const w = fakeWindow();
  const api = fakeApi();
  const staging = [];
  const c = N.createDragOut({ api, target: w, now: () => 0, onStaging: (k) => staging.push(k) });
  const local = { kind: "local", path: "/Users/me/a.pdf", name: "a.pdf" };

  // A small move and a release: a click, never a drag, every listener let go.
  c.down(press(), local);
  w.fire("pointermove", { clientX: 103, clientY: 103 });
  w.fire("pointerup");
  await tick();
  assert.equal(api.calls.length, 0);
  assert.equal(w.count(), 0, "nothing left listening");
  assert.equal(w.fire("click").prevented, false, "the click goes through");

  // 6px: a drag of the file where it is, copy only, and the click after it swallowed once.
  c.down(press(), local);
  const moved = w.fire("pointermove", { clientX: 106, clientY: 100 });
  assert.equal(moved.prevented, true, "the page's own selection never starts");
  await tick();
  await tick();
  assert.deepEqual(api.calls, [["drag", ["/Users/me/a.pdf"]]]);
  // The system's drag ends with a mouse-up it gives back (files_native.rs): the click that would make is swallowed.
  w.fire("pointerup");
  const swallowed = w.fire("click");
  assert.equal(swallowed.prevented && swallowed.stopped, true, "the trailing click is swallowed");
  // The next press disarms it at once: that press's click is the member's.
  w.fire("pointerdown");
  assert.equal(w.fire("click").prevented, false, "never past the next press");
  assert.deepEqual(staging.filter(Boolean), [], "a local file never stages");
  c.dispose();
  assert.equal(w.count(), 0);
});

test("a finger, a pen, another button or a modifier never drags out; nor does a press with nothing to drag", async () => {
  const w = fakeWindow();
  const api = fakeApi();
  const c = N.createDragOut({ api, target: w, now: () => 0, onStaging: () => {} });
  const local = { kind: "local", path: "/Users/me/a.pdf" };
  for (const ev of [press({ pointerType: "touch" }), press({ pointerType: "pen" }), press({ button: 2 }), press({ button: 1 }), press({ metaKey: true }), press({ ctrlKey: true }), press({ altKey: true }), press({ shiftKey: true })]) {
    c.down(ev, local);
    assert.equal(w.count(), 0, JSON.stringify(ev));
  }
  c.down(press(), null);
  assert.equal(w.count(), 0, "nothing to drag");
  // A move with the button no longer down ends it.
  c.down(press(), local);
  w.fire("pointermove", { clientX: 200, clientY: 200, buttons: 0 });
  await tick();
  assert.equal(api.calls.length, 0);
  assert.equal(w.count(), 0);
});

test("a file not on this computer stages only once a drag starts, never for a click; 'Preparing file…' while it waits; let go first, no drag", async () => {
  N.resetStaged();
  const w = fakeWindow();
  let finish;
  const api = fakeApi({ stage: (req) => new Promise((r) => (finish = () => r({ path: "/tmp/s/" + req.filename, filename: req.filename, bytes: 1 }))) });
  const staging = [];
  const fails = [];
  const c = N.createDragOut({ api, target: w, now: () => 0, onStaging: (k) => staging.push(k), onFail: (n, why) => fails.push([n, why]) });
  const src = { kind: "stage", key: "att:9", name: "deck.pptx", from: async () => ({ stream_url: "http://127.0.0.1:7420/files/stream/" + "c".repeat(64) }) };

  // A click (a press let go where it was) opens the file and reads nothing for a drag (Review 1 P1-1).
  c.down(press(), src);
  w.fire("pointerup");
  await tick();
  assert.equal(api.calls.length, 0, "a click stages nothing");
  // A press that moves 6px is a drag: staged from then on.
  c.down(press(), src);
  await tick();
  assert.equal(api.calls.length, 0, "nothing staged on the press itself");
  w.fire("pointermove", { clientX: 120, clientY: 100 });
  await tick();
  await tick();
  assert.equal(api.calls[0]?.[0], "stage", "staged once the drag started");
  assert.deepEqual(staging, ["att:9"], "Preparing file…");
  finish();
  await tick();
  await tick();
  assert.deepEqual(api.calls.at(-1), ["drag", ["/tmp/s/deck.pptx"]]);
  assert.equal(staging.at(-1), null, "no longer preparing");
  assert.equal(fails.length, 0);

  // Let go before it was ready: no drag, nothing said, and the click that release makes is swallowed (it was a drag).
  N.resetStaged();
  const before = api.calls.length;
  c.down(press(), { ...src, key: "att:10" });
  w.fire("pointermove", { clientX: 120, clientY: 100 });
  await tick();
  await tick();
  w.fire("pointerup");
  assert.equal(w.fire("click").prevented, true, "the release's click never opens the file");
  finish();
  await tick();
  await tick();
  assert.equal(api.calls.slice(before).filter((x) => x[0] === "drag").length, 0, "no drag after the release");
  assert.equal(staging.at(-1), null);

  // A press that takes the place of one still staging: the first never starts a drag (Review 1 M4).
  N.resetStaged();
  const mark = api.calls.length;
  c.down(press(), { ...src, key: "att:11" });
  w.fire("pointermove", { clientX: 120, clientY: 100 });
  await tick();
  await tick();
  c.down(press(), { kind: "local", path: "/Users/me/other.pdf" });
  finish();
  await tick();
  await tick();
  assert.equal(api.calls.slice(mark).filter((x) => x[0] === "drag").length, 0, "the superseded press never drags");
  // The button let go while staging, heard only as a move: over too.
  c.down(press(), { ...src, key: "att:12" });
  w.fire("pointermove", { clientX: 120, clientY: 100 });
  w.fire("pointermove", { clientX: 130, clientY: 100, buttons: 0 });
  finish();
  await tick();
  await tick();
  assert.equal(api.calls.slice(mark).filter((x) => x[0] === "drag").length, 0, "a release heard only as a move never drags");
  c.dispose();
});

test("a drag the shell refuses is said in the app's words, never silent", async () => {
  N.resetStaged();
  const w = fakeWindow();
  const api = fakeApi({ drag: () => Promise.reject(new Error("that path does not exist")) });
  const fails = [];
  const c = N.createDragOut({ api, target: w, now: () => 0, onStaging: () => {}, onFail: (n, why) => fails.push([n, why]) });
  c.down(press(), { kind: "local", path: "/Users/me/gone.pdf", name: "gone.pdf" });
  w.fire("pointermove", { clientX: 130, clientY: 100 });
  await tick();
  await tick();
  await tick();
  assert.deepEqual(fails, [["gone.pdf", "Not found"]]);
  c.dispose();
});

test("open in default app and show in Finder go to the shell only for an absolute path, and say what went wrong", async () => {
  const api = fakeApi({ open: (p) => (p.endsWith(".sh") ? Promise.reject(new Error("that file is a program")) : undefined) });
  globalThis.__PILL_TEST__ = true;
  globalThis.__pillDesktopFiles = api;
  try {
    assert.equal(await N.openDefaultLocalFile("/Users/me/a.pdf"), null);
    assert.equal(await N.openDefaultLocalFile("notes/plan.md"), "Not found", "never a relative path");
    assert.equal(await N.openDefaultLocalFile("/Users/me/run.sh"), "Cannot open program");
    assert.equal(await N.revealLocalFile("/Users/me"), null);
    assert.deepEqual(api.calls, [["open", "/Users/me/a.pdf"], ["open", "/Users/me/run.sh"], ["reveal", "/Users/me"]]);
  } finally {
    delete globalThis.__pillDesktopFiles;
    delete globalThis.__PILL_TEST__;
  }
  assert.equal(await N.openDefaultLocalFile("/Users/me/a.pdf"), "Try again", "no shell: nothing asked");
});

test("Files: Open in default app is a local regular file's alone, between Download and Show in…; rows drag out on the desktop", () => {
  const files = code(read("files/Files.tsx"));
  assert.match(files, /const openable = \(e: Entry\) => nativeFiles && e\.kind === "file" && thisComputer\(\);/);
  assert.match(files, /useReveal\(\{ node: nodeId, machine, answer: \(\) => volumes\.answer\(\), online: up, local: thisComputer \}\)/);
  const acts = files.slice(files.indexOf("const rowActs = (e: Entry) =>"), files.indexOf("const rowItems = (e: Entry)"));
  const dl = acts.indexOf("<Show when={savable(e)}>");
  const op = acts.indexOf("<Show when={openable(e)}>");
  const rv = acts.indexOf("<Show when={showable(e)}>");
  assert.ok(dl >= 0 && op > dl && rv > op, "Download, Open in default app, Show in…");
  assert.match(acts, /aria-label=\{`Open \$\{e\.name\} in default app`\}/);
  assert.match(acts, /<Ic i="i-open-app" class="u-ic" \/>/);
  // Its own glyph, an app window launching (never the external-contact person-and-arrow of `i-out`).
  assert.match(readFileSync(resolve(SRC, "design/sprite.svg"), "utf8"), /<symbol id="i-open-app" viewBox="0 0 24 24">/);
  assert.match(files, /\.\.\.\(openable\(e\) \? \[\{ value: "open-default", label: "Open in default app", icon: "i-open-app" \}\] : \[\]\),\s*\.\.\.\(showable\(e\)/);
  assert.match(files, /if \(v === "open-default" && openable\(e\)\) return void openDefaultRow\(e\);/);
  assert.match(files, /if \(!rowDrag\.available \|\| e\.kind !== "file"\) return null;/, "a regular file only, in the desktop app");
  assert.match(files, /onPointerDown=\{\(ev\) => rowDrag\.down\(ev, rowDragOut\(e\(\)\)\)\}/);
});

test("the reader: Open in default app right after Show in…, a grip before the name that is no keyboard stop, never a release", () => {
  const surface = code(read("deliverables/DeliverableSurface.tsx"));
  const view = code(read("deliverables/DeliverableView.tsx"));
  const dl = surface.indexOf('<MenuItem class="mi" value="download">');
  const rv = surface.indexOf('<MenuItem class="mi" value="reveal">');
  const od = surface.indexOf('<MenuItem class="mi" value="open-default">');
  assert.ok(dl > 0 && rv > dl && od > rv, "Download, Show in…, Open in default app");
  assert.ok(!surface.slice(rv + 1, od).includes("<MenuItem"), "nothing between Show in… and Open in default app");
  assert.match(surface, /else if \(value === "open-default"\) props\.onOpenDefault\?\.\(\);/);
  const grip = surface.slice(surface.indexOf('class="dlv-drag-handle"') - 200, surface.indexOf('class="dlv-title"'));
  assert.match(grip, /fileDrag\.available && props\.dragOut && !release\(\)/);
  assert.match(grip, /aria-hidden="true"/);
  assert.match(grip, /ref=\{\(el\) => fileDrag\.bind\(el, \(\) => props\.dragOut\)\}/, "bound by ref: the surface reads no pointer of its own");
  assert.ok(!surface.includes("onPointerDown"), "one gesture system in the surface (deliverables-touch.test.mjs)");
  assert.doesNotMatch(grip, /tabindex|<button/, "no keyboard stop");
  assert.match(grip, /<Ic i="i-grip" \/>/);
  assert.ok(surface.indexOf('class="dlv-drag-handle"') < surface.indexOf('<h2 class="dlv-title" dir="auto" title={props.deliverable.name}'), "before the name");
  // The host: a deliverable whose source is on a machine counts too; a release never drags; a revision behind the
  // head is never the local file.
  assert.match(view, /return target\(\)\.kind === "deliverable" && src\?\.kind === "node" && src\.node && !isRelease\(\)/);
  assert.match(view, /if \(!nativeFiles \|\| isRelease\(\)\) return null;/);
  assert.match(view, /if \(src && local\(\) && localIsShown\(\)\) return \{ kind: "local", path: src\.path, name: r\.name \};/);
  assert.match(view, /onOpenDefault=\{onOpenDefault\(\)\}/);
  assert.match(view, /dragOut=\{dragOut\(\)\}/);
});

test("a thread's card and its file chips drag out on the desktop alone; the click still opens them", () => {
  const card = code(read("thread/DeliverableCard.tsx"));
  assert.match(card, /<Show when=\{drag\.available && !release\(\) && !!dragOut\(\)\}>\s*<span\s+class="dlc-drag-handle"\s+aria-hidden="true"/);
  assert.match(card, /if \(\(d\.source\?\.kind === "provider" && !head\) \|\| !stagesForDrag\(\)\) return null;/, "never a provider's document with no revision (M10)");
  assert.ok(card.indexOf('class="dlc-drag-handle"') > card.indexOf('<header class="dlc-head">'), "in the head");
  const sent = code(read("attach/Sent.tsx"));
  for (const chip of ["function SentFileChip(", "function SentNodeFileChip("]) {
    const body = sent.slice(sent.indexOf(chip), sent.indexOf("\n}\n", sent.indexOf(chip)));
    assert.match(body, /const drag = useNativeFileDrag\(\);/, chip);
    assert.match(body, /onPointerDown=\{\(ev\) => drag\.down\(ev, src\(\)\)\}/, chip);
    assert.match(body, /onClick=\{\(\) => open/, chip);
  }
  assert.match(sent, /dragOut=\{drag\.available \? \{ drag, src: \(\) => keptDragOut\(/);
  const chip = code(read("attach/EntityChip.tsx"));
  assert.match(chip, /onPointerDown=\{\(e\) => props\.dragOut\?\.drag\.down\(e, props\.dragOut\.src\(\)\)\}/);
});

test("the sheet: loaded before the one that takes focus rings off, grips gone under a finger, no focus ring of its own", () => {
  const main = read("main.tsx");
  const at = main.indexOf('import "./design/files-native.css";');
  assert.ok(at > 0 && at < main.indexOf('import "./design/no-focus-outline.css";'));
  const css = read("design/files-native.css").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.doesNotMatch(css, /outline|:focus|box-shadow/);
  assert.match(css, /@media \(any-hover: none\), \(pointer: coarse\) \{\s*\.dlv-drag-handle,\s*\.dlc-drag-handle \{\s*display: none;/);
  assert.match(css, /@media \(prefers-reduced-motion: reduce\)/);
});

test("a stage reads over the line no more than its cap, only on a line the shell can fetch from, and a message's words hold no drag", () => {
  const bridge = code(read("deliverables/hubBridge.ts"));
  // An explicit most holds a download too (fileAddressOf, nodeFileAddress, keptFileAddress): never a whole file for nothing.
  assert.equal((bridge.match(/opts\.most !== undefined \? \{ most: opts\.most \} : disposition === "attachment" \? \{\} :/g) ?? []).length, 2);
  assert.match(bridge, /const most = opts\.most !== undefined \? opts\.most : disposition === "attachment" \? undefined :/);
  assert.equal((bridge.match(/if \(!opts\.noProbe\) \{\s*const probed = await probedStream\(target, disposition\);/g) ?? []).length, 3, "all three minters skip probedStream when opts.noProbe is set (Review 2 P2-R1)");
  assert.match(bridge, /export function stagesForDrag\(route: RouteInfo = status\(\) as RouteInfo, page: string \| null = pageOrigin\(\)\): boolean \{\s*const origin = streamOrigin\(route, page\);\s*if \(origin === null\) return true;\s*return \/\^http:\\\/\\\/127\\\.0\\\.0\\\.1:\\d\+\$\/\.test\(origin\) && \(!page \|\| origin === page\);/);
  // Every staged drag out is gated so, and reads with the stage's cap, stop and noProbe.
  for (const [file, re] of [
    ["files/Files.tsx", /if \(!stagesForDrag\(\)\) return null;[\s\S]*?mintedStage\(\(r\) => nodeFileAddress\(node, path, null, \{ most: r\.most, stopped: r\.stopped, noProbe: true \}, "attachment"\)\)/],
    ["deliverables/DeliverableView.tsx", /if \(!stagesForDrag\(\)\) return null;[\s\S]*?mintedStage\(\(read\) => mint\(rev, "attachment", \{ stopped: read\.stopped \}, read\.most\)\)/],
    ["thread/DeliverableCard.tsx", /!stagesForDrag\(\)\) return null;\s*return \{ kind: "stage"[^\n]*fileAddressOf\(d, head, "attachment", \{ most: r\.most, stopped: r\.stopped, noProbe: true \}\)/],
    ["attach/Sent.tsx", /drag\.available && stagesForDrag\(\)\s*\? \{ kind: "stage"[^\n]*keptFileAddress\(id, thread \?\? null, name, \{ most: r\.most, stopped: r\.stopped, noProbe: true \}, "attachment"\)/],
  ]) assert.match(code(read(file)), re, file);
  assert.match(code(read("deliverables/DeliverableView.tsx")), /const read = most !== undefined \? \{ \.\.\.opts, most, noProbe: true \} : untrack\(isCard\) \? \{ \.\.\.opts, card: true \} : opts;/);
  // A page drags once its words are here, by a name with an ending (M9).
  assert.match(code(read("deliverables/DeliverableView.tsx")), /if \(t\.kind === "page" && !pageBlob\) return null;/);
  // A message's words: only a file's own piece holds a drag and asks which machine this is (Review 1 P2-4).
  const sent = code(read("attach/Sent.tsx"));
  const piece = sent.slice(sent.indexOf("function SentPiece("), sent.indexOf("\n}\n", sent.indexOf("function SentPiece(")));
  assert.doesNotMatch(piece, /useNativeFileDrag|useThisComputer|useLocalMachine/);
  assert.match(sent, /const useLocalMachine = \(node: \(\) => string\): \(\(\) => boolean\) => \(desktopFilesAvailable\(\) \? localNodeOr\(node, useThisComputer\(node\)\) : \(\) => false\);/);
});

test("P2-R1: loopback origin matches pageOrigin, and a LAN line with a tailnet route stages over the line without probing", async () => {
  const t = "cd".repeat(32);
  assert.equal(N.isStageStreamUrl(`http://127.0.0.1:7420/files/stream/${t}`, "http://127.0.0.1:7420"), true);
  assert.equal(N.isStageStreamUrl(`http://127.0.0.1:9999/files/stream/${t}`, "http://127.0.0.1:7420"), false, "another loopback port is refused");
  // Load hubBridge's streamOrigin + stagesForDrag directly against a LAN route + tailnet route.
  const hb = await load("deliverables/hubBridge", {
    "../sync": "const lineTakesBytes = () => false, link = () => 1, mayCrossRelay = () => true, read = async () => ({}), send = () => ({ answer: Promise.reject(new Error('no line')) }), status = () => ({}), the = () => ({});",
    "../attach/transfer": "const uploadFile = () => Promise.reject(new Error('no upload')); class ReadStopped extends Error {}",
    "../files/threadFile": "const readKept = async () => ({ blob: new Blob(['kept']) }), readWholeBlob = async () => ({ blob: new Blob(['node']) });",
    "../md/imageRef": "const SVG_MOST = 4 << 20;",
  });
  const lanWithTailnet = {
    activeRouteKind: "lan",
    activeRouteId: "lan1",
    routes: [
      { id: "lan1", kind: "lan", url: "ws://192.168.1.10:7420/ws", state: "connected" },
      { id: "ts1", kind: "tailscale", url: "wss://home.ts.net/ws", state: "ready" },
    ],
  };
  assert.equal(hb.streamOrigin(lanWithTailnet, "http://127.0.0.1:7420"), null, "LAN line on non-route page has null streamOrigin");
  assert.equal(hb.stagesForDrag(lanWithTailnet, "http://127.0.0.1:7420"), true, "LAN + tailnet offers capped over-the-line drag staging");
  const otherLoopback = { directHttpOrigin: "http://127.0.0.1:9999" };
  assert.equal(hb.stagesForDrag(otherLoopback, "http://127.0.0.1:7420"), false, "mismatched loopback port does not offer drag staging");
  const sameLoopback = { directHttpOrigin: "http://127.0.0.1:7420" };
  assert.equal(hb.stagesForDrag(sameLoopback, "http://127.0.0.1:7420"), true, "matching pageOrigin offers loopback drag staging");
});

test("M-a & M-c: superseding drops the doomed cache entry at once, and startNativeDrag restarts the swallow cap", async () => {
  // M-a: drag A -> B -> A before A's first promise settles must start a fresh A instead of reusing the doomed A.
  N.resetStaged();
  const api = fakeApi();
  let releaseA1;
  let callsA = 0;
  const srcA = {
    kind: "stage",
    key: "node:a-ma",
    name: "a.txt",
    from: () => {
      callsA++;
      if (callsA === 1) return new Promise((ok) => (releaseA1 = () => ok({ stream_url: "http://127.0.0.1:7420/files/stream/" + "a".repeat(64) })));
      return Promise.resolve({ stream_url: "http://127.0.0.1:7420/files/stream/" + "a".repeat(64) });
    },
  };
  const srcB = {
    kind: "stage",
    key: "node:b-ma",
    name: "b.txt",
    from: async () => ({ stream_url: "http://127.0.0.1:7420/files/stream/" + "b".repeat(64) }),
  };
  const a1 = N.stageCached(api, srcA, 0);
  const b1 = N.stageCached(api, srcB, 1);
  // Immediately drag A again BEFORE releaseA1 settles!
  const a2 = N.stageCached(api, srcA, 2);
  assert.equal(callsA, 2, "M-a: superseded A was dropped from staged immediately so the new drag starts fresh");
  releaseA1();
  await assert.rejects(a1, /superseded/);
  await assert.rejects(b1, /superseded/);
  assert.ok((await a2).path.endsWith("/a.txt"));

  // M-c: slow stage + startNativeDrag restarts the 15s swallow cap so a click after drag stays swallowed.
  const win = fakeWindow();
  const timers = [];
  let nextId = 1;
  const cleared = new Set();
  const c = N.createDragOut({
    api: fakeApi(),
    target: win,
    now: () => 0,
    onStaging: () => {},
    setTimer: (fn, ms) => {
      const id = nextId++;
      timers.push({ id, fn, ms });
      return id;
    },
    clearTimer: (id) => cleared.add(id),
  });
  c.down({ pointerType: "mouse", button: 0, clientX: 0, clientY: 0 }, { kind: "local", path: "/Users/me/a.pdf" });
  win.fire("pointermove", { pointerType: "mouse", buttons: 1, clientX: 12, clientY: 0 });
  const initialMost = timers.find((x) => x.ms === 15_000);
  assert.ok(initialMost, "initial 15s cap armed on threshold");
  await tick();
  await tick();
  assert.ok(cleared.has(initialMost.id), "M-c: initial 15s cap cleared when startNativeDrag resolved");
  assert.equal(timers.filter((x) => x.ms === 15_000 && !cleared.has(x.id)).length, 1, "M-c: fresh 15s cap armed after startNativeDrag resolved");
  c.dispose();
});

