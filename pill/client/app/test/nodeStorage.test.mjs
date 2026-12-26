// A machine's Storage and Disk cleanup (Settings, Places), the parts that need no page: `settings/nodeStorageModel.ts`,
// its bounds held to the hub's own (`pill/crates/proto/src/storage.rs`), and `settings/NodeStorage.tsx` and its sheet
// read as text for the ledger's rules. The pages themselves are drawn and measured by nodeStorage-shots.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const source = (path) => readFileSync(resolve(HERE, "../src", path), "utf8");
const RS = readFileSync(resolve(HERE, "../../../crates/proto/src/storage.rs"), "utf8");
const NODE = readFileSync(resolve(HERE, "../../../crates/node/src/retention.rs"), "utf8");
const M = await load("settings/nodeStorageModel");

const MB = 1024 ** 2;
const GB = 1024 ** 3;
const REPORT = {
  measured_at: 1000, automatic_enabled: true, total_bytes: 20 * GB, reclaimable_bytes: 3 * GB, disk_free_bytes: 200 * GB, disk_total_bytes: 1000 * GB,
  threads_bytes: 2 * GB, thread_dirs: 12, worktrees_bytes: 6 * GB, worktrees: 4, engine_bytes: GB, database_bytes: GB, other_bytes: 2 * GB,
  harnesses: [
    { harness: "codex", bytes: 2 * GB, sessions: 40, cap_bytes: 4 * GB, over_cap_bytes: 0 },
    { harness: "pi", bytes: 0, sessions: 0, cap_bytes: 4 * GB, over_cap_bytes: 0 },
    { harness: "claude-code", bytes: 6 * GB, sessions: 1204, cap_bytes: 4 * GB, over_cap_bytes: 2 * GB },
  ],
  last_sweep: { at: 900, dry_run: false, bytes_freed: 1.4 * GB, errors: 0 }, last_error: null,
};
const limit = (field) => M.LIMITS.find((l) => l.field === field);

test("a report: none until the machine has said one, and read whole whatever is left out or is no number", () => {
  for (const none of [undefined, null, "", 0]) assert.equal(M.reportOf(none), null);
  const bare = M.reportOf({});
  assert.deepEqual([bare.total, bare.threads, bare.harnesses, bare.sweep, bare.error, bare.automatic], [0, 0, [], null, "", true]);
  const odd = M.reportOf({ total_bytes: NaN, other_bytes: -5, engine_bytes: "9", harnesses: [null, { harness: "codex", bytes: Infinity, sessions: 1 }] });
  assert.deepEqual([odd.total, odd.other, odd.engine], [0, 0, 0]);
  assert.deepEqual(odd.harnesses.map((h) => [h.id, h.bytes]), [["codex", 0]]);
  const r = M.reportOf(REPORT);
  assert.equal(r.threads, 8 * GB, "the threads' folders and their worktrees");
  assert.deepEqual(r.harnesses.map((h) => [h.name, h.over]), [["Claude Code", 2 * GB], ["Codex", 0]], "the largest first, an empty one left out");
  assert.equal(M.reportOf({ ...REPORT, last_error: " 3 could not be removed " }).error, "3 could not be removed");
});

test("the bar's parts: in one order, their shares a whole; nothing held is no share, never NaN", () => {
  const parts = M.partsOf(M.reportOf(REPORT));
  assert.deepEqual(parts.map((p) => [p.name, p.bytes / GB]), [["Threads & worktrees", 8], ["Harness sessions", 8], ["Engine & database", 2], ["Other", 2]]);
  assert.ok(Math.abs(parts.reduce((a, p) => a + p.percent, 0) - 100) < 1e-9);
  assert.deepEqual(M.partsOf(M.reportOf({})).map((p) => p.percent), [0, 0, 0, 0]);
});

test("the cap said once for every harness, none where there is none, each its own only where they differ", () => {
  const caps = (...of) => M.sharedCap(of.map((cap) => ({ id: "x", name: "X", bytes: 1, sessions: 1, cap, over: 0 })));
  assert.equal(M.sharedCap(M.reportOf(REPORT).harnesses), 4 * GB);
  assert.deepEqual([caps(), caps(0, 0), caps(GB), caps(GB, 2 * GB), caps(0, GB)], [0, 0, GB, null, null]);
});

test("the cap set here holds at once, over a report measured under another; with none set or said, the report's own", () => {
  const r = M.reportOf(REPORT);
  const by = (mb) => M.effectiveHarnesses(r.harnesses, mb === undefined ? {} : M.retentionOf({ harness_max_mb: mb }));
  const said = (mb) => by(mb).map((h) => [h.id, h.cap / GB, h.over / GB]);
  assert.deepEqual(said(undefined), [["claude-code", 4, 2], ["codex", 4, 0]], "nothing set: as the machine said");
  assert.deepEqual(said(16 * 1024), [["claude-code", 16, 0], ["codex", 16, 0]], "raised: nothing is over it");
  assert.deepEqual(said(1024), [["claude-code", 1, 5], ["codex", 1, 1]], "lowered: over by what it holds past it");
  assert.deepEqual(said(6 * 1024), [["claude-code", 6, 0], ["codex", 6, 0]], "at it is within it");
  assert.deepEqual(said(0), [["claude-code", 0, 0], ["codex", 0, 0]], "No cap");
  assert.equal(M.sharedCap(by(16 * 1024)), 16 * GB);
  assert.equal(M.sharedCap(by(0)), 0);
  // A report whose harnesses were held to different caps is held to the one set here.
  const mixed = [{ ...r.harnesses[0], cap: GB }, { ...r.harnesses[1], cap: 0 }];
  assert.equal(M.sharedCap(mixed), null);
  assert.equal(M.sharedCap(M.effectiveHarnesses(mixed, { harness_max_mb: 8192 })), 8 * GB);
  assert.deepEqual(r.harnesses.map((h) => h.cap / GB), [4, 4], "the report itself is left as it was");
  assert.deepEqual(M.effectiveHarnesses([], { harness_max_mb: 0 }), []);
});

