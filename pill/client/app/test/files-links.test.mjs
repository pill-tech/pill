// What a reply says about files and thinking, with no page: a link to a file kept as the app's own fragment (never
// dropped, never followed), words written as code that are a path, a harness's private-use directive read and never
// shown, and a thought's Markdown drawn instead of its asterisks.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const L = await load("files/fileLinks");
const I = await load("md/inlineText");

test("a link to a file is the app's own fragment; a web or mail link stays; a script never", () => {
  for (const u of ["lamp.svg", "./out/lamp.svg", "/Users/a/.pill/node/threads/thr_1/wave-lab.html", "~/notes/plan.md", "file:///tmp/a.pdf", "C:\\work\\a.txt"]) assert.equal(L.isFileHref(u), true, u);
  for (const u of ["https://pill.dev", "mailto:a@b.c", "#top", "//cdn.example/x.js", "javascript:alert(1)", "data:text/html,x", ""]) assert.equal(L.isFileHref(u), false, u);
  assert.equal(L.fileHref("file:///tmp/a%20b.pdf"), `${L.FILE_HASH}${encodeURIComponent("/tmp/a b.pdf")}`);
  assert.equal(L.pathOfHref("file:///tmp/a%20b.pdf"), "/tmp/a b.pdf");
  // `[index.html](index.html)`, as an agent links the page it just wrote: the file under its thread's own folder.
  assert.equal(L.isFileHref("index.html"), true);
  assert.deepEqual(L.parseFileHash(L.fileHref("index.html")), { path: "index.html", node: null });
  assert.equal(L.absoluteIn("/Users/a/Library/Application Support/dev.pill.app/threads/thr_1", "index.html"), "/Users/a/Library/Application Support/dev.pill.app/threads/thr_1/index.html");
  assert.equal(L.kindOf("index.html"), "html");
});

test("an ending every object inherits (`foo.constructor`, `foo.__proto__`) is no table's own: read as words, never drawn", () => {
  for (const name of ["foo.constructor", "foo.__proto__", "/tmp/a.png/foo.constructor"]) assert.equal(L.kindOf(name), "text", name);
  for (const key of ["constructor", "__proto__", "toString"]) for (const table of [L.PICTURE, L.MEDIA, L.HEIF]) assert.equal(L.entryOf(table, key), undefined, key);
  assert.equal(L.entryOf(L.PICTURE, "png"), "image/png");
  assert.equal(L.kindOf("a.png"), "picture");
  assert.equal(L.kindOf("a.mp4"), "video");
});

test("a file on a node the hub linked (`pill-file://<node>/<path>`) is the app's own fragment, its node kept; a stray one never", () => {
  const NODE = "nod_01M97EWDP5QCEZDEZM20FGYDE3";
  // A scheme to `isFileHref` still: pictures (`imageRef.ts`) never read one.
  assert.equal(L.isFileHref(`pill-file://${NODE}/a.txt`), false);
  const good = {
    [`pill-file://${NODE}//Film/Lamp/Shot%20list.txt`]: { path: "/Film/Lamp/Shot list.txt", node: NODE },
    [`pill-file://${NODE}/src%2Fa.ts`]: { path: "src/a.ts", node: NODE },
    "pill-file:////src/app.ts": { path: "/src/app.ts", node: null },
    "pill-file:///dir/a%281%29.md": { path: "dir/a(1).md", node: null },
  };
  for (const [u, want] of Object.entries(good)) {
    assert.equal(L.isPillFileHref(u), true, u);
    const href = L.fileHref(u);
    assert.ok(href.startsWith(`${L.FILE_HASH}//`), href);
    assert.deepEqual(L.parseFileHash(href), want, u);
  }
  for (const u of ["pill-file://evil.example/x.txt", `pill-file://${NODE}/`, `pill-file://${NODE}/%E0%A4%A`, `pill-file://${NODE}/a%0Ab`, `pill-file://${NODE}/a%09b`, `pill-file://${NODE}/a%7Fb`, `pill-file://${NODE}/a%1Bb`, "pill-file://", "pill-ref://thread/x"]) assert.equal(L.isPillFileHref(u), false, u);
  // A path's own fragment reads as it did, with no node: its escaped `/` never makes it read as one on a node.
  for (const [u, path] of [["/tmp/a b.pdf", "/tmp/a b.pdf"], ["file:///tmp/a%20b.pdf", "/tmp/a b.pdf"], ["out/lamp.svg", "out/lamp.svg"], ["file:////x", "//x"]]) {
    assert.ok(!L.fileHref(u).startsWith(`${L.FILE_HASH}//`), u);
    assert.deepEqual(L.parseFileHash(L.fileHref(u)), { path, node: null }, u);
  }
  for (const h of ["#pill-ref:thread/x", `${L.FILE_HASH}//evil/x.txt`, `${L.FILE_HASH}//${NODE}/`, `${L.FILE_HASH}%E0%A4%A`, L.FILE_HASH]) assert.equal(L.parseFileHash(h), null, h);
});

