// The global Files screen with no page: a project's Files address opens the one Files screen (and its node and folder
// ride in the address), a folder's rows sorted folders first and filtered with dotfiles one switch away, the crumbs
// and Up of a path, which node is browsed, a backend's reason in the app's words, and a thread's file read on the node
// the thread runs on.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

// What `route.ts` reads of the page when it loads: an address, the window's width, the history it writes over.
const replaced = [];
globalThis.location = { hash: "#/p/prj_1/files" };
globalThis.history = { replaceState: (_s, _t, url) => (replaced.push(url), (globalThis.location.hash = url)) };
globalThis.window = { matchMedia: () => ({ matches: false, addEventListener() {} }), addEventListener() {} };
globalThis.performance ??= { now: () => 0 };

const R = await load("route", { "./sync": "const the = () => ({ view() {} }), warm = () => {};" });
const X = await load("files/explorer");

test("a project's Files address opens the one Files screen, written over in the address", () => {
  // Written over as it loads, then stamped as this load's first entry of the Back stack: never the old address again.
  assert.equal(replaced[0], "#/files", "the old address written over as it loads");
  assert.deepEqual([...new Set(replaced)], ["#/files"]);
  assert.deepEqual(R.place(), { project: null, screen: { kind: "files" } });
  assert.deepEqual(R.parseHash("#/p/prj_1/files"), { project: null, screen: { kind: "files" } });
  assert.deepEqual(R.moved({ project: "prj_1", screen: { kind: "files" } }), { project: null, screen: { kind: "files" } });
  // Never a project's screen, and never nothing.
  assert.equal(R.hashOf(R.moved({ project: "prj_1", screen: { kind: "files", node: "nod_1", path: "/srv" } })), `#/files/nod_1/${encodeURIComponent("/srv")}`);
  // Other screens keep their project.
  assert.deepEqual(R.parseHash("#/p/prj_1/wiki"), { project: "prj_1", screen: { kind: "wiki" } });
});

test("the node browsed and the folder open ride in the address, each one part, and read back the same", () => {
  for (const screen of [
    { kind: "files" },
    { kind: "files", node: "nod_01ABC" },
    { kind: "files", node: "nod_01ABC", path: "/Users/rowan/.ssh" },
    { kind: "files", node: "nod 2", path: "C:\\Users\\a b" },
    { kind: "files", node: "nod_01ABC", path: "~" },
  ]) {
    const h = R.hashOf({ project: null, screen });
    assert.equal(h.split("/").length, 2 + (screen.node ? 1 : 0) + (screen.path ? 1 : 0), h);
    assert.deepEqual(R.parseHash(h), { project: null, screen }, h);
  }
  // A broken `%` in a pasted address is read as written, never a blank app; a path left unencoded is the rest of it.
  assert.deepEqual(R.parseHash("#/files/nod_1/%E0%A4%A"), { project: null, screen: { kind: "files", node: "nod_1", path: "%E0%A4%A" } });
  assert.deepEqual(R.parseHash("#/files/nod_1/Users/me/Sites"), { project: null, screen: { kind: "files", node: "nod_1", path: "/Users/me/Sites" } });
  // A project's older address with a folder in it lands on that folder, outside the project.
  assert.deepEqual(R.parseHash(`#/p/prj_1/files/nod_1/${encodeURIComponent("/srv/app")}`), { project: null, screen: { kind: "files", node: "nod_1", path: "/srv/app" } });
});

