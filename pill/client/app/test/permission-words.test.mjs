// The permission row's words (UNIFIED_SPEC 5.1; rulings 17 and 18): every `permission_kind` has its word, its short
// line, its full sentence and its steps; a place and computer use each read their own vocabulary; and a Linux or
// Windows machine never reads a macOS word. Pure: `kit/permission.ts`, read with no page.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const perm = await load("kit/permission");

const MAC = { name: "Mac Studio", os: "macos" };
const LINUX = { name: "build-box", os: "linux" };
const WIN = { name: "Desk PC", os: "windows" };

test("ruling 17: each permission_kind has its word, its short line, its full sentence and its steps", () => {
  const drive = { name: "Projects SSD", kind: "external", status: "needs_permission", path: "/Volumes/Projects SSD", permission_subject: "Ghostty" };
  const rem = perm.placeSays({ ...drive, kind: "removable", permission_kind: "macos_removable_volumes" }, MAC);
  assert.equal(rem.word, "Needs access");
  assert.equal(rem.stands, true);
  assert.equal(rem.icon, "i-lock");
  assert.equal(rem.fault, undefined, "needing access is never red");
  assert.equal(rem.text, "Allow Ghostty to read removable drives on Mac Studio.");
  assert.deepEqual(rem.steps, ["Open System Settings on Mac Studio.", "Go to Privacy & Security, then Files and Folders.", "Under Ghostty, turn on Removable Volumes."]);
  assert.equal(rem.line, "Turn on Removable Volumes under Files and Folders to let Pill read this drive");
  assert.deepEqual(rem.press, { label: "Check again", name: "Check Projects SSD again", busy: "Checking" });

  const fda = perm.placeSays({ ...drive, permission_kind: "macos_full_disk_access" }, MAC);
  assert.equal(fda.text, "Give Ghostty Full Disk Access on Mac Studio.");
  assert.deepEqual(fda.steps, ["Open System Settings on Mac Studio.", "Go to Privacy & Security, then Full Disk Access.", "Turn on Ghostty."]);
  assert.equal(fda.byHand, undefined);

  // macOS 27.3 has no switch: the app is added with +, in the setup guide's words, after the step that gets there.
  for (const macos of ["27.3", "27.10", "28.0"]) {
    const added = perm.placeSays({ ...drive, permission_kind: "macos_full_disk_access" }, { ...MAC, macos });
    assert.deepEqual(added.steps, ["Open System Settings on Mac Studio.", "Go to Privacy & Security, then Full Disk Access.", "Click +, then choose Ghostty in Applications.", "Click Bypass System Protections.", "Click OK beside each item, then Turn On."], macos);
    assert.deepEqual(added.steps.slice(2), perm.overrideSteps("full_disk_access", macos, "Ghostty").slice(1), "one set of words with the setup guide");
    assert.equal(added.byHand, true);
    assert.equal(added.text, fda.text);
    assert.equal(added.line, "Allow Full Disk Access to let Pill read it", "no switch is named that is not there");
  }
  assert.deepEqual(perm.placeSays({ ...drive, permission_kind: "macos_full_disk_access" }, { ...MAC, macos: "27.2" }), fda, "27.2 still has the switch");
  const files = perm.placeSays({ ...drive, kind: "removable", permission_kind: "macos_removable_volumes" }, { ...MAC, macos: "27.3" });
  assert.deepEqual(files, rem, "Files and Folders did not change in 27.3");

  const home = perm.placeSays({ name: "Home", kind: "home", status: "needs_permission", path: "/Users/sam", permission_kind: "macos_files_and_folders", denied: [{ path: "/Users/sam/Desktop" }, { path: "/Users/sam/Documents" }, { path: "/Users/sam/Downloads" }] }, MAC);
  assert.equal(home.text, "Allow pill-node to read Desktop, Documents and Downloads on Mac Studio.", "no subject reported: the node's own program");
  assert.equal(home.line, "Turn on Desktop, Documents and Downloads under Files and Folders to let Pill read it");

  // tccd_interrupted reads "Needs access" in both places (ruling 17).
  const tcc = perm.placeSays({ ...drive, permission_kind: "tccd_interrupted" }, MAC);
  assert.equal(tcc.word, "Needs access");
  assert.equal(tcc.text, "macOS did not say whether this can be read. Check again. If it keeps happening, restart Mac Studio.");
  assert.deepEqual(tcc.steps, []);

  const denied = perm.placeSays({ ...drive, permission_kind: "os_denied" }, MAC);
  assert.equal(denied.word, "Needs access");
  assert.match(denied.text, /^The account Pill runs under on Mac Studio is not allowed to read \/Volumes\/Projects SSD\./);
});

