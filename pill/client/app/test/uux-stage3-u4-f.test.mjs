// Unified UX Stage 3, wave U4-F (board #10380; UNIFIED_SPEC 7.6, 8.1 and slices F2 to F8): the Files root and its
// Locations with the volumes poll, the folder and its split on a pane rule, the phone's pushed stack and sheets, Go to
// file, the reader in the reading column, and the shared permission row. The pure parts are compiled and run; the
// screens are read from their source, as a page cannot be drawn here.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (f) => asEnglish(readFileSync(resolve(SRC, f), "utf8"), { tr: "" });
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");

const X = await load("files/explorer");
const P = await load("kit/permission");

/** Timers a test steps by hand. */
function clock() {
  let now = 0;
  let id = 0;
  const due = new Map();
  return {
    set: (fn, ms) => (due.set(++id, { at: now + ms, fn }), id),
    clear: (t) => due.delete(t),
    pending: () => due.size,
    async tick(ms) {
      const end = now + ms;
      for (;;) {
        const next = [...due.entries()].sort((a, b) => a[1].at - b[1].at)[0];
        if (!next || next[1].at > end) break;
        due.delete(next[0]);
        now = next[1].at;
        next[1].fn();
        // Let a read that answered at once settle before the next timer.
        for (let i = 0; i < 20; i++) await Promise.resolve();
      }
      now = end;
    },
  };
}
const settle = async () => {
  for (let i = 0; i < 20; i++) await Promise.resolve();
};

test("F2: the volumes poll asks every 3 seconds, one request at a time", async () => {
  assert.equal(X.VOLUMES_POLL_MS, 3000);
  const c = clock();
  const sent = [];
  let answer = null;
  const poll = X.volumesPoller({ read: (fresh) => (sent.push(fresh), new Promise((r) => (answer = r))), paused: () => false, timers: c });
  poll.start();
  await settle();
  assert.deepEqual(sent, [false], "the first poll goes out at once");
  await c.tick(10_000);
  assert.deepEqual(sent, [false], "a slow machine never has two out: the next poll waits for the answer");
  answer({});
  await settle();
  await c.tick(2_999);
  assert.equal(sent.length, 1, "the next poll is 3 seconds after the last answer");
  await c.tick(1);
  assert.equal(sent.length, 2);
  answer({});
  poll.stop();
  await settle();
  await c.tick(30_000);
  assert.equal(sent.length, 2, "stopped: nothing more is asked");
});

test("F2: none while the page is hidden or the machine is offline; asked again when it is back", async () => {
  const c = clock();
  const sent = [];
  let paused = true;
  const poll = X.volumesPoller({ read: async (fresh) => sent.push(fresh), paused: () => paused, timers: c });
  poll.start();
  await settle();
  await c.tick(9_000);
  assert.deepEqual(sent, [], "hidden or offline: no poll");
  paused = false;
  poll.poke();
  await settle();
  assert.deepEqual(sent, [false], "shown again: asked now, not at the next beat");
  poll.stop();
});

test("F2: Check again is the same read, fresh, sent once the poll out has answered", async () => {
  const c = clock();
  const sent = [];
  let answer = null;
  const poll = X.volumesPoller({ read: (fresh) => (sent.push(fresh), new Promise((r) => (answer = r))), paused: () => false, timers: c });
  poll.start();
  await settle();
  const checked = poll.check();
  await settle();
  assert.deepEqual(sent, [false], "never two at once");
  answer({ rev: 1 });
  await settle();
  assert.deepEqual(sent, [false, true], "then the fresh one");
  answer({ rev: 2 });
  assert.deepEqual(await checked, { rev: 2 }, "Check again answers with the fresh look");
  poll.stop();
  assert.equal(X.CHECK_AGAIN_MS, 15_000, "Checking waits at most 15 seconds");
});

test("F2: a drive that connects is announced by name; one that goes, too; a rev that starts again still diffs", () => {
  const home = { id: "vol:home", name: "Home", path: "/Users/a", kind: "home", status: "ready" };
  const usb = { id: "vol:usb-1a2b3c4d", name: "Backup", path: "/Volumes/Backup", kind: "removable", status: "ready" };
  const diff = X.diffVolumes([home], [home, usb]);
  assert.deepEqual(X.volumeNews(diff), ["Backup connected"]);
  assert.deepEqual(X.volumeNews(X.diffVolumes([home, usb], [home])), ["Backup disconnected"]);
  assert.equal(X.volumesMoved(7, 1), true, "a node that restarted counts from 1 again");
  assert.equal(X.volumesMoved(3, 3), false);
  // The same mount under another id is neither.
  assert.deepEqual(X.volumeNews(X.diffVolumes([usb], [{ ...usb, id: "vol:usb-ffff0000" }])), []);
});