test("a folder's rows: folders first, then files, by name with numbers in order, or by size or when they changed", () => {
  const rows = [
    { name: "b.txt", kind: "file", size: 30, modified: 3 },
    { name: "src", kind: "folder", size: 0, modified: 1 },
    { name: "a10.txt", kind: "file", size: 10, modified: 9 },
    { name: "a2.txt", kind: "file", size: 20, modified: 5 },
    { name: ".git", kind: "folder", hidden: true, modified: 7 },
    { name: "Docs", kind: "folder", modified: 4 },
  ];
  const names = (sort) => X.sortEntries(rows, sort).map((e) => e.name);
  assert.deepEqual(names({ key: "name", dir: "asc" }), [".git", "Docs", "src", "a2.txt", "a10.txt", "b.txt"]);
  assert.deepEqual(names({ key: "name", dir: "desc" }), ["src", "Docs", ".git", "b.txt", "a10.txt", "a2.txt"]);
  assert.deepEqual(names({ key: "size", dir: "desc" }), [".git", "Docs", "src", "b.txt", "a2.txt", "a10.txt"]);
  assert.deepEqual(names({ key: "modified", dir: "desc" }), [".git", "Docs", "src", "a10.txt", "a2.txt", "b.txt"]);
  // Not changed in place.
  assert.equal(rows[0].name, "b.txt");
  // A header: the same column turns around; another starts by name A to Z, or largest and newest first.
  assert.deepEqual(X.nextSort({ key: "name", dir: "asc" }, "name"), { key: "name", dir: "desc" });
  assert.deepEqual(X.nextSort({ key: "name", dir: "asc" }, "size"), { key: "size", dir: "desc" });
  assert.deepEqual(X.nextSort({ key: "size", dir: "desc" }, "name"), { key: "name", dir: "asc" });
});

test("dotfiles are one switch away, and the filter finds by name in the folder", () => {
  const rows = [
    { name: ".ssh", kind: "folder", hidden: true },
    { name: ".zshrc", kind: "file" },
    { name: "Library", kind: "folder", hidden: true },
    { name: "notes.md", kind: "file" },
    { name: "Notebook", kind: "folder" },
  ];
  const names = (o) => X.visibleEntries(rows, o).map((e) => e.name);
  assert.deepEqual(names({}), ["notes.md", "Notebook"], "a dot, or the node's own hidden mark");
  assert.deepEqual(names({ hidden: true }), [".ssh", ".zshrc", "Library", "notes.md", "Notebook"]);
  assert.deepEqual(names({ query: " NOTE " }), ["notes.md", "Notebook"]);
  assert.deepEqual(names({ query: "ssh" }), [], "hidden stays hidden while filtering");
  assert.deepEqual(names({ query: "ssh", hidden: true }), [".ssh"]);
});

test("a path's crumbs, its folder, and a name in it: the root, home, and a Windows drive", () => {
  assert.deepEqual(X.crumbs("/Users/rowan/.pill"), [
    { name: "/", path: "/" },
    { name: "Users", path: "/Users" },
    { name: "rowan", path: "/Users/rowan" },
    { name: ".pill", path: "/Users/rowan/.pill" },
  ]);
  assert.deepEqual(X.crumbs("/"), [{ name: "/", path: "/" }]);
  assert.deepEqual(X.crumbs("~"), [{ name: "~", path: "~" }]);
  assert.deepEqual(X.crumbs("~/Sites/harbor"), [
    { name: "~", path: "~" },
    { name: "Sites", path: "~/Sites" },
    { name: "harbor", path: "~/Sites/harbor" },
  ]);
  assert.deepEqual(X.crumbs("C:\\Users\\a"), [
    { name: "C:\\", path: "C:\\" },
    { name: "Users", path: "C:\\Users" },
    { name: "a", path: "C:\\Users\\a" },
  ]);
  for (const [p, up] of [["/Users/rowan", "/Users"], ["/Users", "/"], ["/", null], ["~", null], ["~/a", "~"], ["/srv/app/", "/srv"], ["C:\\Users", "C:\\"], ["C:\\", null]]) assert.equal(X.parentOf(p), up, p);
  assert.equal(X.joinPath("/", "etc"), "/etc");
  assert.equal(X.joinPath("/Users/rowan/", ".ssh"), "/Users/rowan/.ssh");
  assert.equal(X.joinPath("C:\\", "Users"), "C:\\Users");
  assert.equal(X.joinPath("C:\\Users", "a"), "C:\\Users\\a");
  assert.equal(X.baseName("/Users/rowan"), "rowan");
  assert.equal(X.baseName("/"), "/");
  for (const t of ["/etc", "~", "~/x", "C:\\", "\\\\server"]) assert.equal(X.isPath(t), true, t);
  // A Windows node's canonical paths come with their verbatim prefix: read without it.
  assert.equal(X.plainPath("\\\\?\\C:\\Users\\a"), "C:\\Users\\a");
  assert.equal(X.plainPath("\\\\?\\UNC\\server\\share"), "\\\\server\\share");
  assert.deepEqual(X.crumbs("\\\\?\\C:\\Users").map((c) => c.path), ["C:\\", "C:\\Users"]);
  assert.equal(X.parentOf("\\\\?\\C:\\Users\\a"), "C:\\Users");
  assert.equal(X.joinPath("\\\\?\\C:\\Users", "a"), "C:\\Users\\a");
  for (const t of ["src", "notes.md", ""]) assert.equal(X.isPath(t), false, t);
});

