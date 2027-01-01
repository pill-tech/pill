// Files Wave 3b: a row's Download and Show in Finder / Explorer / Files, the folder's Show in…, and the reader's (Files
// and a thread's Side Panel). The pure parts are compiled and run (the words by system, who may show a path, what is
// said once it answered, the action itself against a stand-in hub); the wiring that needs a page is read from its
// source (a row's press never opens the file, nothing is offered where it would not work).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (f) => asEnglish(readFileSync(resolve(SRC, f), "utf8"), { tr: "" });
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "").replace(/\{\/\*[\s\S]*?\*\/\}/g, "");

const X = await load("files/explorer");

test("the words follow the machine's system: Finder on a Mac, Explorer on Windows, Files on Linux and anything unsaid", () => {
  for (const os of ["macos", "darwin", "Darwin", "macOS", "mac"]) assert.equal(X.revealLabel(os), "Show in Finder", os);
  for (const os of ["windows", "win32", "Windows", "win"]) assert.equal(X.revealLabel(os), "Show in Explorer", os);
  for (const os of ["linux", "Linux", "freebsd", "", null, undefined]) assert.equal(X.revealLabel(os), "Show in Files", String(os));
  // "darwin" holds "win": never Explorer on a Mac.
  assert.notEqual(X.revealLabel("darwin"), "Show in Explorer");
});

test("a path is offered only on a machine online that says it shows files, and never for a file the hub keeps", () => {
  const mac = { node: "nod_mac", online: true, can_reveal: true };
  assert.equal(X.canReveal({ ...mac, path: "/Users/me/report.pdf" }), true, "a Mac with a desktop");
  assert.equal(X.canReveal({ ...mac, path: "~/Sites" }), true, "a folder under home");
  assert.equal(X.canReveal({ node: "nod_win", online: true, can_reveal: true, path: "C:\\Users\\me\\a.txt" }), true, "Windows");
  assert.equal(X.canReveal({ node: "nod_box", online: true, can_reveal: false, path: "/srv/a.txt" }), false, "a headless Linux server says no");
  assert.equal(X.canReveal({ node: "nod_old", online: true, path: "/srv/a.txt" }), false, "a machine that never said (older, or a fallback list)");
  assert.equal(X.canReveal({ node: "nod_box", online: true, can_reveal: null, path: "/srv/a.txt" }), false);
  assert.equal(X.canReveal({ ...mac, online: false, path: "/Users/me/a.txt" }), false, "offline");
  assert.equal(X.canReveal({ ...mac, node: null, path: "/Users/me/a.txt" }), false, "no machine named");
  assert.equal(X.canReveal({ ...mac, node: "", path: "/Users/me/a.txt" }), false);
  assert.equal(X.canReveal({ ...mac, path: "att_01M9Y3W4XRCD27B70BFGGBC8JT" }), false, "a file the hub keeps");
  assert.equal(X.canReveal({ ...mac, path: "att_01M9Y3W4XRCD27B70BFGGBC8JT/report.pdf" }), false, "a file the hub keeps, by its id and name");
  assert.equal(X.canReveal({ ...mac, path: "kept: att_01M9Y3W4XRCD27B70BFGGBC8JT" }), false);
  // A file of the member's that only starts with `att_` is theirs to show (Review 1 M4).
  assert.equal(X.canReveal({ ...mac, path: "att_notes.txt" }), true, "a thread's own att_notes.txt");
  assert.equal(X.canReveal({ ...mac, path: "/Users/me/att_01M9Y3W4XRCD27B70BFGGBC8JT.txt" }), true, "an absolute path is never a kept id");
  assert.equal(X.canReveal({ ...mac, path: "" }), false, "no path");
  assert.equal(X.canReveal({ ...mac, path: "   " }), false);
  assert.equal(X.canReveal({ ...mac }), false);
});