test("ruling 18: a place reads Allowed, Needs access, Can't be read, Not connected, and Checking while asked again", () => {
  const ok = perm.placeSays({ name: "Home", kind: "home", status: "ready" }, MAC);
  assert.equal(ok.word, "Allowed");
  assert.equal(ok.stands, false);
  assert.equal(ok.icon, "i-home");
  assert.equal(ok.line, "Home folder");
  assert.equal(ok.press, undefined, "a place that can be read has no pill");

  const gone = perm.placeSays({ name: "Card", kind: "removable", status: "unmounted" }, MAC);
  assert.equal(gone.word, "Not connected");
  assert.equal(gone.icon, "i-plug");
  assert.equal(gone.text, "Plug it into Mac Studio, then check again.");

  const bad = perm.placeSays({ name: "NAS", kind: "network", status: "unreadable" }, MAC);
  assert.equal(bad.word, "Can't be read");
  assert.equal(bad.fault, true, "the one place Files uses the fault colour");
  assert.equal(bad.text, "NAS did not answer. Check the network on Mac Studio, then check again.");

  const busy = perm.placeSays({ name: "NAS", kind: "network", status: "unreadable", busy: true }, MAC);
  assert.equal(busy.word, "Checking");
  assert.equal(busy.stands, false);
  assert.deepEqual(busy.steps, [], "it had none");
  // Asked again, a drive keeps the steps it had: they never fold away under the press.
  for (const macos of ["27.2", "27.3"]) {
    const locked = { name: "Archive", kind: "external", status: "needs_permission", permission_kind: "macos_full_disk_access", permission_subject: "Pill" };
    const asked = perm.placeSays({ ...locked, busy: true }, { ...MAC, macos });
    assert.equal(asked.word, "Checking");
    assert.ok(asked.steps.length > 1);
    assert.deepEqual(asked.steps, perm.placeSays(locked, { ...MAC, macos }).steps, macos);
  }

  assert.equal(perm.placeIcon("internal"), "i-drive");
  assert.equal(perm.placeIcon("removable"), "i-usb");
  assert.equal(perm.placeIcon("network"), "i-netdrive");
  assert.equal(perm.placeKindWords("internal", "macos"), "This Mac's disk");
  assert.equal(perm.placeKindWords("internal", "windows"), "System drive");
  assert.equal(perm.placeKindWords("internal", "linux"), "System disk");
});