test("the node browsed: the one asked for, else the last while online, else the first online; offline is told by the hub's health", () => {
  const nodes = [{ id: "a", name: "Mac" }, { id: "b", name: "Box" }, { id: "c", name: "Pi" }];
  const places = [{ kind: "node", id: "a", up: false }, { kind: "node", id: "b", up: true }, { kind: "node", name: "Pi", up: true }, { kind: "hub", id: "a", up: true }];
  const on = (n) => X.nodeOnline(n, places);
  assert.deepEqual(nodes.map(on), [false, true, true]);
  assert.equal(X.nodeOnline({ id: "z", name: "Gone" }, places), false, "a node the health does not list is offline");
  assert.equal(X.nodeOnline({ id: "a" }, null), true, "no health yet: never drawn offline");
  assert.equal(X.pickNode(nodes, on, "a", "c")?.id, "a", "the one the address names, offline or not");
  assert.equal(X.pickNode(nodes, on, null, "c")?.id, "c");
  assert.equal(X.pickNode(nodes, on, null, "a")?.id, "b", "the last one is offline: the first online");
  assert.equal(X.pickNode(nodes, on, "gone", null)?.id, "b");
  assert.equal(X.pickNode(nodes, () => false, null, null)?.id, "a", "none online: the first, to say it is offline");
  assert.equal(X.pickNode([], on, null, null), undefined);
});