test("what is said once it answered: where it was shown, or why not in the app's words, never the hub's sentence", () => {
  assert.equal(X.revealSaid("Show in Finder", "Studio", null), "Shown in Finder on Studio");
  assert.equal(X.revealSaid("Show in Explorer", "", null), "Shown in Explorer");
  assert.equal(X.revealSaid("Show in Files", null, null), "Shown in Files");
  assert.equal(X.revealSaid("Show in Finder", "Studio", "nod_1 is offline"), "Studio is offline. Not shown in Finder.");
  assert.equal(X.revealSaid("Show in Finder", "Studio", "/Users/me/gone.txt: No such file or directory (os error 2)"), "Not found. Not shown in Finder.");
  assert.equal(X.revealSaid("Show in Explorer", "PC", "C:\\x: Access is denied: permission denied"), "No permission to read this. Not shown in Explorer.");
  const odd = X.revealSaid("Show in Files", "Box", "Box shows no files in a file manager");
  assert.equal(odd, "Not shown in Files. Try again.");
  assert.ok(!odd.includes("file manager"), "never the hub's own sentence");
});

test("a row's words carry its name as written: `$&`, `$$` and the like are never replacement patterns", () => {
  assert.equal(X.rowRevealLabel("Show in Finder", "report.pdf"), "Show report.pdf in Finder");
  assert.equal(X.rowRevealLabel("Show in Explorer", "price$$list.txt"), "Show price$$list.txt in Explorer");
  assert.equal(X.rowRevealLabel("Show in Files", "a$&b$`c$'d"), "Show a$&b$`c$'d in Files");
  assert.equal(X.rowRevealLabel("Show in Finder", "$1"), "Show $1 in Finder");
});

test("the action asks the hub for the path on its machine (with the thread, for a thread's file) and says what happened", async () => {
  const calls = [];
  const toasts = [];
  let refuse = null;
  globalThis.__reveal = {
    read: async (name, args) => {
      calls.push([name, args]);
      if (refuse) throw new Error(refuse);
      return { node: args.node, path: args.path };
    },
    toast: (t) => toasts.push(t),
  };
  const R = await load("files/reveal", {
    "./filesReads": "const filesOnNode = { kept: () => undefined, volumes: async () => ({ ok: false }) };",
    "../sync": "const link = () => 0, read = (n, a) => globalThis.__reveal.read(n, a), useRow = () => () => null;",
    "../kit/Toast": "const toast = (t) => globalThis.__reveal.toast(t);",
  });
  const answer = { node: "nod_mac", os: "macos", home: "/Users/me", volumes: [], volumes_rev: 1, can_reveal: true };
  const r = R.useReveal({ node: () => "nod_mac", machine: () => "Studio", answer: () => answer, online: () => true });
  assert.equal(r.label(), "Show in Finder");
  assert.equal(r.can("/Users/me/a.txt"), true);
  assert.equal(r.can("att_01M9Y3W4XRCD27B70BFGGBC8JT"), false, "a kept file is never offered");
  assert.equal(await r.run("/Users/me/a.txt"), true);
  assert.deepEqual(calls.at(-1), ["files.reveal", { node: "nod_mac", path: "/Users/me/a.txt" }]);
  assert.equal(toasts.at(-1), "Shown in Finder on Studio");

  refuse = "/Users/me/gone.txt: No such file or directory";
  assert.equal(await r.run("/Users/me/gone.txt"), false, "a refusal is said, never silent");
  assert.deepEqual(toasts.at(-1), { text: "Not found. Not shown in Finder.", tone: "fault" }, "a fault, never a tick");
  refuse = null;

  // A thread's file: the thread goes with it, so a path in its folder is found there.
  const t = R.useReveal({ node: () => "nod_mac", answer: () => answer, online: () => true, thread: () => "thr_1" });
  await t.run("notes/plan.md");
  assert.deepEqual(calls.at(-1), ["files.reveal", { node: "nod_mac", path: "notes/plan.md", thread: "thr_1" }]);

  // A headless server: never offered, whatever the path; offline: never offered.
  const box = R.useReveal({ node: () => "nod_box", answer: () => ({ ...answer, os: "linux", can_reveal: false }), online: () => true });
  assert.equal(box.can("/srv/a.txt"), false);
  assert.equal(box.label(), "Show in Files");
  const away = R.useReveal({ node: () => "nod_mac", answer: () => answer, online: () => false });
  assert.equal(away.can("/Users/me/a.txt"), false);
  // No machine: nothing asked.
  const none = R.useReveal({ node: () => null, answer: () => answer, online: () => true });
  const before = calls.length;
  assert.equal(await none.run("/x"), false);
  assert.equal(calls.length, before);
});