test("a Linux or Windows machine never reads a macOS word", () => {
  const kinds = ["macos_removable_volumes", "macos_full_disk_access", "macos_files_and_folders", "os_denied", "tccd_interrupted", null];
  for (const m of [LINUX, WIN]) {
    for (const k of kinds) {
      for (const status of ["needs_permission", "unreadable", "unmounted", "ready"]) {
        const s = perm.placeSays({ name: "data", kind: "external", status, path: "/mnt/data", permission_kind: k, permission_subject: "Terminal" }, m);
        for (const words of [s.word, s.line, s.text, ...s.steps]) assert.doesNotMatch(words, perm.MAC_WORDS, `${m.os} ${k} ${status}: ${words}`);
        assert.deepEqual(s.steps, []);
      }
    }
    assert.equal(perm.leadLine(m, "Terminal"), "");
    for (const id of Object.keys(perm.CUA_PERMISSIONS)) {
      for (const state of ["granted", "denied", "unknown", "restart"]) {
        const s = perm.cuaSays({ id, state }, m);
        if (!s) continue;
        for (const words of [s.word, s.line, s.press?.label ?? "", s.press?.name ?? ""]) assert.doesNotMatch(words, perm.MAC_WORDS, `${m.os} ${id} ${state}: ${words}`);
      }
    }
  }
  // Linux lists no computer use permission at all; Windows only its own two.
  assert.equal(perm.cuaSays({ id: "accessibility", state: "denied" }, LINUX), null);
  assert.equal(perm.cuaSays({ id: "accessibility", state: "denied" }, WIN), null);
  assert.equal(perm.cuaSays({ id: "desktop_session", state: "granted" }, WIN).word, "Signed in");
  assert.equal(perm.cuaSays({ id: "desktop_session", state: "denied" }, WIN).word, "Not found");
  assert.equal(perm.cuaSays({ id: "administrator_apps", state: "denied" }, WIN).word, "Not granted");
});

test("ruling 18: computer use reads Granted, Needed, Not granted, Checking, Restart required, and its pill answers a press", () => {
  assert.equal(perm.cuaSays({ id: "accessibility", state: "granted" }, MAC).word, "Granted");
  const need = perm.cuaSays({ id: "accessibility", state: "denied" }, MAC);
  assert.equal(need.word, "Needed");
  assert.equal(need.stands, true);
  assert.deepEqual(need.press, { label: "Open System Settings", name: "Open System Settings for Accessibility", after: "Opened" });
  assert.equal(perm.cuaSays({ id: "accessibility", state: "denied" }, MAC, false).stands, false, "with computer use off nothing stands in the way");
  assert.equal(perm.cuaSays({ id: "screen_recording", state: "unknown" }, MAC).word, "Checking");
  assert.equal(perm.cuaSays({ id: "screen_recording", state: "restart" }, MAC).word, "Restart required");
  const auto = perm.cuaSays({ id: "automation", state: "unknown" }, MAC);
  assert.equal(auto.word, "Not granted");
  assert.equal(auto.stands, false);
  assert.deepEqual(auto.press, { label: "Allow", name: "Allow Automation", after: "Asked" });
  assert.equal(perm.cuaSays({ id: "automation", state: "denied" }, MAC).press.label, "Open System Settings", "asked once already: System Settings");
  assert.equal(perm.cuaSays({ id: "desktop_session", state: "denied" }, MAC), null, "a Windows permission is not listed on a Mac");
  assert.equal(perm.cuaSays({ id: "nope", state: "denied" }, MAC), null);
  // No permission row word is ever in the fault colour.
  for (const id of Object.keys(perm.CUA_PERMISSIONS)) for (const state of ["granted", "denied", "unknown", "restart"]) assert.notEqual(perm.cuaSays({ id, state }, MAC)?.fault, true);
});

test("the line under a permission list's title names the program the machine reports", () => {
  assert.equal(perm.leadLine({ ...MAC, here: true }, "Ghostty"), "In System Settings, turn on Ghostty.");
  assert.equal(perm.leadLine(MAC, "Ghostty"), "In System Settings on Mac Studio, turn on Ghostty.");
  assert.equal(perm.leadLine(MAC, ""), "System Settings opens on Mac Studio.");
  // A node run as a standalone program (outside any app) is listed by its own name.
  assert.equal(perm.leadLine(MAC, "pill-node"), "In System Settings on Mac Studio, turn on pill-node.");
  assert.equal(perm.leadLine({ ...MAC, here: true }, "pill-node"), "In System Settings, turn on pill-node.");
  assert.equal(perm.leadLine(LINUX, "pill-node"), "", "never a System Settings line off a Mac");
});