test("a backend's reason is said in the app's words, never as it came", () => {
  assert.equal(X.readError("Mac is away", "Mac"), "Mac is offline");
  assert.equal(X.readError("the machine went away"), "The machine is offline");
  assert.equal(X.readError("the machine did not answer", "Box"), "Box is offline");
  assert.equal(X.readError("No such file or directory (os error 2)"), "Not found");
  assert.equal(X.readError("Permission denied (os error 13)"), "No permission to read this");
  // A file the hub keeps (`attachment.file`).
  assert.equal(X.readError("that file is kept on another machine"), "Kept on another machine");
  assert.equal(X.readError("that file is over 25 MiB"), "Past the size limit");
  // The hub's whole sentence (`visual_render.rs` `kept_bytes`): its size comes before the colon.
  assert.equal(X.readError("that file is over 25 MiB: read it in pieces, with `offset` and `length`"), "Past the size limit");
  assert.equal(X.readError("no file is kept under that id"), "Not found");
  // The app's own refusal, and a machine's: one wording for one problem, whoever refused it (#58361).
  assert.equal(X.readError("Too large to show"), "Past the size limit");
  assert.equal(X.readError("/a/b.html: too large"), "Past the size limit");
  // The file itself is what is said, over its kind, its size and Download: nothing is wrong with it.
  const said = (file) => X.readerTrouble("that file is over 25 MiB", "Studio", file);
  assert.deepEqual(said({ name: "Setup.html", kind: "HTML" }), { title: "Setup.html", text: "", gone: false });
  assert.deepEqual(said({ name: null, kind: "HTML" }), { title: "HTML", text: "", gone: false });
  assert.equal(said(null).title, "File");
  // Its size alone: read again it is as large, so no Try again; anything else may pass.
  for (const why of ["Too large to show", "that file is over 25 MiB", "that file is over 25 MiB: read it in pieces, with `offset` and `length`", "that file is over 1.5 MiB: read it in pieces, with `offset` and `length`", "The file is over 64 MiB", "/a/b.html: too large"]) assert.equal(X.tooLargeHere(why), true, why);
  for (const why of ["offline", "the line dropped", "/w/this is over 5 MB.txt: No such file or directory", "/w/that file is over 25 MiB: No such file or directory", "no file is kept under that id", "/too large/b.html: Permission denied (os error 13)", "weird"]) assert.equal(X.tooLargeHere(why), false, why);
  // The hub's words for a machine no longer paired, and for a file looked for on every machine (one silent).
  assert.equal(X.readError("that machine isn't paired any more", "Mac"), "That machine isn't paired any more");
  assert.equal(X.readError("/srv/a.txt is on none of the connected machines (Box: not found; Pi: the machine did not answer)", "Box"), "Not on any connected machine");
  assert.equal(X.readError("Can't show this kind of file"), "No preview for this file");
  assert.equal(X.readError("no folder is sent with this project's work, and none of its tasks names a path"), "Can't read this here");
  // A node's own failure begins with the path: what follows it is the reason, never the member's folder names.
  assert.equal(X.readError("/Users/me/offline-docs/a.md: No such file or directory (os error 2)", "Studio"), "Not found");
  assert.equal(X.readError("/Users/me/take-away.md: No such file or directory (os error 2)", "Studio"), "Not found");
  assert.equal(X.readError("/Users/me/binary-tree/x: Permission denied (os error 13)", "Studio"), "No permission to read this");
  assert.equal(X.readError("/Users/me/away-notes is not a folder", "Studio"), "Not a folder");
  assert.equal(X.readError("/etc/hosts-offline is not a file"), "Not a file");
  assert.equal(X.readError("Studio is offline", "Studio"), "Studio is offline");
  // This device's own line to the hub is said as its own, not the machine's.
  assert.equal(X.readError("offline", "Studio"), "You're offline");
  assert.equal(X.readError("the line dropped", "Studio"), "Connection dropped");
  assert.equal(X.notAFolder("/private/etc/hosts is not a folder"), true);
  assert.equal(X.notAFolder("/Users/me/not-a-folder.txt: No such file or directory"), false);
  assert.equal(X.iconOf({ name: "src", kind: "folder" }), "i-folder");
  assert.equal(X.iconOf({ name: "a.PNG", kind: "file" }), "i-image");
  assert.equal(X.iconOf({ name: "main.rs", kind: "file" }), "i-code");
  assert.equal(X.iconOf({ name: "README", kind: "file" }), "i-doc");
});