test("a row's Download and Show in… never open the file, and each is offered only where it works", () => {
  const files = code(read("files/Files.tsx"));
  // Both row buttons stop the press before they act.
  const acts = files.slice(files.indexOf("const rowActs = (e: Entry) =>"), files.indexOf("const rowItems = (e: Entry)"));
  assert.ok(acts.length > 0, "the row's actions are drawn");
  const presses = [...acts.matchAll(/onClick=\{\(ev\) => \{\s*([^}]*)\}/g)].map((m) => m[1]);
  assert.equal(presses.length, 3, "Download, Open in default app (this computer, the desktop app; Wave N4) and Show in…");
  for (const p of presses) assert.match(p, /^ev\.stopPropagation\(\);/, "the press stops before it acts");
  assert.match(acts, /void downloadRow\(e\)/);
  assert.match(acts, /revealRow\(e\)/);
  assert.match(acts, /void openDefaultRow\(e\)/);
  assert.match(acts, /<Show when=\{savable\(e\)\}>/, "Download only for a file");
  assert.match(acts, /<Show when=\{showable\(e\)\}>/, "Show in… only where the machine shows files");
  assert.match(files, /const savable = \(e: Entry\) => e\.kind === "file";/, "a regular file only: never a link or a pipe, socket or device (Review 1 M2)");
  assert.match(files, /const revealRowLabel = \(e: Entry\) => rowRevealLabel\(reveal\.label\(\), e\.name\);/);
  assert.match(files, /const showable = \(e: Entry\) => reveal\.can\(joinPath\(here\(\), e\.name\)\);/);
  // Every row of the desktop's list has them, inside its name cell; the phone's has one More, beside the row, not in it.
  assert.match(files, /<div class="fx-nc">[\s\S]*?class="fx-n"[\s\S]*?\{rowActs\(e\(\)\)\}[\s\S]*?<\/div>/);
  assert.match(files, /<Show when=\{rowItems\(e\(\)\)\.length > 0\}>\s*<Menu label=\{`More for \$\{e\(\)\.name\}`\}/);
  // A row's download is its own: never held to the file shown in the reader.
  assert.match(files, /const downloadRow = \(e: Entry\) => saveFile\(\{ node: nodeId\(\), path: joinPath\(here\(\), e\.name\), name: e\.name \}, \(\) => !closed\);/);
  // The folder on screen: in the path bar (desktop) and Sort and more (phone), once read and only where it works.
  assert.match(files, /const showsFolder = \(\) => !!listing\(\) && !listing\(\)!\.error && !listing\(\)!\.loading && reveal\.can\(here\(\)\);/);
  assert.match(files, /<Show when=\{showsFolder\(\)\}>\s*<button[\s\S]*?class="u-btn quiet fx-reveal-b"[\s\S]*?onClick=\{\(\) => void reveal\.run\(here\(\)\)\}/);
  assert.match(files, /\.\.\.\(showsFolder\(\) \? \[\{ value: "reveal", label: reveal\.label\(\), icon: "i-open" \}\] : \[\]\)/);
  // Files' answer is the volumes it polls: `can_reveal` and the system from there, online as Files knows it.
  assert.match(files, /useReveal\(\{ node: nodeId, machine, answer: \(\) => volumes\.answer\(\), online: up, local: thisComputer \}\)/);
});