test("F2: a path is cut in the middle, its last part kept whole", () => {
  assert.deepEqual(X.midParts("/Users/rowan/Projects/pill/notes.md"), { head: "/Users/rowan/Projects/pill", tail: "/notes.md" });
  assert.deepEqual(X.midParts("C:\\Users\\a\\file.txt"), { head: "C:\\Users\\a", tail: "\\file.txt" });
  assert.deepEqual(X.midParts("/"), { head: "", tail: "/" });
  assert.deepEqual(X.midParts("notes.md"), { head: "", tail: "notes.md" });
  const mid = code(read("files/MidPath.tsx"));
  assert.match(mid, /export function MidPath\(props: \{ path: string; class\?: string; "aria-hidden"\?: boolean \}\)/, "the prop API U5-C's MidPath shares");
  assert.match(mid, /const plain = \(\) => plainPath\(String\(props\.path \?\? ""\)\)/, "the whole path, plain, is its title");
  assert.match(mid, /title=\{plain\(\) \|\| undefined\}/);
  assert.match(mid, /class="u-mid-h"/);
  assert.match(mid, /class="u-mid-t"/);
  const css = read("design/files-explorer.css");
  assert.match(css, /\.u-mid-h \{[^}]*text-overflow: ellipsis/);
  assert.match(css, /\.u-mid-t \{[^}]*flex: none/);
});

test("F2: every location state reads as 7.6 says, through the one permission row's words", () => {
  const mac = { name: "Mac mini", os: "macos" };
  const usb = { id: "vol:usb", name: "Backup", path: "/Volumes/Backup", kind: "removable", status: "needs_permission", permission_kind: "macos_removable_volumes", permission_subject: "Ghostty" };
  const says = P.placeSays(X.placeOfVolume(usb), mac);
  assert.equal(says.word, "Needs access");
  assert.equal(says.text, "Allow Ghostty to read removable drives on Mac mini.", "names the machine and the program holding the grant");
  assert.deepEqual(says.steps, ["Open System Settings on Mac mini.", "Go to Privacy & Security, then Files and Folders.", "Under Ghostty, turn on Removable Volumes."]);
  assert.ok(!says.fault, "needing access is never red");
  assert.equal(says.press.label, "Check again");
  assert.equal(says.press.busy, "Checking");
  const gone = P.placeSays(X.placeOfVolume({ ...usb, status: "unmounted" }), mac);
  assert.equal(gone.line, "Backup is not connected");
  assert.equal(gone.text, "Plug it into Mac mini, then check again.");
  const bad = P.placeSays(X.placeOfVolume({ ...usb, status: "unreadable" }), mac);
  assert.equal(bad.word, "Can't be read");
  assert.equal(bad.fault, true, "the one place Files uses the fault colour");
  // Files' own words for the same drive agree with the shared row's.
  const t = X.troubleOf(usb, { name: "Backup", machine: "Mac mini", os: "macos" });
  assert.equal(t.sentence, says.text);
  assert.deepEqual(t.steps, says.steps);
  // macOS 27.3 has no switch for Full Disk Access: the Locations row, the folder's block and a failed read all say +.
  const disk = { ...usb, kind: "external", permission_kind: "macos_full_disk_access" };
  const at = { machine: "Mac mini", os: "macos", macos: "27.3", path: "/Volumes/Backup" };
  const row = X.driveSays(disk, { ...mac, macos: "27.3" });
  assert.equal(row.steps[2], "Click +, then choose Ghostty in Applications.");
  assert.ok(!row.steps.some((s) => s === "Turn on Ghostty."));
  assert.deepEqual(X.troubleOf(disk, { ...at, name: "Backup" }).steps, row.steps);
  assert.deepEqual(X.failureOf({ status: "needs_permission", permission_kind: disk.permission_kind, permission_subject: "Ghostty", volume_id: disk.id }, "x", { ...at, kept: [disk] }).trouble.steps, row.steps);
  // Home with guarded folders still opens, and says so.
  const home = { id: "vol:home", name: "Home", path: "/Users/a", kind: "home", status: "needs_permission", permission_kind: "macos_files_and_folders", denied: [{ path: "/Users/a/Desktop", permission_kind: "macos_files_and_folders" }, { path: "/Users/a/Documents", permission_kind: "macos_files_and_folders" }] };
  assert.equal(X.guardedHome(home), true);
  assert.equal(P.placeSays(X.placeOfVolume(home), mac).text, "Allow pill-node to read Desktop and Documents on Mac mini.");
  assert.equal(X.stateWord({ status: "ready" }), "");
  assert.equal(X.stateWord({ status: "unmounted" }), "Not connected");
  // A Linux machine never reads a macOS word.
  const linux = P.placeSays(X.placeOfVolume({ ...usb, permission_kind: "os_denied" }), { name: "nas", os: "linux" });
  assert.doesNotMatch(`${linux.text} ${linux.line} ${linux.steps.join(" ")}`, P.MAC_WORDS);
});