test("a thread's file is read on the node it runs on: the one named, else the one its row names, and its node is kept", async () => {
  const asks = [];
  globalThis.__rows = { "thread:thr_on_box": { id: "thr_on_box", node: "nod_box" }, "thread:thr_nowhere": { id: "thr_nowhere" } };
  const T = await load("files/threadFile", {
    "../sync": `const the = () => ({ row: (kind, key) => globalThis.__rows[kind + ":" + key], files: async (ask) => (globalThis.__asks.push(ask), { piece: ask.path === "gone.txt" ? { error: "Box is away" } : { size: 5, text: "hello", ...(ask.node ? { node: ask.node } : {}) } }) });`,
    "../review/Review": "const openReview = () => {};",
    "../ui": "const str = (v) => (typeof v === 'string' ? v : v == null ? '' : String(v));",
    "../md/imageRef": "const SVG = 'image/svg+xml', SVG_MOST = 4 << 20, dropUrl = () => {}, fileUrl = () => 'data:';",
    "../route": "const go = (p) => (globalThis.__went ??= []).push(p), place = () => ({ project: null, screen: { kind: 'none' } }), onLeave = (fn) => ((globalThis.__leave ??= []).push(fn), () => {});",
    "../kit/Toast": "const toast = (w) => (globalThis.__toasts ??= []).push(w), dismissToast = (id) => (globalThis.__dismissed ??= []).push(id);",
    "../thread/besideStore": "const openBeside = (t, b) => ((globalThis.__beside ??= {})[t] = b);",
  });
  globalThis.__asks = asks;
  assert.equal(T.threadNode("thr_on_box"), "nod_box");
  assert.equal(T.threadNode("thr_nowhere"), null);
  assert.equal(T.threadNode("thr_unknown"), null);
  assert.equal(T.nodeFor("thr_on_box"), "nod_box");
  assert.equal(T.nodeFor("thr_on_box", "nod_mac"), "nod_mac", "the one named wins");
  assert.equal(T.nodeFor("thr_on_box", null), null, "null: let the hub say");

  const got = await T.readText("thr_on_box", "notes.md");
  assert.deepEqual(got, { text: "hello", size: 5, node: "nod_box" });
  assert.deepEqual(asks.at(-1), { what: "file", thread: "thr_on_box", path: "notes.md", offset: 0, length: 1 << 20, node: "nod_box" });
  await T.readWhole("thr_on_box", "notes.md", undefined, "nod_mac");
  assert.equal(asks.at(-1).node, "nod_mac");
  await T.readText("thr_nowhere", "notes.md");
  assert.equal("node" in asks.at(-1), false, "no node named: none sent");

  // Opened from a reply (DL-2C, 2.5): no popup. A relative path with no folder known opens beside the thread, on the
  // node it runs on; one the thread's folder makes whole goes to Files, on that machine.
  globalThis.__beside = {};
  globalThis.__went = [];
  await T.openThreadFile("thr_on_box", "notes.md");
  assert.deepEqual(globalThis.__beside.thr_on_box, { target: { kind: "node", node: "nod_box", path: "notes.md", thread: "thr_on_box" } });
  assert.equal(T.sheet, undefined, "no sheet state is kept");
  globalThis.__rows["thread:thr_on_box"].folder = "/work/site";
  await T.openThreadFile("thr_on_box", "docs/../notes.md");
  assert.deepEqual(globalThis.__went.at(-1), { project: null, screen: { kind: "files", node: "nod_box", path: "/work/site/notes.md" } });
});

test("a thread's file longer than one piece is read whole from the machine that answered its first piece", async () => {
  const PIECE = 1 << 20;
  const asks = [];
  globalThis.__asks2 = asks;
  globalThis.__rows2 = { "thread:thr_x": { id: "thr_x", node: "nod_row" } };
  const T = await load("files/threadFile", {
    // The hub finds the file on another machine than the thread's row names, and says so with each piece.
    "../sync": `const the = () => ({ row: (kind, key) => globalThis.__rows2[kind + ":" + key], files: async (ask) => (globalThis.__asks2.push(ask), { piece: ask.offset === 0 ? { size: ${"(1 << 20) + 5"}, text: "a".repeat(1 << 20), node: "nod_other" } : { size: ${"(1 << 20) + 5"}, text: "bbbbb", node: "nod_other" } }) });`,
    "../review/Review": "const openReview = () => {};",
    "../ui": "const str = (v) => (typeof v === 'string' ? v : v == null ? '' : String(v));",
    "../md/imageRef": "const SVG = 'image/svg+xml', SVG_MOST = 4 << 20, dropUrl = () => {}, fileUrl = () => 'data:';",
    "../route": "const go = (p) => (globalThis.__went ??= []).push(p), place = () => ({ project: null, screen: { kind: 'none' } }), onLeave = (fn) => ((globalThis.__leave ??= []).push(fn), () => {});",
    "../kit/Toast": "const toast = (w) => (globalThis.__toasts ??= []).push(w), dismissToast = (id) => (globalThis.__dismissed ??= []).push(id);",
    "../thread/besideStore": "const openBeside = (t, b) => ((globalThis.__beside ??= {})[t] = b);",
  });
  const got = await T.readWhole("thr_x", "out/big.bin");
  assert.equal(got.size, PIECE + 5);
  assert.equal(got.data.length, PIECE + 5);
  assert.equal(got.node, "nod_other");
  assert.deepEqual(asks.map((a) => [a.offset, a.node]), [[0, "nod_row"], [PIECE, "nod_other"]], "the second piece from the machine that answered");
});