test("the reader offers Show in… beside Download for a file on a machine, in Files and beside a thread alike", () => {
  const view = code(read("deliverables/DeliverableView.tsx"));
  const surface = code(read("deliverables/DeliverableSurface.tsx"));
  // Only a file on a machine: a kept file (`artifact`), a deliverable, a page or a local one has none.
  assert.match(view, /return t\.kind === "node" \? t : null;/);
  assert.match(view, /return t && reveal\.can\(t\.path\) \? \(\) => void reveal\.run\(t\.path\) : undefined;/);
  assert.match(view, /thread: \(\) => nodeTarget\(\)\?\.thread \?\? null/, "a thread's file is found in its folder");
  assert.match(view, /onReveal=\{onReveal\(\)\}/);
  // In More, right after Download, in the machine's words.
  const dl = surface.indexOf('<MenuItem class="mi" value="download">');
  const rv = surface.indexOf('<MenuItem class="mi" value="reveal">');
  assert.ok(dl > 0 && rv > dl, "after Download");
  assert.ok(!surface.slice(dl + 1, rv).includes("<MenuItem"), "nothing between them");
  assert.match(surface, /<Show when=\{props\.onReveal\}>\s*<MenuItem class="mi" value="reveal">\s*\{props\.revealLabel \?\? "Show in Files"\}/);
  assert.match(surface, /else if \(value === "reveal"\) props\.onReveal\?\.\(\);/);
});