test("F2 and F8: Locations draw a drive that needs access on the shared permission row, and announce a new drive without moving focus", () => {
  const trouble = code(read("files/Trouble.tsx"));
  assert.match(trouble, /from "\.\.\/settings\/PermissionRow"/, "the one row Settings draws");
  assert.match(trouble, /says: driveSays\(v, machine, busy\)/, "its words from the one table");
  assert.match(trouble, /<PermissionList[^>]*full/, "Files' full form: the sentence and the steps");
  assert.match(trouble, /<PressPill label="Check again" busy="Checking"/);
  const locs = code(read("files/Locations.tsx"));
  assert.match(locs, /<DriveTrouble/);
  assert.match(locs, /data-fresh=/, "a new drive's row fades in");
  assert.match(locs, /toast\(words\)/, "a toast and its live region say it");
  assert.doesNotMatch(locs, /\.focus\(/, "focus does not move");
  assert.match(locs, /document\.hidden/, "paused while the page is hidden");
  assert.match(locs, /made\.online\(\)/, "paused while the machine is offline");
  assert.match(locs, /halted/, "an older hub or machine is not asked again on a timer");
  const css = read("design/files-explorer.css");
  assert.match(css, /\.fx-loc\[data-fresh="true"\] \{\s*animation: fx-in 280ms/, "fading in over 280ms (ruling 42)");
});

test("F2: the root is the kit's wide column on the desktop; the phone's has no large title and From threads as rows", () => {
  const files = code(read("files/Files.tsx"));
  assert.match(files, /<section class="u-page fx-page" data-layout="wide">/, "the 1200px column, not 760px");
  const root = code(read("files/FilesRoot.tsx"));
  for (const s of ["Locations", "Recent", "From threads", "Projects"]) assert.ok(root.includes(`title="${s}"`), s);
  assert.match(root, /props\.machines\.length > 1/, "the machine picker only with more than one machine");
  assert.match(root, /<Skeleton lines=\{5\} \/>/, "five skeleton lines while the root loads");
  assert.match(root, /class="fx-find-pill"/, "the phone's search field opens Go to file");
  assert.match(root, /<Row icon="i-bubble" name=\{[^}]+\} second=\{threadCardLine\(t\(\)\)\} chevron/, "a thread's title over what its folder holds");
  assert.match(root, /rootRecent\(recent\(\)\)/, "the six newest");
  assert.equal(X.ROOT_RECENT, 6);
});

test("F3: the split opens at a width of the pane, never of the window", () => {
  const files = code(read("files/Files.tsx"));
  assert.doesNotMatch(files, /matchMedia/, "no window query in Files");
  const css = read("design/files-explorer.css");
  assert.match(css, /\.fx \{\s*container: fx \/ inline-size;/, "a size container on the screen's root");
  assert.match(css, /@container fx \(min-width: 680px\) \{\s*\.fx-split\.on \{/, "a 1024px window (699px of pane) splits, a 900px one (575px) does not");
  assert.match(css, /@container fx \(max-width: 679\.98px\) \{\s*\.fx-split\.on > \.fx-list \{\s*display: none;/, "narrower: the reader in the list's place");
  assert.doesNotMatch(css, /@media \(max-width: ?600px\)/, "no window query for the phone: the shell's frame decides");
});

test("F3: a folder that reads again keeps its rows; no 'No machine is paired yet' before the machines have loaded", () => {
  const files = code(read("files/Files.tsx"));
  assert.match(files, /plan === "refresh" && was\s*\? \{ \.\.\.was, asked: path, loading: true, stale: false \}\s*: kept\s*\? \{ \.\.\.kept/, "the rows on screen, or the folder's kept rows, stay while it reads");
  assert.match(files, /<Show when=\{nodesLoaded\(\)\} fallback=\{<Skeleton lines=\{5\} \/>\}>\s*<Empty icon="i-laptop" title="No machine is paired yet"/);
  assert.match(files, /\{more\(\) \? "Reading" : "Show more"\}/, "pages of 200 with Show more");
  assert.match(files, /const PAGE = 200;/);
  for (const head of ["Name", "Size", "Modified"]) assert.ok(files.includes(`sortBy("${head.toLowerCase()}")`), head);
});

test("F3: the path bar: the location button, then the crumbs under the mount, on the kit's trail", () => {
  assert.match(code(read("files/Files.tsx")), /<Crumbs trail=\{pathAbove\(\)\} leaf=\{path\(\)\.at\(-1\)\?\.name\} label="Path"/);
  assert.deepEqual(
    X.crumbsUnder("/Volumes/Backup/Film/2024", "/Volumes/Backup").map((c) => c.name),
    ["Film", "2024"],
  );
  assert.deepEqual(X.crumbsUnder("/Volumes/Backup", "/Volumes/Backup"), [], "the location's own folder: the button alone");
  assert.equal(X.crumbsUnder("/srv/x", null).length, 3, "on no listed location, from the root");
  assert.equal(X.showsFilter(11, ""), false);
  assert.equal(X.showsFilter(12, ""), true, "a filter from 12 entries");
  assert.equal(X.showsFilter(3, "a"), true, "and while it holds words");
  assert.equal(X.emptyWords("", 0, false), "This folder is empty");
  assert.equal(X.emptyWords("", 2, false), "Only hidden files here. Turn on Hidden files to see them.");
  assert.equal(X.emptyWords("zz", 0, false), "Nothing here matches “zz”");
});

test("F4: the phone pushes Locations, a folder and a file, and Back returns from each", () => {
  const files = code(read("files/Files.tsx"));
  // The app's one Back (#31374): to where it was opened from, else up from a file to its folder.
  assert.match(files, /if \(f\) return \{ project: null, screen: \{ kind: "files", node: nodeId\(\), \.\.\.\(parentOf\(f\)/, "from a file to its folder");
  assert.match(files, /const back = \(\) => void goBack\(upPlace\(\)\);/);
  assert.match(files, /\.\.\.\(!toLoc && parent \? \{ path: parent \} : \{\}\)/, "from a location's folder to the root");
  assert.match(files, /class="fx-where-b" aria-haspopup="dialog"/, "the folder's name is a button: Where this folder is");
  assert.match(files, /<Sheet open=\{where\(\)\} title="Where this folder is"/);
  assert.match(files, /<Menu label="Sort and more"/);
  // The phone's file is the Deliverable Surface's Full screen (DL-2C, 11.3): Download and Copy path are in its own More.
  assert.match(files, /onCopyPath=\{\(\) => void copyPath\(s\.path\)\}/);
  assert.equal(X.folderLine("Backup", 12), "Backup, 12 items");
  assert.equal(X.folderLine("", 1), "1 item");
  assert.equal(X.folderLine("Home", 200, true), "Home, 200+ items");
  // The address names a folder or a file alike; a file opened is remembered as one.
  X.markFile("nod_1", "/srv/a.txt");
  assert.equal(X.isKnownFile("nod_1", "/srv/a.txt"), true);
  assert.equal(X.isKnownFile("nod_2", "/srv/a.txt"), false);
  assert.match(files, /notAFolder\(page\.error\)/, "a path that answers it is no folder opens in the reader");
});

test("F4, F7 and DL-2C: the reader's pane is the Deliverable Surface; the file sheet is retired (11.3, 2.5)", () => {
  assert.equal(existsSync(resolve(SRC, "files/FileSheet.tsx")), false, "the file-preview popup is gone, whole");
  const files = code(read("files/Files.tsx"));
  // A machine file that is a deliverable opens as that deliverable, with its thread (DL-2C follow-up R7, 11.3).
  assert.match(files, /<DeliverableView\s+target=\{match \? \{ kind: "deliverable", id: match\.id \} : \{ kind: "node", node: s\.node, path: s\.path \}\}/);
  assert.match(files, /placementIn = \(onPhone: boolean\): DeliverablePlacement => \(onPhone \? "mobile" :/, "the phone's file is its Full screen");
  assert.match(files, /placement=\{placementIn\(onPhone\)\}/);
  assert.match(files, /closeLabel="Close file"/);
  assert.match(files, /onCopyPath=/);
  assert.match(files, /\bstandalone\b/, "a file with no thread: Start thread");
  assert.doesNotMatch(files, /FileSheet/);
  assert.doesNotMatch(code(read("App.tsx")), /FileSheet/, "nothing mounts it");
  assert.doesNotMatch(code(read("files/threadFile.ts")), /\b(setSheet|sheet)\b\s*[(=,]/, "no sheet state is kept");
});

test("F5: Go to file asks 120ms after the last key, and only the latest answer is drawn", async () => {
  assert.equal(X.FIND_DEBOUNCE_MS, 120);
  const c = clock();
  let sent = 0;
  const d = X.debounced(() => sent++, X.FIND_DEBOUNCE_MS, c);
  d.call();
  await c.tick(100);
  d.call();
  await c.tick(119);
  assert.equal(sent, 0, "every key starts the wait again");
  await c.tick(1);
  assert.equal(sent, 1);
  d.call();
  d.cancel();
  await c.tick(500);
  assert.equal(sent, 1, "cleared: nothing sent");
  const n = X.latestOnly();
  const a = n.next();
  const b = n.next();
  assert.equal(n.isLatest(a), false, "an older answer is dropped");
  assert.equal(n.isLatest(b), true);
  const goto = code(read("files/GoTo.tsx"));
  assert.match(goto, /const later = debounced\(\(\) => void ask\(\)\);/);
  assert.match(goto, /if \(!got \|\| closed\) return;/, "the reads hand back null for an answer not the latest");
});

test("F5: Tab takes the first path hit that is not the path itself, one part at a time", () => {
  const hit = (path, kind = "file", via = "path") => ({ path, name: path.split("/").pop(), parent: "", kind, volume_id: null, thread_id: null, size: 0, modified: null, score: 0, name_matches: [], path_matches: [], via });
  const found = { path_jump: { path: "/Users/a/Pro", status: "not_found" }, hits: [hit("/Users/a/Projects", "folder"), hit("/Users/a/Proposal.md")] };
  assert.equal(X.tabTarget(found, "/Users/a/Pro", "/Users/a"), "/Users/a/Projects/", "a folder completes with its separator");
  assert.equal(X.tabTarget(found, "~/Pro", "/Users/a"), "~/Projects/", "typed from ~, it stays under ~");
  assert.equal(X.tabTarget(found, "/Users/a/Pro", "/Users/a", found.hits[1]), "/Users/a/Proposal.md", "the row the arrows are on");
  const self = { path_jump: { path: "/Users/a/Projects", status: "found", kind: "folder" }, hits: [hit("/Users/a/Projects", "folder"), hit("/Users/a/Projects/pill", "folder")] };
  assert.equal(X.tabTarget(self, "/Users/a/Projects", "/Users/a"), "/Users/a/Projects/pill/", "never the path itself");
  const alone = { path_jump: { path: "/Users/a/Projects", status: "found", kind: "folder" }, hits: [hit("/Users/a/Projects", "folder")] };
  assert.equal(X.tabTarget(alone, "/Users/a/Projects", "/Users/a"), "/Users/a/Projects/", "a found folder takes its separator");
  assert.equal(X.tabTarget(found, "proj", "/Users/a"), "", "a name is no path: Tab moves on");
  assert.equal(X.tabTarget({ path_jump: null, hits: [hit("/x", "file", "index")] }, "/x", "/"), "", "index hits are never completed to");
});

test("F5: every PathJump status shows its row; nothing found says what was searched", () => {
  const goto = code(read("files/GoTo.tsx"));
  assert.match(goto, /jump\.status !== "found" && jump\.status !== "not_found"/, "unmounted, needs_permission and unreadable: the trouble row");
  assert.match(goto, /<PressPill label="Check again" busy="Checking" onPress=\{\(\) => ask\(true\)\} \/>/, "Check again asks fresh");
  assert.match(goto, /title: "Go to path", whole: true/);
  const vols = [{ id: "vol:home", name: "Home", path: "/Users/a", kind: "home", status: "ready" }, { id: "vol:b", name: "Backup", path: "/Volumes/Backup", kind: "external", status: "ready" }];
  assert.deepEqual(X.nothingWords("budget", { path_jump: null, volumes_indexed: ["vol:home", "vol:b"] }, vols), {
    title: "Nothing found for “budget”",
    text: "Searched Home and Backup. To go anywhere else, type a path that starts with / or ~.",
  });
  assert.equal(X.nothingWords("/nope", { path_jump: { path: "/nope", status: "not_found" }, volumes_indexed: [] }, vols).title, "Nothing at that path");
  const unmounted = X.troubleOf({ status: "unmounted" }, { name: "Backup", machine: "Mac mini", os: "macos" });
  assert.equal(unmounted.title, "Backup is not connected");
  assert.equal(X.hitPlace({ path: "/Volumes/Backup/x.txt", volume_id: null }, vols), "Backup", "a hit's place by the longest mount");
  assert.equal(X.hitPlace({ path: "/x", volume_id: null }, vols, "Fix the build"), "Fix the build", "a thread's title stands in the place");
  assert.deepEqual(X.markedRuns("notes.md", [0, 1]), [{ text: "no", on: true }, { text: "tes.md", on: false }]);
});

test("F5: ⌘P anywhere on the desktop, Search in, recent files in the empty field, one warming find when it opens", () => {
  const goto = code(read("files/GoTo.tsx"));
  // Heard by the app, before the palette has come: it opens as it lands.
  const state = code(read("files/goToState.ts"));
  assert.match(state, /\(e\.metaKey \|\| e\.ctrlKey\) && !e\.altKey && !e\.shiftKey && e\.key\.toLowerCase\(\) === "p"/);
  assert.match(code(read("App.tsx")), /if \(!isGoToShortcut\(e\) \|\| phone\(\) \|\| sync\(\)\.gate\) return;/, "no shortcut on the phone or under the first sync");
  assert.match(goto, /aria-label="Search in"/);
  assert.match(goto, /\{ value: "", name: "All locations" \}/);
  assert.match(goto, /gotoRecent\(recent\(\)\)/);
  assert.match(goto, /filesOnNode\.find\(n, machine\(\), \{ query: "" \}\)/, "an empty find warms the index");
  assert.match(goto, /role=\{phoneNow\(\) \? undefined : "combobox"\}/);
  assert.match(goto, /role=\{phoneNow\(\) \? undefined : "listbox"\}/);
  assert.match(goto, /export function GoTo\(\): JSX\.Element/, "mounted once in App.tsx, beside the search palette");
  assert.match(state, /export function openGoTo\(/);
  assert.equal(X.GOTO_RECENT, 12);
  const css = read("design/files-explorer.css");
  assert.match(css, /\.fx-goto\[data-at="desk"\] \{\s*top: calc\(var\(--vv-top, 0px\) \+ 96px\);\s*left: 50%;\s*width: min\(640px/, "640px wide, 96px from the top (of what an iPad's keys leave, #22178)");
  assert.match(css, /\.fx-goto\[data-at="desk"\] \{[^}]*box-shadow: var\(--u-shadow-float\)/, "the one floating surface with a shadow");
});

test("F6: on the phone the field stays in view above the keyboard, and a hit ends in one thing", () => {
  const goto = code(read("files/GoTo.tsx"));
  assert.doesNotMatch(goto, /visualViewport/, "a screen never measures the keyboard itself (3.5)");
  assert.match(goto, /<Btn kind="quiet" class="fx-g-cancel" onClick=\{\(\) => closeGoTo\(\)\}>\s*Cancel/);
  // The phone's hit is one button; Show in folder is the desktop's (the file's own menu on the phone).
  assert.match(goto, /fallback=\{\s*<li class="fx-g-hit">\s*<button type="button" class="fx-g-open"/);
  const css = read("design/files-explorer.css");
  assert.match(css, /\.fx-goto\[data-at="phone"\] \.fx-g-clear \{[^}]*width: 36px;\s*height: 36px;/, "Clear at 36px inside the 44px field");
  assert.match(css, /\.fx-goto\[data-at="phone"\] \.fx-g-field \{\s*height: 44px;/);
});

test("F7: the reader keeps its 5,000 lines and says the limit in plain words", () => {
  assert.equal(X.READER_LINES, 5000);
  const text = Array.from({ length: 12_345 }, (_, i) => `line ${i + 1}`).join("\n");
  const cut = X.lineLimit(text);
  assert.equal(cut.cut, true);
  assert.equal(cut.total, 12_345);
  assert.equal(cut.words, "Showing the first 5,000 of 12,345 lines.");
  assert.equal(cut.text.split("\n").length - 1, 5000);
  assert.equal(X.allLinesWords(12_345), "Show all 12,345 lines");
  const short = X.lineLimit("a\nb\n");
  assert.deepEqual([short.cut, short.total, short.words], [false, 2, ""]);
  // The reader is the Deliverable Surface now: a file it can't find says so in the reader, its folder still listed.
  const files = code(read("files/Files.tsx"));
  assert.match(files, /fallback=\{\(why, retry, file\) => <ReaderTrouble why=\{why\}/);
  const explorer = code(read("files/explorer.ts"));
  assert.match(explorer, /title: "File not found", text: "It may have been moved or removed\."/);
  const css = read("design/files-explorer.css");
  assert.match(css, /\.fx-col \{\s*width: 100%;\s*max-width: calc\(var\(--u-read\) \+ var\(--u-gutter\) \* 2\);/);
});

test("F8: a screen reader pass: named controls and live regions across Files", () => {
  const files = code(read("files/Files.tsx"));
  assert.match(files, /<Crumbs [^>]*label="Path"/);
  assert.match(files, /aria-label="Files and folders"/);
  assert.equal((files.match(/closeLabel="Close file"/g) ?? []).length, 2, "the reader's bar closes the file, and the bar that stands in for it");
  assert.match(files, /<p class="sr" role="status" aria-live="polite">\s*\{slow\(\) && listing\(\)\?\.loading && !listing\(\)\?\.entries\.length \? `Reading \$\{folderName\(\)\}` : ""\}/, "a folder being read is said after 300ms, in a region already on the page");
  const goto = code(read("files/GoTo.tsx"));
  assert.match(goto, /<p class="sr" role="status" aria-live="polite">\s*\{said\(\)\}/, "results counted out loud");
  assert.match(goto, /aria-label=\{`Show \$\{hit\(\)\.name\} in its folder`\}/);
  assert.match(goto, /<DialogTitle class="sr">Go to file<\/DialogTitle>/);
  const surface = code(read("deliverables/DeliverableSurface.tsx"));
  assert.match(surface, /<FileLead[\s\S]{0,160}?closeLabel=\{props\.closeLabel\}/, "Close file, named");
  assert.match(code(read("deliverables/FileSteps.tsx")), /const label = \(\) => props\.label \?\? "Close";/);
  assert.match(surface, /aria-label=\{props\.deliverable\.name\}/, "the file's section is named for it");
  const locs = code(read("files/Locations.tsx"));
  assert.match(locs, /aria-label="Locations"/);
});

test("Show in folder: the row is brought into view once its folder is drawn, taken once", () => {
  X.setReveal("nod_1", "/srv/a/b.txt");
  assert.equal(X.takeReveal("nod_1", "/srv/other"), null, "another folder: kept for its own");
  assert.equal(X.takeReveal("nod_1", "/srv/a"), "/srv/a/b.txt");
  assert.equal(X.takeReveal("nod_1", "/srv/a"), null, "taken once");
});

// ------------------------------------------------------------------ Step 4 fix round (Review 1, #10587)

test("P1-1: pokes never multiply the poll: one timer pending and one read per 3 seconds, however often it is poked", async () => {
  const c = clock();
  const sent = [];
  const poll = X.volumesPoller({ read: async (fresh) => sent.push(fresh), paused: () => false, timers: c });
  poll.start();
  await settle();
  assert.equal(sent.length, 1);
  assert.equal(c.pending(), 1);
  // Twenty times the page shown again, or the machine back online.
  for (let i = 0; i < 20; i++) {
    poll.poke();
    await settle();
  }
  assert.equal(c.pending(), 1, "one timer, not twenty-one chains");
  assert.equal(poll.pending(), 1);
  const before = sent.length;
  await c.tick(60_000);
  assert.equal(sent.length - before, 20, "a minute is twenty polls, one every 3 seconds");
  assert.equal(c.pending(), 1);
  // Check again in the middle of a beat starts the beat again, still one timer.
  await poll.check();
  await settle();
  assert.equal(c.pending(), 1);
  poll.stop();
  assert.equal(c.pending(), 0, "stopped: no timer left");
  assert.equal(poll.pending(), 0);
});

test("P1-1: a poke while a read is out, or while paused, sends nothing and adds no timer", async () => {
  const c = clock();
  let answer = null;
  let paused = false;
  const sent = [];
  const poll = X.volumesPoller({ read: (fresh) => (sent.push(fresh), new Promise((r) => (answer = r))), paused: () => paused, timers: c });
  poll.start();
  await settle();
  poll.poke();
  poll.poke();
  await settle();
  assert.deepEqual(sent, [false], "single flight");
  answer({});
  await settle();
  assert.equal(c.pending(), 1);
  paused = true;
  poll.poke();
  await settle();
  assert.equal(c.pending(), 1);
  assert.equal(sent.length, 1);
  poll.stop();
});

test("P1-2: the location just chosen in Search in is the one the next request asks for", async () => {
  const asked = [];
  const asks = X.gotoAsks(async (a) => (asked.push(a), { hits: [] }));
  await asks.ask("budget");
  asks.setScope("vol:usb-1");
  await asks.ask("budget");
  asks.setScope("");
  await asks.ask("budget", true);
  assert.deepEqual(asked, [
    { query: "budget", volume: null, fresh: false },
    { query: "budget", volume: "vol:usb-1", fresh: false },
    { query: "budget", volume: null, fresh: true },
  ]);
  assert.equal(asks.scope(), "");
});

test("P2-1: an answer still out when the field is emptied, or overtaken by a newer request, is dropped", async () => {
  const waiting = [];
  const asks = X.gotoAsks((a) => new Promise((r) => waiting.push(() => r({ for: a.query }))));
  const foo = asks.ask("foo");
  asks.clear();
  waiting.shift()();
  assert.equal(await foo, null, "the field was cleared: Recent stays");
  assert.equal(asks.last("foo"), null, "and Tab has nothing to complete from");
  const a = asks.ask("/Users/a/Pro");
  const b = asks.ask("/Users/a/Proj");
  waiting.shift()();
  waiting.shift()();
  assert.equal(await a, null, "an older request's answer");
  assert.deepEqual(await b, { query: "/Users/a/Proj", answer: { for: "/Users/a/Proj" } });
  assert.deepEqual(asks.last("/Users/a/Proj"), { for: "/Users/a/Proj" });
  assert.equal(asks.last("/Users/a/Proje"), null, "Tab completes only from an answer to what the field holds");
  assert.equal(asks.waiting("/Users/a/Proje"), true, "Enter before the answer waits for it");
  assert.equal(asks.waiting("/Users/a/Proj"), false);
  assert.equal(await asks.ask("   "), null, "an empty field asks nothing");
  const goto = code(read("files/GoTo.tsx"));
  assert.match(goto, /asks\.setScope\(v\);/, "Search in writes the choice where the request reads it");
  assert.match(goto, /if \(!q\) \{\s*asks\.clear\(\);/);
  assert.match(goto, /const got = asks\.last\(q\);/);
  assert.match(goto, /if \(!\(input\?\.value \?\? query\(\)\)\.trim\(\)\) void filesOnNode\.find\(n, machine\(\), \{ query: "" \}\);/, "the warming find goes out only while the field is empty");
});

test("P2-2: a folder macOS guards is named as itself, never Home or the file", () => {
  const home = { id: "vol:home", name: "Home", path: "/Users/ana", kind: "home", status: "needs_permission", permission_kind: "macos_files_and_folders", denied: [{ path: "/Users/ana/Documents", permission_kind: "macos_files_and_folders" }] };
  const vols = [home, { id: "vol:b", name: "Backup", path: "/Volumes/Backup", kind: "external", status: "ready" }];
  assert.equal(X.guardedFolder("/Users/ana/Documents/a/b.txt", vols), "/Users/ana/Documents");
  assert.equal(X.guardedFolder("/Users/ana/Desktop/x", vols), "/Users/ana/Desktop", "not listed: the first folder under Home");
  assert.equal(X.guardedFolder("/Users/ana", vols), null);
  assert.equal(X.guardedFolder("/Volumes/Backup/x", vols), null);
  const failed = X.failureOf({ status: "needs_permission", permission_kind: "macos_files_and_folders", permission_subject: "Ghostty" }, "/Users/ana/Documents/a: operation not permitted", { machine: "Mac mini", os: "macos", path: "/Users/ana/Documents/a", kept: vols });
  assert.equal(failed.trouble.title, "Documents needs access");
  assert.equal(failed.trouble.sentence, "Allow Ghostty to read Documents on Mac mini.");
  assert.equal(failed.trouble.steps[2], "Under Ghostty, turn on Documents.");
  const goto = code(read("files/GoTo.tsx"));
  assert.match(goto, /guardedFolder\(jump\.path, vols\(\)\)/, "Go to file's trouble row names it the same way");
});

test("F8 parity: a drive reads the same in its Locations row and its folder's block, for every kind and system", () => {
  const usb = { id: "vol:u", name: "Backup", path: "/Volumes/Backup", kind: "external", status: "needs_permission" };
  const cases = [
    [{ ...usb }, "macos", "no permission kind"],
    [{ ...usb, permission_kind: "os_denied" }, "macos", "os_denied on a Mac"],
    [{ ...usb, permission_kind: "macos_removable_volumes" }, "linux", "a macOS kind on Linux"],
    [{ ...usb, name: "D:", path: "D:\\", permission_kind: "macos_full_disk_access" }, "windows", "Windows"],
    [{ ...usb, name: "D:", path: "D:\\" }, "windows", "Windows, no kind"],
    [{ ...usb, permission_kind: "macos_new_thing", hint: "allow it in Settings → Privacy, then retry" }, "macos", "a kind from a newer node: its hint"],
    [{ ...usb, permission_kind: "tccd_interrupted" }, "macos", "tccd"],
    [{ ...usb, status: "unreadable", kind: "network" }, "macos", "a network drive that did not answer"],
    [{ ...usb, status: "unmounted" }, "linux", "not connected"],
  ];
  for (const [v, os, what] of cases) {
    const row = X.driveSays(v, { name: "Studio", os });
    const block = X.troubleOf(v, { name: v.name, machine: "Studio", os, path: v.path });
    assert.equal(block.sentence, row.text, what);
    assert.deepEqual(block.steps, row.steps, what);
    if (os !== "macos") assert.doesNotMatch(`${row.text} ${row.steps.join(" ")}`, P.MAC_WORDS, `${what}: no macOS word`);
  }
  assert.equal(X.driveSays({ ...usb, permission_kind: "macos_new_thing", hint: "allow it in Settings → Privacy, then retry" }, { name: "Studio", os: "macos" }).text, "Allow it in Settings, then Privacy, then check again.");
});

test("P1-3: the phone's reader is a column: the file takes the rest, and Start thread ends it at the bottom", () => {
  const css = read("design/files-explorer.css");
  assert.match(css, /\.fx-r \{\s*display: flex;\s*flex-direction: column;/);
  assert.match(css, /\.fx-r > \.fx-r-body \{\s*flex: 1 1 0;\s*\}/, "the body takes what is left, whatever is drawn above it");
  assert.match(css, /\.fx-r-body \{\s*min-width: 0;\s*min-height: 0;\s*overflow: auto;/, "and scrolls inside it");
  assert.match(css, /html\[data-u-at="phone"\] \.fx-r\.phone > \.u-phone-foot \{\s*position: static;\s*margin-inline: 0;/, "never wider than the screen");
  assert.doesNotMatch(css, /grid-template-rows: auto auto minmax\(0, 1fr\) auto/, "no grid track the conditional parts could shift");
});

test("P2-4 and P2-5: the sheet takes the shell's keyboard height; nothing is hover-only under a finger; no part writes 32px", () => {
  const css = read("design/files-explorer.css");
  assert.match(css, /\.fx-goto\[data-at="phone"\] \{\s*height: var\(--app-h, min\(100%, 100dvh\)\);/);
  assert.match(css, /@media \(any-hover: none\), \(pointer: coarse\) \{\s*\.fx-g-show \{\s*opacity: 1;\s*width: var\(--u-tap\);\s*height: var\(--u-tap\);/);
  assert.doesNotMatch(css, /(?<![-\w])height: 32px;/, "rows and controls take --u-row and --u-tap");
  assert.doesNotMatch(css, /line-height: 32px;/);
});

test("minors: the reader's audio, one history entry when a file closes, Check again's timer let go", () => {
  const files = code(read("files/Files.tsx"));
  const links = code(read("files/fileLinks.ts"));
  for (const x of ["mp3", "m4a", "wav", "ogg", "flac"]) assert.match(links, new RegExp(`${x}: \\{ kind: "audio"`), x);
  assert.match(files, /if \(back\?\.screen\.kind === "files" && back\.screen\.node === nodeId\(\) && plainPath\(back\.screen\.path \?\? ""\) === plainPath\(dir \?\? ""\)\) goBack\(back\);/);
  assert.match(files, /onSettled\(\(\) => \(\) => clearTimeout\(againTimer\)\);/);
  assert.match(files, /const forced = forceNext && /, "Check again forces one read, not every read after it");
  assert.match(files, /forceNext = false;/);
  assert.match(files, /slowTimer = setTimeout\(\(\) => setSlow\(true\), 300\);/, "the skeleton after 300ms");
  const goto = code(read("files/GoTo.tsx"));
  assert.match(goto, /aria-expanded=\{phoneNow\(\) \? undefined : shown\(\)\.length > 0 \? "true" : "false"\}/);
  assert.match(goto, /aria-controls=\{!phoneNow\(\) && shown\(\)\.length > 0 \? "fx-g-list" : undefined\}/);
  assert.match(goto, /<Match when=\{machines\(\)\.length === 0\}>\s*<Empty icon="i-laptop" title="No machine is paired yet"/);
  assert.match(goto, /jumpFolder\(found\(\)\?\.path_jump\)/, "the \"In {folder}\" heading from the path asked for");
  assert.doesNotMatch(goto, /const phoneNow = phone\(\);/, "no frame kept in a variable");
});