test("a thread's or a machine's file is downloaded whole as a Blob, past the old 32 MiB and 64 MiB caps, and stops when asked", async () => {
  const PIECE = 1 << 20;
  const SIZE = 65 * PIECE + 3;
  const byteAt = (i) => (i * 7 + 3) % 251;
  const asks = [];
  globalThis.__asks3 = asks;
  globalThis.__rows3 = { "thread:thr_y": { id: "thr_y", node: "nod_row" } };
  globalThis.__piece3 = (ask) => {
    const end = Math.min(SIZE, ask.offset + ask.length);
    const part = Buffer.alloc(Math.max(0, end - ask.offset));
    for (let i = 0; i < part.length; i++) part[i] = byteAt(ask.offset + i);
    return { size: SIZE, base64: part.toString("base64"), node: "nod_other" };
  };
  const T = await load("files/threadFile", {
    "../sync": `const the = () => ({ row: (kind, key) => globalThis.__rows3[kind + ":" + key], files: async (ask) => (globalThis.__asks3.push(ask), { piece: globalThis.__piece3(ask) }) });`,
    "../review/Review": "const openReview = () => {};",
    "../ui": "const str = (v) => (typeof v === 'string' ? v : v == null ? '' : String(v));",
    "../md/imageRef": "const SVG = 'image/svg+xml', SVG_MOST = 4 << 20, dropUrl = () => {}, fileUrl = () => 'data:';",
    "../route": "const go = (p) => (globalThis.__went ??= []).push(p), place = () => ({ project: null, screen: { kind: 'none' } }), onLeave = (fn) => ((globalThis.__leave ??= []).push(fn), () => {});",
    "../kit/Toast": "const toast = (w) => (globalThis.__toasts ??= []).push(w), dismissToast = (id) => (globalThis.__dismissed ??= []).push(id);",
    "../thread/besideStore": "const openBeside = (t, b) => ((globalThis.__beside ??= {})[t] = b);",
  });
  // A thread's file over 64 MiB: every piece read, from the machine that answered the first, byte for byte.
  const got = await T.readWholeBlob("thr_y", "out/huge.bin");
  assert.equal(got.size, SIZE);
  assert.equal(got.blob.size, SIZE);
  assert.equal(got.node, "nod_other");
  assert.equal(asks.length, 66);
  assert.deepEqual([asks[0].node, asks[1].node, asks.at(-1).offset], ["nod_row", "nod_other", 65 * PIECE]);
  const back = Buffer.from(await got.blob.arrayBuffer());
  for (const i of [0, 1, PIECE - 1, PIECE, 33 * PIECE + 17, SIZE - 1]) assert.equal(back[i], byteAt(i), `byte ${i}`);
  // A machine's file (the Files explorer: no thread, its node named): read there.
  asks.length = 0;
  const mine = await T.readWholeBlob(null, "/srv/huge.bin", { node: "nod_mac" });
  assert.equal(mine.blob.size, SIZE);
  assert.equal(asks[0].node, "nod_mac");
  assert.equal("thread" in asks[0], false);
  // Stopped (its sheet closed) after the first piece: no more read, and it fails as stopped.
  asks.length = 0;
  await assert.rejects(T.readWholeBlob("thr_y", "out/huge.bin", { stopped: () => true }), (e) => e.name === "ReadStopped");
  assert.equal(asks.length, 1);
  // A piece that fails fails the whole.
  globalThis.__piece3 = (ask) => (ask.offset === 0 ? { size: SIZE, base64: Buffer.alloc(PIECE).toString("base64") } : { error: "Box is away" });
  await assert.rejects(T.readWholeBlob("thr_y", "out/huge.bin"), /Box is away/);
});