test("a cap given back is the machine's own at once, over a report still measured under the one cleared", () => {
  // Measured under a cap of 2 GB set here, said again unmeasured as it is cleared; the machine's own is 8 GB.
  const was = { harnesses: [{ harness: "claude-code", bytes: Math.round(7.2 * GB), sessions: 9, cap_bytes: 2 * GB, over_cap_bytes: Math.round(5.2 * GB), pinned_bytes: GB, reclaimable_bytes: 2 * GB }] };
  const by = (defaults, set = {}) => {
    const r = M.reportOf({ ...was, defaults });
    const [h] = M.effectiveHarnesses(r.harnesses, M.retentionOf(set), r.defaults);
    return [h.cap / GB, h.over, h.reclaimable, M.heldFacts(h)];
  };
  assert.deepEqual(by({ harness_max_mb: 8192 }), [8, 0, null, []]);
  assert.deepEqual(by({ harness_max_mb: 0 }), [0, 0, null, []], "the machine's own is no cap");
  assert.deepEqual(by({ harness_max_mb: 4096 }), [4, Math.round(7.2 * GB) - 4 * GB, null, ["In use 1 GB"]], "still past it: what would go is not known until the next measure");
  assert.deepEqual(by({ harness_max_mb: 2048 }), [2, Math.round(5.2 * GB), 2 * GB, ["In use 1 GB", "Reclaimable 2 GB"]], "the same cap: all of it stands");
  assert.deepEqual(by({ harness_max_mb: 8192 }, { harness_max_mb: 2048 })[0], 2, "one set here wins over it");
  assert.deepEqual(by(undefined), [2, Math.round(5.2 * GB), 2 * GB, ["In use 1 GB", "Reclaimable 2 GB"]], "a machine that did not say: as it reported");
  assert.match(source("settings/NodeStorage.tsx"), /effectiveHarnesses\(r\(\)\.harnesses, props\.set, r\(\)\.defaults\)/, "the page passes what the machine said");
});

test("a harness past its cap says why: what its threads go on from, and what a cleanup would take; never a figure it was not told", () => {
  const of = (more, set = {}) => M.effectiveHarnesses(M.reportOf({ harnesses: [{ harness: "antigravity", bytes: 17 * GB, sessions: 386, cap_bytes: 4 * GB, over_cap_bytes: 13 * GB, ...more }] }).harnesses, set)[0];
  const said = (more, set) => M.heldFacts(of(more, set));
  const told = { pinned_bytes: 16.9 * GB, reclaimable_bytes: 13 * MB };
  assert.deepEqual(said(told), ["In use 17 GB", "Reclaimable 13 MB"]);
  assert.deepEqual(said({ pinned_bytes: 0, reclaimable_bytes: 0 }), ["In use 0 B", "Reclaimable 0 B"], "nothing is told, and is not the same as not told");
  assert.deepEqual(said({}), [], "a machine from before it said");
  assert.deepEqual(said({ pinned_bytes: null, reclaimable_bytes: null }), []);
  assert.deepEqual(said({ ...told, bytes: 3 * GB, over_cap_bytes: 0 }), [], "within its cap there is nothing to explain");
  // Under a cap set since the measure, what a cleanup would take is not known until the next.
  assert.deepEqual(said(told, { harness_max_mb: 2048 }), ["In use 17 GB"]);
  assert.deepEqual(said(told, { harness_max_mb: 4096 }), ["In use 17 GB", "Reclaimable 13 MB"]);
  assert.deepEqual(said(told, { harness_max_mb: 0 }), []);
});

test("sizes in steps of 1024, so a cap reads as it was set; each rounded to one unit", () => {
  const said = [[0, "0 B"], [812, "812 B"], [1023, "1023 B"], [1024, "1 KB"], [340 * MB, "340 MB"], [1023.7 * MB, "1 GB"], [1.44 * GB, "1.4 GB"], [4096 * MB, "4 GB"], [9.96 * GB, "10 GB"], [226 * GB, "226 GB"], [1863 * GB, "1.8 TB"], [5000 * 1024 * GB, "5000 TB"], [NaN, "0 B"], [-1, "0 B"]];
  for (const [bytes, want] of said) assert.equal(M.sizeSaid(bytes), want, String(bytes));
  assert.equal(M.counted(1, "worktree"), "1 worktree");
  assert.equal(M.counted(0, "folder"), "0 folders");
  assert.equal(M.counted(1204, "session"), "1,204 sessions");
});