test("words written as code are a path only when they read as one", () => {
  for (const t of ["lamp.svg", "out/lamp.svg", "/abs/wave-lab.html", "~/plan.md", "../README.md", "gateway.yaml"]) assert.equal(L.looksLikePath(t), true, t);
  for (const t of ["npm test", "1.2.3", "x", "trusted_proxies", "a b.txt", "x".repeat(301) + ".md"]) assert.equal(L.looksLikePath(t), false, t);
});

test("a file's kind is told by its name", () => {
  assert.equal(L.kindOf("/a/lamp.svg"), "picture");
  assert.equal(L.kindOf("shot.PNG"), "picture");
  assert.equal(L.kindOf("notes.pdf"), "pdf");
  assert.equal(L.kindOf("cut.mov"), "video");
  assert.equal(L.kindOf("wave-lab.html"), "html");
  assert.equal(L.kindOf("README.md"), "text");
  // A phone's photo is no text and no picture a browser draws: never read as words.
  for (const p of ["/var/lib/pill-hub/uploads/67/6797/ylKUUm5D_IMG_0454.heic", "IMG_0455.HEIC", "burst.heif", "scan.tiff"]) assert.equal(L.kindOf(p), "binary", p);
  assert.equal(L.kindOf("IMG_0454-preview.jpg"), "picture");
  assert.equal(L.nameOf("/a/b/c.txt"), "c.txt");
});

test("a harness's directive is read out of a reply, and its private-use marks never stay in the words", () => {
  const path = "/Users/a/.pill/node/threads/thr_01M92RVHEB5CJ87Y4WYNX9S9JW/wave-lab.html";
  const parts = L.directives(`Here it is:\n\n\uE200visualize\uE202{"path":"${path}"}\uE201\n\nPlay with the phase.`);
  assert.deepEqual(parts, [{ text: "Here it is:\n\n" }, { directive: { kind: "visualize", path, wide: false } }, { text: "\n\nPlay with the phase." }]);
  // Wide.
  assert.deepEqual(L.directives(`\uE200visualize\uE202{"path":"/a.html","mode":"wide"}\uE201`), [{ directive: { kind: "visualize", path: "/a.html", wide: true } }]);
  // Malformed JSON: a directive with no path (drawn as nothing), never its characters.
  assert.deepEqual(L.directives(`a\uE200visualize\uE202{"path":\uE201b`), [{ text: "a" }, { directive: { kind: "visualize", path: null, wide: false } }, { text: "b" }]);
  // Cut short, or still streaming: nothing of it shows.
  for (const t of [`before \uE200visualize\uE202{"path":"/a.ht`, `before \uE200visu`, `stray \uE201 and \uE202 marks`]) {
    const shown = L.directives(t).filter((p) => "text" in p).map((p) => p.text).join("");
    assert.doesNotMatch(shown, /[\uE200-\uE202]/, JSON.stringify(t));
    assert.doesNotMatch(shown, /visu/, JSON.stringify(t));
  }
  // Plain words pass through untouched.
  assert.deepEqual(L.directives("no directive here"), [{ text: "no directive here" }]);
});

test("a thought's Markdown is drawn: its bold subject is its title, and no asterisk shows", () => {
  assert.deepEqual(I.titled("**Simulating waves**\n\nI'm summing two sines with a phase offset."), { title: "Simulating waves", rest: "I'm summing two sines with a phase offset." });
  assert.deepEqual(I.titled("## Planning\nfirst"), { title: "Planning", rest: "first" });
  assert.deepEqual(I.titled("No title, just thinking"), { title: null, rest: "No title, just thinking" });
  assert.deepEqual(I.spans("a **bold** and *soft* `code` b"), [
    { t: "text", s: "a " },
    { t: "b", s: "bold" },
    { t: "text", s: " and " },
    { t: "i", s: "soft" },
    { t: "text", s: " " },
    { t: "code", s: "code" },
    { t: "text", s: " b" },
  ]);
  // Not emphasis: a lone asterisk, snake_case, a product of numbers.
  assert.deepEqual(I.spans("2 * 3 and snake_case_name"), [{ t: "text", s: "2 * 3 and snake_case_name" }]);
});