test("the row's actions are reachable by keyboard and by finger: never hover-only", () => {
  const css = readFileSync(resolve(SRC, "design/files-explorer.css"), "utf8");
  assert.match(css, /\.fx-t tr:is\(:hover, :focus-within, \[data-selected\]\) \.fx-ras/, "hover, focus within, the row in the reader");
  // Hidden by width only, never `display: none` or `visibility`, so Tab still reaches them.
  const hidden = css.slice(css.indexOf(".fx-t .fx-ras {"), css.indexOf("}", css.indexOf(".fx-t .fx-ras {")));
  assert.match(hidden, /max-width: 0;/);
  assert.doesNotMatch(hidden, /display: none|visibility: hidden/);
  const coarse = css.slice(css.indexOf("@media (any-hover: none), (pointer: coarse) {\n  .fx-g-show"));
  assert.match(coarse.slice(0, coarse.indexOf("\n}\n")), /\.fx-t \.fx-ras \{\s*max-width: none;/, "always open under a finger");
  assert.match(coarse.slice(0, coarse.indexOf("\n}\n")), /\.fx-ra \{\s*width: var\(--u-tap\);\s*height: var\(--u-tap\);/, "44px targets");
  assert.match(css, /\.fx-ra:focus-visible,/);
});

test("a screen that does not poll volumes (a thread's Side Panel) reads them once per machine and line, and again after", async () => {
  // The browser's Solid, so effects run (Node's export is the server build).
  const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
  const solid = await import(SOLID);
  const [link, setLink] = solid.createSignal(0, { ownedWrite: true });
  const reads = [];
  let answers = {};
  globalThis.__side = {
    link,
    volumes: async (node) => {
      reads.push(node);
      const a = answers[node];
      if (a instanceof Error) throw a;
      return a ? { ok: true, answer: a } : { ok: false, trouble: { kind: "offline" } };
    },
  };
  const R = await load("files/reveal", {
    "solid-js": `import { createEffect, createSignal, untrack } from ${JSON.stringify(SOLID)};`,
    "./filesReads": "const filesOnNode = { kept: () => undefined, volumes: (n) => globalThis.__side.volumes(n) };",
    "../sync": "const link = () => globalThis.__side.link(), read = async () => ({}), useRow = () => () => null;",
    "../kit/Toast": "const toast = () => {};",
  });
  const settle = async () => {
    for (let i = 0; i < 20; i++) {
      solid.flush();
      await new Promise((r) => setTimeout(r, 0));
    }
  };
  const mac = (node) => ({ node, os: "macos", home: "/Users/me", volumes: [], volumes_rev: 1, can_reveal: true });
  const mount = (node) => {
    let r;
    const dispose = solid.createRoot((d) => ((r = R.useReveal({ node, online: () => true })), d));
    return { r: () => r, dispose };
  };

  answers = { nod_mac: mac("nod_mac") };
  const [node, setNode] = solid.createSignal("nod_mac", { ownedWrite: true });
  const a = mount(node);
  await settle();
  assert.equal(a.r().can("/Users/me/a.txt"), true, "learned from one read");
  assert.equal(a.r().label(), "Show in Finder");
  assert.deepEqual(reads, ["nod_mac"]);

  // A second screen on the same machine and line: the read kept, not asked again.
  const b = mount(() => "nod_mac");
  await settle();
  assert.equal(b.r().can("/Users/me/a.txt"), true);
  assert.deepEqual(reads, ["nod_mac"], "a cache hit");

  // Another machine: what the first said is let go at once, never carried over; a failed read says no and is not kept.
  setNode("nod_box");
  solid.flush();
  assert.equal(a.r().can("/srv/a.txt"), false, "the switch clears what the last machine said");
  await settle();
  assert.equal(a.r().can("/srv/a.txt"), false, "no answer: never offered");
  assert.deepEqual(reads, ["nod_mac", "nod_box"]);
  const c = mount(() => "nod_box");
  await settle();
  assert.deepEqual(reads, ["nod_mac", "nod_box", "nod_box"], "a failed read is asked again, never kept as no");
  c.dispose();

  // A new line (a reconnect, a machine updated): read again; a machine that lost `can_reveal` says so with no reload.
  setNode("nod_mac");
  await settle();
  assert.equal(a.r().can("/Users/me/a.txt"), true);
  const before = reads.length;
  answers = { nod_mac: { ...mac("nod_mac"), can_reveal: false } };
  setLink(1);
  await settle();
  assert.ok(reads.length > before, "the new line read the machine again");
  assert.equal(a.r().can("/Users/me/a.txt"), false, "the new answer is the one used");
  assert.equal(b.r().can("/Users/me/a.txt"), false, "every screen on it sees the new answer");
  a.dispose();
  b.dispose();
});

test("a narrow list (beside the reader) gives Name the row: Size and Modified go, and the shown row closes with a mouse", () => {
  const css = readFileSync(resolve(SRC, "design/files-explorer.css"), "utf8");
  assert.match(css, /\.fx-list \{[^}]*container: fx-list \/ inline-size;/, "the list is its own size container");
  assert.match(css, /@container fx-list \(max-width: 460px\) \{\s*\.fx-t \.fx-sz,\s*\.fx-t \.fx-md \{\s*display: none;/);
  const fine = css.slice(css.indexOf("@media (any-hover: hover) and (pointer: fine) {"));
  assert.match(fine.slice(0, fine.indexOf("\n}\n")), /\.fx-split\.on \.fx-t tr\[data-selected\]:not\(:hover, :focus-within\) \.fx-ras:not\(:has\(\[aria-busy="true"\]\)\) \{\s*max-width: 0;/);
});

test("a file on a thread's cloud sandbox link is never offered Files or a pin: only a paired machine is, once the list has come", () => {
  const nodes = [{ id: "nod_mac" }, { id: "nod_box" }];
  assert.equal(X.pairedMachine("nod_mac", nodes, true), true, "a paired machine");
  assert.equal(X.pairedMachine("nod_sandboxlink", nodes, true), false, "a sandbox's link names no paired machine");
  assert.equal(X.pairedMachine("nod_sandboxlink", [], false), true, "before the list has come, nothing flickers away");
  assert.equal(X.pairedMachine(null, nodes, true), false, "no machine named");
  assert.equal(X.pairedMachine("", nodes, false), false);
  assert.equal(X.pairedMachine(undefined, [null, undefined, { id: "nod_mac" }], true), false);
  assert.equal(X.pairedMachine("nod_mac", [null, undefined, { id: "nod_mac" }], true), true, "holes in the list are passed over");
});

test("beside a thread, a file's Files address (Open in Files, Expanded there, Pin to sidebar) is held to a paired machine", () => {
  const src = code(read("thread/Thread.tsx"));
  assert.match(src, /const machines = useRowsLoaded\("node", \(\) => \(\{ kind: "node" \}\)\);/);
  assert.match(src, /return at && pairedMachine\(at\.node, machines\.rows\(\), machines\.loaded\(\)\) \? at : null;/);
});