test("a sweep: cleaned, only tried, or nothing to free", () => {
  assert.equal(M.sweepSaid({ at: 1, dryRun: false, bytes: 1.4 * GB }), "Cleaned 1.4 GB");
  assert.equal(M.sweepSaid({ at: 1, dryRun: true, bytes: 1.4 * GB }), "Dry run 1.4 GB");
  for (const dryRun of [true, false]) assert.equal(M.sweepSaid({ at: 1, dryRun, bytes: 0 }), "Nothing to free");
});

test("a harness this client has no name for reads as words", () => {
  for (const [id, want] of [["antigravity", "Antigravity"], ["claude-code", "Claude Code"], ["codex-security", "Codex Security"], ["pi", "Pi"], ["some_new-harness", "Some new harness"], ["", "Unknown"]]) assert.equal(M.harnessLabel(id), want);
});

test("a press is answered by a later report alone: a fresh look by a later measure, a cleanup by a later sweep", () => {
  const was = M.reportOf(REPORT);
  const from = M.markOf(was);
  assert.equal(M.answered("refresh", from, was), false);
  assert.equal(M.answered("cleanup", from, was), false);
  const measured = M.reportOf({ ...REPORT, measured_at: 1001 });
  assert.equal(M.answered("refresh", from, measured), true);
  assert.equal(M.answered("cleanup", from, measured), false, "a look while it cleans is no cleanup");
  assert.equal(M.answered("cleanup", from, M.reportOf({ ...REPORT, measured_at: 1002, last_sweep: { at: 1002, bytes_freed: 0 } })), true);
  // A dry run's summary gives way to the sweep before it when the machine says its report again: older, so no answer.
  assert.equal(M.answered("cleanup", from, M.reportOf({ ...REPORT, last_sweep: { at: 500 } })), false);
  // An agent's dry run while a cleanup is out took nothing: the wait goes on, until the cleanup's own sweep.
  const tried = M.reportOf({ ...REPORT, measured_at: 1003, last_sweep: { at: 1003, dry_run: true, bytes_freed: 2 * GB } });
  assert.equal(M.answered("cleanup", from, tried), false, "a dry run is no cleanup");
  assert.equal(M.answered("refresh", from, tried), true, "but its measure is a fresh one");
  const swept = M.reportOf({ ...REPORT, measured_at: 1004, last_sweep: { at: 1004, dry_run: false, bytes_freed: GB } });
  assert.equal(M.answered("cleanup", from, swept), true);
  assert.equal(M.answered("cleanup", M.markOf(tried), swept), true, "asked with a dry run the last one said");
  assert.equal(M.answered("refresh", M.markOf(null), was), true, "its first report");
  assert.equal(M.answered("refresh", from, null), false);
});

test("a machine's own words for what went wrong say machine, never node, and cleanup, never sweep; a path or a program is left as written", () => {
  for (const [said, want] of [
    ["The node's folder could not be measured: task 12 was cancelled", "The machine's folder could not be measured: task 12 was cancelled"],
    ["the node's folder could not be measured", "the machine's folder could not be measured"],
    ["Node stopped. Two nodes left", "Machine stopped. Two machines left"],
    ["3 could not be removed: tried again next sweep", "3 could not be removed: tried again next cleanup"],
    ["~/node/x and node_modules in /srv/node by node.js, nodejs and pill-node", "~/node/x and node_modules in /srv/node by node.js, nodejs and pill-node"],
    ["", ""],
  ]) assert.equal(M.machineWords(said), want);
  const page = source("settings/NodeStorage.tsx");
  assert.match(page, /machineWords\(plainWords\(r\(\)\.error, /, "the page says its error through it");
  // The machine's sentence this is for, as it is written there.
  assert.match(readFileSync(resolve(HERE, "../../../crates/node/src/retention.rs"), "utf8"), /note_error\(format!\("the node's folder could not be measured/);
});

test("Run cleanup and Refresh go out on an open line alone: refused in place before anything is sent or waited on", () => {
  const page = source("settings/NodeStorage.tsx");
  const ask = /const ask = \(asked: Asked\)[^\n]*=> \{\n([\s\S]*?)\n  \};/.exec(page)?.[1] ?? "";
  assert.match(ask, /^\s*if \(!lineUp\(\)\) return void live\.setWhy\(NO_LINE\);\n/, "the first thing asked, and no promise to wait on");
  assert.equal((page.match(/ASKS\[/g) ?? []).length, 1, "sent from there alone");
  assert.equal((ask.match(/ASKS\[/g) ?? []).length, 1);
  assert.doesNotMatch(page, /"node\.(?:gc_run|storage_refresh)"/);
});

test("a machine that goes away ends the wait on its cleanup whole: button, chip and timer, so a retry is sent", () => {
  assert.match(source("settings/NodeStorage.tsx"), /createEffect\(away, \(gone\) => void \(gone && settle\("cleanup"\)\)\);/);
});

test("Automatic cleanup: the member's setting, else what the machine said (its environment may have it off), else on", () => {
  const off = M.reportOf({ ...REPORT, automatic_enabled: false });
  assert.equal(M.automaticOn({}, off), false);
  assert.equal(M.automaticOn({ enabled: true }, off), true);
  assert.equal(M.automaticOn({ enabled: false }, M.reportOf(REPORT)), false);
  assert.equal(M.automaticOn({}, null), true);
});

test("every setting the hub keeps has its row, and every value offered is one the hub takes", () => {
  const fields = [.../RETENTION_FIELDS: \[&str; 7\] = \[([^\]]*)\]/.exec(RS)[1].matchAll(/"(\w+)"/g)].map((m) => m[1]);
  assert.deepEqual(["enabled", ...M.LIMITS.map((l) => l.field)].sort(), [...fields].sort());
  const bound = (name) => Number(new RegExp(`pub const ${name}: u64 = ([\\d_]+);`).exec(RS)[1].replaceAll("_", ""));
  for (const { field, offered } of M.LIMITS) {
    const [least, most] = field === "harness_max_mb" ? [bound("HARNESS_MAX_MB_MIN"), bound("HARNESS_MAX_MB_MAX")] : [bound(field.startsWith("open_") ? "OPEN_KEEP_HOURS_MIN" : "ARCHIVED_KEEP_HOURS_MIN"), bound("KEEP_HOURS_MAX")];
    for (const v of offered) assert.ok(v >= least && v <= most, `${field} ${v}`);
  }
});

test("the limits in three groups, each together in the order they are drawn", () => {
  const groups = M.LIMITS.map((l) => l.group);
  assert.deepEqual([...new Set(groups)], ["size", "idle", "archived"]);
  assert.deepEqual(groups, [...groups].sort((a, b) => ["size", "idle", "archived"].indexOf(a) - ["size", "idle", "archived"].indexOf(b)));
  for (const { group, field, name } of M.LIMITS) if (group !== "size") assert.ok(name.toLowerCase().startsWith(group) && (group === "idle") === field.startsWith("open_"), field);
  const page = source("settings/NodeStorage.tsx");
  for (const group of new Set(groups)) assert.ok(page.includes(`{limits("${group}")}`), group);
});

test("a limit names the files or folders that go, never a thread or a session itself, and says what goes with a folder", () => {
  for (const { name } of M.LIMITS) assert.doesNotMatch(name, /\b(?:threads?|sessions?)$/i, name);
  // The one sweep that takes a folder with the member's own files in it (`sweep_thread_dirs`, past `thread_dir_keep`).
  assert.equal(limit("thread_dir_keep_hours").line, "With any files left in them");
});

test("the built-in defaults are the machine's own", () => {
  const body = /impl Default for Config \{[\s\S]*?\n\}/.exec(NODE)[0];
  const ofNode = { harness_max_mb: "harness_max_bytes", open_worktree_keep_hours: "open_worktree_keep", open_empty_dir_keep_hours: "open_empty_dir_keep", open_session_keep_hours: "open_session_keep", archived_session_keep_hours: "archived_session_keep", thread_dir_keep_hours: "thread_dir_keep" };
  for (const { field, builtIn } of M.LIMITS) {
    if (new RegExp(`\\b${ofNode[field]}: NEVER,`).test(body)) { assert.equal(builtIn, 0, `${field}: kept for good is 0`); continue; }
    const [, product] = new RegExp(`\\b${ofNode[field]}: (?:Duration::from_secs\\()?([\\d *]+?) \\* (?:HOUR|MIB)`).exec(body);
    assert.equal(builtIn, product.split("*").reduce((a, n) => a * Number(n), 1), field);
  }
  assert.equal(limit("thread_dir_keep_hours").builtIn, 0, "files in archived thread folders are kept by default");
});

test("a machine from before it said its defaults still takes archived folders after 7 days: never told as kept, nor answered No", () => {
  assert.equal(limit("thread_dir_keep_hours").before, 168);
  for (const report of [M.reportOf({}), M.reportOf(REPORT), M.reportOf({ defaults: { harness_max_mb: 6144 } })]) {
    assert.equal(M.defaultOf(limit("thread_dir_keep_hours"), report), 168);
    const w = work({}, { report });
    assert.doesNotMatch(w.lead, /^No\./);
    assert.match(w.lead, /non-Git files left inside archived thread folders after 7 days\.$/);
    assert.equal(M.rulesSaid({}, report)[2], "Archived files 7+ days");
  }
  assert.match(work({ thread_dir_keep_hours: 0 }, { report: M.reportOf({}) }).lead, /^No\. /, "set here, it goes by it");
  // Every machine that knows the new default says it (`defaults_of`: every field).
  assert.match(NODE, /thread_dir_keep_hours: Some\(keep_hours\(config\.thread_dir_keep\)\)/);
});

const flat = (body) => body.map((b) => (typeof b === "string" ? b : (b.limit ?? b.strong))).join("");
const work = (set = {}, { hub = false, online = true, hubUp = true, defaults = {}, report = M.reportOf({ defaults: { thread_dir_keep_hours: 0, ...defaults } }) } = {}) => {
  const said = M.workSaid(M.retentionOf(set), report, { online, hubUp, hub });
  const [kept, goes, more] = said.sections;
  const row = (rows, id) => rows.rows.find((r) => r.id === id);
  return { said, lead: flat(said.lead), kept, goes, more, body: (rows, id) => flat(row(rows, id).body), row };
};
const EVERY = [{ limits: [0, 24] }].flatMap(({ limits }) => {
  const fields = M.LIMITS.map((l) => l.field);
  return Array.from({ length: 2 ** fields.length }, (_, n) => Object.fromEntries(fields.map((f, i) => [f, limits[(n >> i) & 1] && (f === "harness_max_mb" ? 2048 : 36)])));
});

test("does it delete my work: by default a plain No, with nothing of a person's own among what goes", () => {
  const w = work();
  assert.equal(w.lead, "No. Your threads, transcripts, Memory, project folders, and uncommitted work stay intact. Cleanup only removes local caches and recreatable copies on this machine.");
  assert.deepEqual(w.kept.rows.map((r) => r.id), ["hub", "projects", "uncommitted", "active", "archived-files"]);
  assert.deepEqual(w.goes.rows.map((r) => r.id), ["sessions", "worktrees", "empty"]);
  assert.equal(w.goes.rows.some((r) => r.caution), false);
  // True of an archived worktree too: one with a `.env` or a local database in it stays (`would_lose`, git.rs).
  const git = readFileSync(resolve(HERE, "../../../crates/node/src/git.rs"), "utf8");
  assert.match(git, /if let Some\(why\) = would_lose\(git, tree\)\?/);
  assert.doesNotMatch(git, /GoWithIt/);
});

test("does it delete my work: with a time set for archived folders, what never goes, what does, and the one exception named", () => {
  const w = work({ thread_dir_keep_hours: 168 });
  assert.equal(M.WORK_ASK, "Does this delete my work?");
  assert.equal(M.WORK_TITLE, "Does Disk cleanup delete my work?");
  assert.deepEqual(w.said.sections.map((s) => [s.name, s.icon]), [["Never deleted", "i-shield"], ["What gets cleaned up", "i-trash"], ["Good to know", "i-tip"]]);
  assert.deepEqual(w.said.lead.filter((b) => b.strong), [{ strong: "never deleted" }], "the answer stands out in it");
  assert.equal(w.lead, "Your threads, transcripts, Memory, project folders, and uncommitted work are never deleted. Cleanup clears local caches and temporary copies on this machine, and non-Git files left inside archived thread folders after 7 days.");
  assert.deepEqual(w.kept.rows.map((r) => [r.name, r.at]), [["Threads, transcripts, and Memory", "Hub"], ["Project folders", "This machine"], ["Uncommitted work", "This machine"], ["Active sessions", "This machine"]]);
  assert.deepEqual(w.goes.rows.map((r) => r.name), ["Old session files", "Clean idle or archived worktrees", "Empty thread folders", "Archived thread folders"]);
  assert.deepEqual(w.goes.rows.filter((r) => r.caution).map((r) => r.id), ["archived-folders"], "the one thing of a person's own stands out");
  assert.equal(w.body(w.goes, "archived-folders"), "Non-Git files left inside an archived thread's own folder are deleted after 7 days (folders containing a Git repository are skipped). To keep them forever, set Archived thread folders to Always keep in Retention rules.");
  assert.match(w.body(w.goes, "worktrees"), /after 7 days of inactivity for open threads, and after a short grace period once a thread is archived/);
  assert.match(w.body(w.goes, "empty"), /after 14 days of inactivity for open threads, or after a thread is archived/);
  assert.deepEqual(w.more.rows.map((r) => r.name), ["Can I continue a thread after cleanup?", "What if my Hub and Machine are on the same device?"]);
});

test("does it delete my work: archived thread folders always kept is a plain No, and their files move to what is never deleted", () => {
  for (const w of [work({ thread_dir_keep_hours: 0 }), work({}, { defaults: { thread_dir_keep_hours: 0 } })]) {
    assert.match(w.lead, /^No\. Your threads/);
    assert.deepEqual(w.said.lead[0], { strong: "No." });
    assert.equal(w.kept.rows.at(-1).name, "Files in archived thread folders");
    assert.equal(w.row(w.goes, "archived-folders"), undefined);
  }
  const back = work({ thread_dir_keep_hours: 720 }, { defaults: { thread_dir_keep_hours: 0 } });
  assert.match(back.lead, /after 30 days\.$/, "one set here wins over the machine's own");
  assert.equal(back.row(back.kept, "archived-files"), undefined);
});

test("does it delete my work: every other limit says what still goes under it", () => {
  const of = (set, id, rows = "goes") => { const w = work(set); return w.body(w[rows], id); };
  assert.match(of({}, "sessions"), /idle or archived past your Retention rules, or oldest-first when a harness exceeds its cap\.$/);
  assert.match(of({ harness_max_mb: 0 }, "sessions"), /idle or archived past your Retention rules, or when no thread uses them anymore\.$/);
  for (const one of ["open_session_keep_hours", "archived_session_keep_hours"]) assert.match(of({ [one]: 0 }, "sessions"), /oldest-first/, `${one} alone always kept`);
  for (const harness_max_mb of [0, 2048]) assert.match(of({ harness_max_mb, open_session_keep_hours: 0, archived_session_keep_hours: 0 }, "sessions"), /^Only leftover local harness caches/);
  assert.match(of({}, "active", "kept"), /open threads within your session limit stay protected/);
  assert.match(of({ open_session_keep_hours: 0 }, "active", "kept"), /^Sessions for running and open threads stay protected/);
  const off = work({ open_worktree_keep_hours: 0, open_empty_dir_keep_hours: 0 });
  assert.deepEqual([off.row(off.goes, "worktrees").name, off.row(off.goes, "empty").name], ["Clean archived worktrees", "Empty archived folders"]);
  assert.match(off.body(off.goes, "worktrees"), /archived threads.*after a short grace period\. Idle worktrees for open threads are kept/);
  assert.match(off.body(off.goes, "empty"), /Empty folders for open threads are kept/);
  assert.match(of({ open_worktree_keep_hours: 36 }, "worktrees"), /after 36 hours of inactivity/, "in the rules' own units");
  assert.match(of({ open_empty_dir_keep_hours: 24 }, "empty"), /after 1 day of inactivity/);
});

test("does it delete my work: the machine the hub runs on says so, another says it of any", () => {
  const same = (hub) => { const w = work({}, { hub }); return w.body(w.more, "same-device"); };
  assert.match(same(true), /^This device runs both your Hub and this machine\. /);
  assert.match(same(false), /^Even when your Hub and a machine run on the same device, /);
  assert.match(source("settings/NodeStorage.tsx"), /workSaid\(set\(\), report\(\), \{ online: props\.online, hubUp: props\.hubUp, hub: !!props\.hub \}\)/);
});

test("does it delete my work: whatever the limits, no figure but a limit's own, and nothing said that is not so", () => {
  assert.equal(EVERY.length, 64);
  for (const set of EVERY) {
    const w = work(set);
    const bodies = [w.said.lead, ...w.said.sections.flatMap((s) => s.rows.map((r) => r.body))];
    for (const bit of bodies.flat()) if (typeof bit === "string") assert.doesNotMatch(bit, /\d|undefined|NaN|\bnodes?\b|[\u00b7\u2013\u2014]/i, bit);
    const limits = bodies.flat().filter((b) => b.limit).map((b) => b.limit);
    assert.ok(limits.every((l) => l === "36 hours"), limits.join());
    // Each file promised is promised once, and the exception is there exactly while it holds.
    assert.equal(!!w.row(w.kept, "archived-files"), set.thread_dir_keep_hours === 0);
    assert.equal(!!w.row(w.goes, "archived-folders"), set.thread_dir_keep_hours > 0);
    assert.equal(/^No\./.test(w.lead), set.thread_dir_keep_hours === 0);
    // A fresh session, never "where it left off": the earlier context is not carried over yet.
    assert.match(w.body(w.more, "continue"), /with a fresh harness session/);
    assert.doesNotMatch(bodies.flat().filter((b) => typeof b === "string").join(" "), /left off/);
  }
  // An archived worktree's own keep (`Config::worktree_keep`) is the environment's alone: no setting reaches it and no
  // report says it, so no time is said. Once one does, say it here.
  assert.match(NODE, /pub worktree_keep: Duration/);
  assert.doesNotMatch(RS, /(?<!open_)worktree_keep_hours/);
});

// What the page cannot know: a machine that is away sweeps on by its last copy of the settings (`live_config`), and one
// that never reported may not know them at all.
const UNSURE = { offline: { online: false }, "a paused hub": { hubUp: false }, "no report": { report: null } };

test("does it delete my work: while the rules a machine goes by are not known, never No, never Kept, no time; the exception stays", () => {
  assert.match(NODE, /with_overrides\(&overrides_of\(&node\.shared\.raw_settings\(\)\.retention\)\)/, "it sweeps by the copy it holds");
  for (const [why, at] of Object.entries(UNSURE))
    for (const defaults of [{}, { thread_dir_keep_hours: 0 }])
      for (const set of [{}, ...EVERY]) {
        const w = work(set, { defaults, ...at });
        const all = [w.lead, ...w.said.sections.flatMap((s) => s.rows.map((r) => flat(r.body)))].join(" ");
        assert.match(w.lead, /never deleted\. .*can delete non-Git files left inside archived thread folders\.$/, why);
        assert.doesNotMatch(all, /\bNo\. |Kept under|are kept|your current rules/, why);
        assert.equal(w.row(w.kept, "archived-files"), undefined, why);
        assert.equal(w.row(w.goes, "archived-folders").caution, true, why);
        assert.match(w.body(w.goes, "archived-folders"), /can be deleted under this machine's current rules/, why);
        // The one figure is a limit's own, chosen here and said to hold only later.
        const figures = [w.said.lead, w.said.note, ...w.said.sections.flatMap((s) => s.rows.map((r) => r.body))].flat().filter((b) => b.limit);
        assert.equal(figures.length, set.thread_dir_keep_hours > 0 ? 1 : 0, why);
        assert.ok(w.said.note?.[0].strong, `${why}: it says why`);
        for (const bit of [...w.said.note, ...w.said.lead]) if (typeof bit === "string") assert.doesNotMatch(bit, /\d|\bnodes?\b|[\u00b7\u2013\u2014]/i);
      }
});

test("does it delete my work: a limit set while a machine is away is said to hold only once it is back, and one to set is never one already set", () => {
  const away = (hours) => { const w = work(hours === undefined ? {} : { thread_dir_keep_hours: hours }, { online: false }); return w.body(w.goes, "archived-folders"); };
  assert.match(away(0), /skipped\)\. Always keep is sure to apply once this machine is back online\.$/);
  assert.doesNotMatch(away(0), /To keep them forever/);
  assert.match(away(720), /Your limit of 30 days is sure to apply once this machine is back online\. To keep them forever, set Archived thread folders to Always keep in Retention rules\.$/);
  assert.match(away(), /skipped\)\. To keep them forever, set /, "given back, or never set: the machine may hold either");
  const note = (at) => flat(work({ thread_dir_keep_hours: 0 }, at).said.note);
  assert.equal(note(UNSURE.offline), "This machine is offline. It goes by the Retention rules it last received. Changes you make apply once it is back online.");
  assert.match(note(UNSURE["a paused hub"]), /^Your Hub is paused\. /);
  assert.match(note(UNSURE["no report"]), /^This machine has not reported yet\. .*older version of Pill, update it\.$/);
  assert.match(note({ online: false, report: null }), /^This machine is offline\. /, "offline comes first");
  // Back online with a report: what is set is what it goes by, and nothing is said of it.
  const back = work({ thread_dir_keep_hours: 0 });
  assert.match(back.lead, /^No\. /);
  assert.equal(back.said.note, undefined);
});

test("does it delete my work: the question in Disk cleanup's head opens the kit's sheet, and Got it, Close, Escape or a press outside closes it", () => {
  const page = source("settings/NodeStorage.tsx");
  // A button in the head's note, behind a help's mark: none among the settings, and none as wide as the phone.
  assert.match(page, /name="Disk cleanup"[\s\S]*?note=\{\s*<span class="nsto-note">[\s\S]*?Applies when online[\s\S]*?<Btn icon="i-tip" class="nsto-ask" aria-haspopup="dialog" onClick=\{\(\) => setAsking\(true\)\}>\s*\{iso\(WORK_ASK\)\}\s*<\/Btn>\s*<\/span>\s*\}\s*>\s*<LRows>/);
  assert.match(page, /<WorkSheet open=\{asking\(\)\} said=\{said\(\)\} onClose=\{\(\) => setAsking\(false\)\} \/>/);
  // The sheet hands every way out to `onClose`, and the focus back to the button (kit/Sheet.tsx).
  assert.match(page, /import \{ Sheet \} from "\.\.\/kit\/Sheet"/);
  assert.match(page, /title=\{iso\(WORK_TITLE\)\}[\s\S]*?onClose=\{props\.onClose\}[\s\S]*?<Btn kind="pri" onClick=\{props\.onClose\}>\s*Got it/);
  assert.match(page, /"limit" in bit \? <bdi class="num">/, "a limit keeps its own order right to left");
  assert.doesNotMatch(page + source("settings/node-storage.css"), /nsto-scope|Kept on the Hub/, "the three lists are gone");
});

test("a limit's choices: the default by what it comes to, the values, none; one saved elsewhere is kept among them in order", () => {
  const names = (field, saved, own = limit(field).builtIn) => M.limitOptions(limit(field), saved, own).map((o) => o.name);
  assert.deepEqual(names("harness_max_mb"), ["Default (4 GB)", "1 GB", "2 GB", "8 GB", "16 GB", "32 GB", "No cap"], "its own value is offered once");
  assert.deepEqual(names("harness_max_mb", 4096), ["Default (4 GB)", "1 GB", "2 GB", "4 GB", "8 GB", "16 GB", "32 GB", "No cap"], "and kept where it was what was set");
  assert.deepEqual(names("open_worktree_keep_hours", 0), ["Default (7 days)", "1 day", "3 days", "14 days", "30 days", "Always keep"]);
  assert.deepEqual(names("open_worktree_keep_hours", 36), ["Default (7 days)", "1 day", "36 hours", "3 days", "14 days", "30 days", "Always keep"]);
  assert.deepEqual(names("harness_max_mb", 512).slice(0, 3), ["Default (4 GB)", "512 MB", "1 GB"]);
  assert.ok(names("harness_max_mb", 6000).includes("5.86 GB"));
  // What the machine's environment set, by its own words; 0 is none.
  assert.deepEqual(names("harness_max_mb", undefined, 6144), ["Default (6 GB)", "1 GB", "2 GB", "4 GB", "8 GB", "16 GB", "32 GB", "No cap"]);
  assert.equal(names("harness_max_mb", undefined, 0)[0], "Default (no cap)");
  assert.equal(names("open_session_keep_hours", undefined, 0)[0], "Default (always keep)");
  assert.deepEqual(names("thread_dir_keep_hours"), ["Default (always keep)", "7 days", "14 days", "30 days", "90 days", "Always keep"]);
  // Whatever is saved, the row's choice is one of its options, and none is offered twice.
  for (const l of M.LIMITS)
    for (const saved of [undefined, 0, 1, 25, 8760, ...l.offered])
      for (const own of [0, l.builtIn, 36]) {
        const values = M.limitOptions(l, saved, own).map((o) => o.value);
        assert.ok(values.includes(M.limitValue(saved)), `${l.field} ${saved}`);
        assert.equal(new Set(values).size, values.length, `${l.field} ${saved} ${own}`);
      }
});

test("what a limit comes to with none set: as the machine said, else what it was built with before it could say", () => {
  const own = (field, defaults) => M.defaultOf(limit(field), defaults === undefined ? null : M.reportOf({ defaults }));
  assert.equal(own("harness_max_mb"), 4096, "no report yet");
  assert.equal(own("harness_max_mb", null), 4096, "a machine from before it said");
  assert.equal(own("harness_max_mb", { harness_max_mb: 6144 }), 6144);
  assert.equal(own("open_session_keep_hours", { harness_max_mb: 6144 }), 720);
  assert.equal(own("open_session_keep_hours", { open_session_keep_hours: 0 }), 0, "off is said, not left out");
});

test("the rules in a line: the cap, and how soon the first of what its limits cover may go; never all that is archived", () => {
  const said = (set, defaults) => M.rulesSaid(M.retentionOf(set), defaults ? M.reportOf({ defaults }) : null);
  assert.deepEqual(said({}), ["Cap 4 GB", "Idle 7+ days", "Archived files 7+ days"], "a machine that has not said its own");
  assert.deepEqual(said({}, { thread_dir_keep_hours: 0 }), ["Cap 4 GB", "Idle 7+ days", "Archived files 14+ days"], "its folders kept: the session files");
  assert.deepEqual(said({ harness_max_mb: 0, open_worktree_keep_hours: 36 }), ["No cap", "Idle 36+ hours", "Archived files 7+ days"]);
  assert.deepEqual(said({ open_worktree_keep_hours: 0 }), ["Cap 4 GB", "Idle 14+ days", "Archived files 7+ days"], "one always kept is no soonest");
  assert.deepEqual(said({ open_worktree_keep_hours: 0, open_session_keep_hours: 0, open_empty_dir_keep_hours: 0 }), ["Cap 4 GB", "Idle kept", "Archived files 7+ days"]);
  assert.equal(said({ thread_dir_keep_hours: 0, archived_session_keep_hours: 0 })[2], "Archived files kept");
  assert.deepEqual(said({ thread_dir_keep_hours: 24 }, { archived_session_keep_hours: 12, harness_max_mb: 512 }), ["Cap 512 MB", "Idle 7+ days", "Archived files 12+ hours"]);
  assert.deepEqual(said({ open_worktree_keep_hours: 24 })[1], "Idle 1+ days");
});

test("what a choice sends: the value, 0 for none, or the field given back to the machine; Reset defaults gives back the limits alone", () => {
  assert.deepEqual(M.limitArgs("harness_max_mb", "8192"), { harness_max_mb: 8192 });
  assert.deepEqual(M.limitArgs("open_session_keep_hours", "0"), { open_session_keep_hours: 0 });
  assert.deepEqual(M.limitArgs("thread_dir_keep_hours", M.OWN), { clear: ["thread_dir_keep_hours"] });
  assert.deepEqual(M.customOf(M.retentionOf({})), []);
  assert.deepEqual(M.customOf(M.retentionOf({ harness_max_mb: null, unknown: 3 })), []);
  assert.deepEqual(M.customOf(M.retentionOf({ enabled: false })), [], "the switch over the rules is none of them");
  assert.deepEqual(M.customOf(M.retentionOf({ thread_dir_keep_hours: 24, harness_max_mb: 0 })), ["harness_max_mb", "thread_dir_keep_hours"]);
  assert.deepEqual(M.retentionOf({ harness_max_mb: 0, thread_dir_keep_hours: 24 }), { harness_max_mb: 0, thread_dir_keep_hours: 24 });
  const page = source("settings/NodeStorage.tsx");
  assert.match(page, /"node\.retention_configure", \{ node: id\(\), clear: custom\(\) \}/);
  assert.doesNotMatch(page, /reset: true/, "which would turn Automatic cleanup back on out of sight");
});

test("no choice is ever a bare default", () => {
  const page = source("settings/NodeStorage.tsx");
  assert.doesNotMatch(page + source("settings/nodeStorageModel.ts"), /"Machine default"/);
});

test("the ledger's rules: no card, table, mid-dot or \"node\" on screen; no line, shadow or square corner in its sheet", () => {
  const code = (path) => source(path).replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|\s)\/\/[^\n]*/g, "$1");
  const page = code("settings/NodeStorage.tsx");
  assert.doesNotMatch(page, /<table|<LTable|class="sec[\s"]/);
  for (const text of [page, code("settings/nodeStorageModel.ts")]) {
    assert.doesNotMatch(text, /\u00b7|&middot;/);
    assert.doesNotMatch(text, /"[^"]*\bNodes? [^"]*"|>[^<{]*\bnodes?\b[^<{]*</i, "a machine, never a node (the locked glossary)");
  }
  const css = source("settings/node-storage.css").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.doesNotMatch(css, /box-shadow|outline|border(?!-radius|-top: 0)/);
  // Full pills; the one soft panel is the sheet's exception, by the design's own panel radius.
  const radii = [...css.matchAll(/([^{}]+)\{[^{}]*border-radius:\s*([^;]+);/g)].map(([, on, radius]) => [on.trim(), radius]);
  assert.deepEqual(radii.filter(([, radius]) => radius !== "var(--u-r-pill)"), [[".nsto-work li[data-caution]", "var(--u-r-panel)"]]);
  assert.equal(radii.length, css.match(/border-radius:/g).length);
  assert.doesNotMatch(css, /#[0-9a-f]{3,8}\b|\brgb/i, "the design's own colours alone");
});
