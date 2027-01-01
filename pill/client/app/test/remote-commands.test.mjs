// Remote commands in the client (RC-2, over RC-1's record): Places says on which machines threads at other places may
// run commands and keeps their standing approvals (added, listed with their use, revoked); the record's remote
// `job.start` ask offers Always with where it holds (the machine and the project by name, never an id), and its
// `node.remote_commands_configure` ask says what a yes does; a remote job's sheet says its machine and folder. The
// rules are read as they are (settings/remoteCommands.ts, asks/refusal.ts, asks/native.ts); the screens are walked in
// a real browser against a real hub seeded with them (`openApp({ remoteCommands: true })`, demo/seed.mjs).

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { load, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));
const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;

// One copy of the module that keeps the hub's word on threads, as the app has.
const [rc, native] = await loadMany(["settings/remoteCommands", "asks/native"]);
const refusal = await load("asks/refusal");
const toast = await load("asks/askToast");

const NODE = "nod_01JD0000000000000000000001";
const PRJ = "prj_01JD0000000000000000000002";
const rule = (gate, more = {}) => ({ id: `rul_${gate.length}${Object.keys(more).length}`, state: "active", kind: { kind: "standing", standing: { gate } }, uses: 0, ...more });

test("Places' words: the summary, a machine's one token, and a standing approval read from its rule", () => {
  assert.equal(rc.remoteCommandsSummary([]), "Off");
  assert.equal(rc.remoteCommandsSummary([{ remote_commands: false }]), "Off");
  assert.equal(rc.remoteCommandsSummary([{ remote_commands: false }, {}]), "Off", "a row that says nothing is an older hub's Off");
  assert.deepEqual([{}, { remote_commands: true }, { remote_commands: false }, null, undefined].map(rc.remoteCommandsOn), [false, true, false, false, false], "on only where the row says so: a hub with it on by default always does");
  assert.equal(rc.remoteCommandsSummary([{ remote_commands: true }, { remote_commands: false }]), "On 1 machine");
  assert.equal(rc.remoteCommandsSummary([{ remote_commands: true }, { remote_commands: true }]), "On 2 machines");

  // A machine's remote commands as separate facts (columns on the list, lines on a phone), never one joined string.
  const on = { remote_commands: true };
  const off = { remote_commands: false };
  const facts = (n, online, count) => { const f = rc.remoteCommandsFacts(n, online, count); return [f.remote, f.approvals, f.approvalWords, f.connection, f.on, f.online]; };
  assert.deepEqual(facts(on, true, 0), ["On", 0, "No approvals", "Online", true, true]);
  assert.deepEqual(facts(on, true, 1), ["On", 1, "1 approval", "Online", true, true]);
  assert.deepEqual(facts(on, false, 2), ["On", 2, "2 approvals", "Offline", true, false]);
  assert.deepEqual(facts(off, true, 3), ["Off", 3, "3 approvals", "Online", false, true], "approvals outlive Off");
  assert.deepEqual(facts(off, false, 0), ["Off", 0, "No approvals", "Offline", false, false]);
  assert.deepEqual(facts({}, true, 0), ["Off", 0, "No approvals", "Online", false, true], "an older hub's Off");
  assert.equal(rc.remoteCommandsFacts(on, false, 2, "Updating").connection, "Updating", "away for no fault: as its row on Places says it");
  for (const v of Object.values(rc.remoteCommandsFacts(on, false, 2))) assert.doesNotMatch(String(v), /·/, "no mid-dot");

  assert.deepEqual(rc.parseRemoteGate(`job.remote:${NODE}:${PRJ}`), { node: NODE, place: PRJ });
  assert.deepEqual(rc.parseRemoteGate(`job.remote:${NODE}:-`), { node: NODE, place: "-" });
  for (const other of ["", "outside", "job.remote", `job.remote::-`, `job.remote:${NODE}:`, `job.remote:${NODE}:a:b`, `job.remoteX:${NODE}:-`, `channel.send:x:y:-`]) assert.equal(rc.parseRemoteGate(other), null, other);

  const r = rc.parseRemoteRule(rule(`job.remote:${NODE}:${PRJ}`, { id: "rul_a", uses: 3, last_used: 1_700_000_000_000 }));
  assert.deepEqual(r, { id: "rul_a", node: NODE, place: PRJ, uses: 3, lastUsed: 1_700_000_000_000 });
  assert.equal(rc.parseRemoteRule(rule(`job.remote:${NODE}:sealed`)), null, "a sealed key is never listed");
  assert.equal(rc.parseRemoteRule(rule(`job.remote:${NODE}:-`, { state: "removed" })), null, "a removed rule");
  assert.equal(rc.parseRemoteRule({ ...rule(`job.remote:${NODE}:-`), kind: { kind: "way" } }), null, "a rule that is no standing approval");
  assert.equal(rc.parseRemoteRule(rule("outside")), null, "another gate");
  const rules = [rule(`job.remote:${NODE}:${PRJ}`), rule(`job.remote:nod_other:-`), rule(`job.remote:${NODE}:-`), rule("spends")];
  assert.deepEqual(rc.remoteRules(rules, NODE).map((x) => x.place), [PRJ, "-"]);
  assert.equal(rc.remoteRules(rules).length, 3);

  const projects = [{ id: PRJ, name: "Cobalt" }, { id: "prj_b", name: "Harbor launch" }, { id: "prj_c", name: "Old", state: "archived" }];
  assert.equal(rc.remotePlaceName("-", projects), "Outside projects");
  assert.equal(rc.remotePlaceName(PRJ, projects), "Cobalt");
  assert.equal(rc.remotePlaceName("prj_gone", projects), "Removed project", "never an id");
  const now = new Date(2026, 11, 27, 11, 34).getTime();
  const [S, MIN, H, D] = [1000, 60_000, 3_600_000, 86_400_000];
  const use = (uses, gone) => rc.ruleUse(uses, now - gone, now);
  assert.deepEqual(rc.ruleUse(0, null, now), { runs: "Unused", ago: null });
  assert.deepEqual(use(0, 2 * H), { runs: "Unused", ago: null }, "never used: no time");
  assert.deepEqual(rc.ruleUse(1, null, now), { runs: "1 run", ago: null });
  assert.deepEqual(use(3, 2 * H), { runs: "3 runs", ago: "2 h ago" });
  for (const [gone, said] of [[-5 * S, "0 s ago"], [12 * S, "12 s ago"], [14 * MIN, "14 min ago"], [3 * D, "3 d ago"], [7 * D - 1, "6 d ago"]]) assert.equal(use(3, gone).ago, said, "how long ago stands as it is");
  // A date beside the runs says it is the last of them, never the day all three ran.
  assert.deepEqual(use(3, 7 * D), { runs: "3 runs", ago: "last 20 Dec" });
  assert.deepEqual(use(3, 14 * D), { runs: "3 runs", ago: "last 13 Dec" });
  assert.deepEqual(use(3, 379 * D), { runs: "3 runs", ago: "last 13 Dec 2025" });
  for (const at of [0, -1, Number.NaN]) assert.deepEqual(rc.ruleUse(3, at, now), { runs: "3 runs", ago: null }, "a time not known");
  assert.deepEqual(use(0, 14 * D), { runs: "Unused", ago: null });

  // What Allow can still add: live projects without one, then threads outside a project.
  assert.deepEqual(rc.approvalOptions(projects, []).map((o) => o.name), ["Cobalt", "Harbor launch", "Outside projects"]);
  assert.deepEqual(rc.approvalOptions(projects, rc.remoteRules(rules, NODE)).map((o) => o.name), ["Harbor launch"]);
  assert.deepEqual(rc.approvalRule(NODE, "Studio", PRJ), { scope: { kind: "project", project: PRJ }, text: "Run remote commands on Studio without asking", kind: { kind: "standing", standing: { gate: `job.remote:${NODE}:${PRJ}` } } });
  assert.deepEqual(rc.approvalRule(NODE, "Studio", "-"), { scope: { kind: "workspace" }, text: "Run remote commands on Studio from threads outside a project without asking", kind: { kind: "standing", standing: { gate: `job.remote:${NODE}:-` } } });
});

/** What is read on a hub that says its switch holds threads back too (`true`), or one from before that. */
const onHub = (threads, read) => {
  rc.remoteThreadsSaidBy(() => threads);
  try {
    read();
  } finally {
    rc.remoteThreadsSaidBy(() => false);
  }
};

test("The switch covers threads only on a hub that says so in its welcome", () => {
  assert.deepEqual([rc.remoteThreads(), rc.remoteWhat()], [false, "remote commands"], "not said yet");
  onHub(true, () => assert.deepEqual([rc.remoteThreads(), rc.remoteWhat()], [true, "remote commands and threads"]));
  onHub(false, () => assert.deepEqual([rc.remoteThreads(), rc.remoteWhat()], [false, "remote commands"]));
  // One word on both sides, said in the welcome by every hub that has it (no `feat:` part).
  const word = rc.REMOTE_THREADS_FEATURE;
  assert.ok(asEnglish(readFileSync(resolve(here, "../../sync/src/frames.ts"), "utf8")).includes(`REMOTE_COMMANDS_THREADS = "${word}"`));
  assert.ok(readFileSync(resolve(here, "../../../crates/proto/src/client.rs"), "utf8").includes(`REMOTE_COMMANDS_THREADS_FEATURE: &str = "${word}"`));
  assert.match(source("features.ts"), /remoteThreadsSaidBy\(\(\) => status\(\)\?\.features\?\.includes\(REMOTE_THREADS_FEATURE\) === true\);/);
});

const jobPart = (command = "npm run build") => ({ id: "p1", spec: { kind: "change", of: { kind: "setting", command: { name: "job.start", args: { node: NODE, folder: "~/code", command } } } } });
const remoteAsk = (place, more = {}) => ({ id: "ask_1", record_raised: true, gate: `job.remote:${NODE}:${place}`, always_scope: place === "-" ? { kind: "workspace" } : { kind: "project", project: place }, ...more });

test("Always on a remote command: offered where the record keeps it, and what it grants said by name", () => {
  // An approval behind a gate, as before.
  assert.equal(refusal.canAlways({ gate: "outside" }, { spec: { kind: "approve", action: "Deploy" } }), true);
  assert.equal(refusal.canAlways({ gate: "outside", always_scope: { kind: "refused" } }, { spec: { kind: "approve" } }), false);
  // The record's remote command, under its machine's key.
  assert.equal(refusal.canAlways(remoteAsk(PRJ), jobPart()), true);
  assert.equal(refusal.canAlways(remoteAsk("-"), jobPart()), true);
  assert.equal(refusal.canAlways(remoteAsk("sealed"), jobPart()), false, "a sealed thread's key");
  assert.equal(refusal.canAlways(remoteAsk(PRJ, { always_scope: { kind: "refused" } }), jobPart()), false, "refused by the hub");
  assert.equal(refusal.canAlways(remoteAsk(PRJ, { record_raised: false }), jobPart()), false, "an agent's own ask");
  assert.equal(refusal.canAlways(remoteAsk(PRJ, { gate: "outside" }), jobPart()), false, "another gate");
  const rule = { id: "p1", spec: { kind: "change", of: { kind: "setting", command: { name: "rule.add", args: {} } } } };
  assert.equal(refusal.canAlways(remoteAsk(PRJ), rule), false, "another change");
  assert.equal(refusal.isRemoteJobChange(jobPart()), true);
  assert.equal(refusal.isRemoteJobChange(rule), false);
  assert.deepEqual(refusal.remoteJobGate(remoteAsk(PRJ)), { node: NODE, place: PRJ });
  assert.equal(refusal.remoteJobGate({ gate: "outside" }), null);

  // The names the line needs, by id: the key's project (none for `-`) and machine.
  assert.equal(refusal.alwaysLineProject(remoteAsk(PRJ), jobPart()), PRJ);
  assert.equal(refusal.alwaysLineProject(remoteAsk("-"), jobPart()), null);
  assert.equal(refusal.alwaysLineNode(remoteAsk(PRJ), jobPart()), NODE);
  assert.equal(refusal.alwaysLineNode({ gate: "outside" }, { spec: { kind: "approve" } }), null);

  assert.equal(refusal.alwaysScope(remoteAsk(PRJ), jobPart(), "Cobalt", null, "Studio"), "Always approves remote commands on Studio in Cobalt.");
  assert.equal(refusal.alwaysScope(remoteAsk(PRJ), jobPart(), null, null, null), "Always approves remote commands on that machine in this project.");
  assert.equal(refusal.alwaysScope(remoteAsk("-"), jobPart(), null, null, "Studio"), "Always approves remote commands on Studio from threads outside a project.");
  assert.equal(refusal.alwaysScope(remoteAsk("-"), jobPart(), null, null), "Always approves remote commands on that machine from threads outside a project.");
  // Any other ask's line is as it was.
  assert.equal(refusal.alwaysScope({ gate: "spends", project: PRJ }, { spec: { kind: "approve" } }, "Cobalt", null), "Always approves every spend in Cobalt.");
});

test("Always under a remote command's key: only for the command it names, never an approval's gate (M2)", () => {
  // An approval part under a reserved remote key is never offered Always, and its line never says the key.
  const approve = { id: "p1", spec: { kind: "approve", action: "Run it" } };
  assert.equal(refusal.canAlways(remoteAsk(PRJ), approve), false);
  assert.equal(refusal.canAlways({ ...remoteAsk(PRJ), record_raised: false }, approve), false);
  assert.equal(refusal.alwaysScope(remoteAsk(PRJ), approve, "Cobalt", null), "Always approves every remote command in Cobalt.");
  // The command must run on the key's own machine, and never in a sandbox.
  const on = (args) => ({ id: "p1", spec: { kind: "change", of: { kind: "setting", command: { name: "job.start", args } } } });
  assert.equal(refusal.canAlways(remoteAsk(PRJ), on({ node: NODE, command: "ls" })), true);
  assert.equal(refusal.canAlways(remoteAsk(PRJ), on({ node: "nod_01JD0000000000000000000009", command: "ls" })), false, "another machine");
  assert.equal(refusal.canAlways(remoteAsk(PRJ), on({ command: "ls" })), false, "no machine named");
  assert.equal(refusal.canAlways(remoteAsk(PRJ), on({ node: NODE, command: "ls", sandbox: {} })), false, "in a sandbox");
  assert.equal(refusal.alwaysLineNode(remoteAsk(PRJ), on({ node: NODE, command: "ls", sandbox: {} })), null);
  // Sealed, as before.
  assert.equal(refusal.canAlways(remoteAsk("sealed"), jobPart()), false);
  // The key is read one way: the same as Places reads it.
  assert.deepEqual(refusal.remoteJobGate(remoteAsk(PRJ)), rc.parseRemoteGate(`job.remote:${NODE}:${PRJ}`));
  assert.equal(refusal.remoteJobGate({ gate: "job.remote:a:b:c" }), null);
  // A malformed key in the reserved space still never offers Always as a gate's, nor says the key (N2).
  for (const gate of ["job.remote:a:b:c", " job.remote:", "job.remote:only"]) {
    assert.equal(refusal.canAlways({ gate, record_raised: true }, approve), false, gate);
    assert.equal(refusal.alwaysScope({ gate, project: PRJ }, approve, "Cobalt", null), "Always approves every remote command in Cobalt.", gate);
  }
});

test("A remote command approved, once or Always, starts at once: its toast offers no Undo; declined, it does", () => {
  const ask = { id: "ask_1", title: "Run npm run build", thread: "t1", project: PRJ };
  const ctx = { approve: true, threadTitle: "Harbor site build", projectName: "Harbor launch" };
  for (const value of [{ kind: "yes" }, { kind: "always", limits: {} }]) assert.equal(toast.aboutAsk(ask, [{ part: jobPart(), value }], ctx).recallable, false, value.kind);
  assert.notEqual(toast.aboutAsk(ask, [{ part: jobPart(), value: { kind: "no" } }], { ...ctx, approve: false }).recallable, false, "declined");
  // So is any setting a thread asked for, made in the step its yes is given (`setting.rs`), its answer then used: declined
  // it keeps its Undo, and so does a change that is the asker's to make (a role's, a rule's).
  const configure = { id: "p1", spec: { kind: "change", of: { kind: "setting", command: { name: "node.remote_commands_configure", args: { node: NODE, enabled: true } } } } };
  assert.equal(toast.aboutAsk(ask, [{ part: configure, value: { kind: "yes" } }], ctx).recallable, false, "a setting made");
  assert.notEqual(toast.aboutAsk(ask, [{ part: configure, value: { kind: "no" } }], { ...ctx, approve: false }).recallable, false, "a setting declined");
  for (const kind of ["role", "rule"]) assert.notEqual(toast.aboutAsk(ask, [{ part: { id: "p1", spec: { kind: "change", of: { kind } } }, value: { kind: "yes" } }], ctx).recallable, false, kind);
});

test("Find: a remote command's standing approval in plain words, never its key or an id (P2-1)", () => {
  const nodes = [{ id: NODE, name: "Home server" }];
  const projects = [{ id: PRJ, name: "Cobalt" }];
  const raw = (gate, more = {}) => rule(gate, { text: gate, ...more });
  // RC-1's Always writes the key into the rule's words: it is a remote rule by its gate or its words.
  assert.equal(rc.isRemoteRule(raw(`job.remote:${NODE}:${PRJ}`)), true);
  assert.equal(rc.isRemoteRule({ id: "rul_x", state: "active", text: `Always: job.remote:${NODE}:-`, kind: { kind: "fact" } }), true);
  assert.equal(rc.isRemoteRule({ id: "rul_y", state: "active", text: "Ship on Fridays", kind: { kind: "fact" } }), false);
  assert.deepEqual(rc.remoteRuleHit(raw(`job.remote:${NODE}:${PRJ}`), nodes, projects), { name: "Remote commands on Home server", second: "Cobalt", node: NODE, outside: false });
  assert.deepEqual(rc.remoteRuleHit(raw(`job.remote:${NODE}:-`), nodes, projects), { name: "Remote commands on Home server", second: "Outside projects", node: NODE, outside: true });
  // Only for a machine Places has a page for: a gone or non-machine node (left out of `machines`) is never a hit, so
  // no hit opens a dead machine route; a machine with no name yet says Remote machine.
  assert.equal(rc.remoteRuleHit(raw(`job.remote:${NODE}:${PRJ}`), [], projects), null);
  assert.equal(rc.remoteRuleHit(raw(`job.remote:nod_01JD0000000000000000000009:${PRJ}`), nodes, projects), null);
  assert.deepEqual(rc.remoteRuleHit(raw(`job.remote:${NODE}:${PRJ}`), [{ id: NODE }], projects), { name: "Remote commands on Remote machine", second: "Cobalt", node: NODE, outside: false });
  // Revoked, sealed or not a key at all: never listed.
  assert.equal(rc.remoteRuleHit(raw(`job.remote:${NODE}:${PRJ}`, { state: "removed" }), nodes, projects), null);
  assert.equal(rc.remoteRuleHit(raw(`job.remote:${NODE}:sealed`), nodes, projects), null);
  assert.equal(rc.remoteRuleHit({ id: "rul_x", state: "active", text: `job.remote:${NODE}:-`, kind: { kind: "fact" } }, nodes, projects), null);
  for (const g of [`job.remote:${NODE}:${PRJ}`, `job.remote:${NODE}:-`]) {
    const h = rc.remoteRuleHit(raw(g), nodes, projects);
    assert.doesNotMatch(`${h.name} ${h.second}`, /job\.remote|nod_|prj_|:|·/);
  }
  // Search reads them so: matched on those words, opened on the machine's Remote commands, never the rule's own text.
  const search = source("search/Search.tsx");
  const at = search.slice(search.indexOf("if (isRemoteRule(r))"));
  const branch = at.slice(0, at.indexOf("// A project's rules live"));
  assert.match(branch, /remoteRuleHit\(r, machines\(\), m\.projects\(\)\)/);
  assert.match(search, /const machines = createMemo\(\(\) => nodes\(\)\.filter\(isMachine\)\)/, "Places' own predicate");
  assert.match(branch, /has\(hit\.name, hit\.second\)/);
  assert.match(branch, /second: hit\.second, project: scopeOf\(r\)/, "its mark is the house a hit of no project leads with");
  assert.match(search, /<Ic i=\{props\.icon \?\? "i-home"\} class="ic s pi rc-out" \/>/, "a house leads a hit outside a project");
  assert.match(branch, /settingsAt\("places", hit\.node, "remote-commands"\)/);
  assert.doesNotMatch(branch, /r\.text/);
});

test("A machine's remote commands asked of the member: what a yes does, and a quiet Machine", () => {
  const configure = (enabled) => ({ id: "p1", spec: { kind: "change", of: { kind: "setting", command: { name: "node.remote_commands_configure", args: { node: NODE, enabled } } } } });
  // The verb alone, on any hub: the title and the question above it say what, and the row keeps one line on a phone.
  for (const threads of [true, false])
    onHub(threads, () => {
      assert.equal(native.primaryLabel(configure(true), "Make it"), "Allow");
      assert.equal(native.primaryLabel(configure(false), "Make it"), "Turn off");
    });
  assert.equal(native.categoryOf({ record_raised: true, parts: [configure(true)] }), "Machine");
  assert.equal(native.primaryLabel(jobPart(), "Make it"), "Run command");
  assert.equal(native.categoryOf({ record_raised: true, parts: [jobPart()] }), "Command");
});

test("Inbox: a remote command and a machine's remote commands ask their own question; the whole words come under the blocks", () => {
  const configure = (enabled) => ({ id: "p1", spec: { kind: "change", of: { kind: "setting", command: { name: "node.remote_commands_configure", args: { node: NODE, enabled } } } } });
  assert.equal(native.changeQuestion(jobPart()), "Run this command?");
  onHub(true, () => {
    assert.equal(native.changeQuestion(configure(true)), "Allow remote commands and threads?");
    assert.equal(native.changeQuestion(configure(false)), "Turn off remote commands and threads?");
  });
  onHub(false, () => {
    assert.equal(native.changeQuestion(configure(true)), "Allow remote commands?");
    assert.equal(native.changeQuestion(configure(false)), "Turn off remote commands?");
  });
  assert.equal(native.changeQuestion({ id: "p1", spec: { kind: "change", of: { kind: "setting", command: { name: "wiki.write", args: {} } } } }), null);
  const q = source("asks/Questions.tsx");
  assert.match(q, /isProjectSetup\(p\) \? "Create this project\?" : \(changeQuestion\(p\) \?\? "Make this change\?"\)/);
  // In the open ask, FullWords follows ReviewBlocks (as AskCard has it), never above the blocks.
  const body = q.slice(q.indexOf("words={false} placing={props.placing} />"));
  assert.ok(body.indexOf("<ReviewBlocks") >= 0 && body.indexOf("<ReviewBlocks") < body.indexOf("<FullWords"), "Full change under the blocks");
});

test("The screens are wired to the record's commands, and Always on a change only where canAlways says", () => {
  const places = source("settings/Places.tsx");
  assert.match(places, /own\.act\("node\.remote_commands_configure", \{ node: id\(\), enabled: v \}\)/);
  assert.match(places, /ruleAct\.act\("rule\.remove", \{ rule: r\.id \}\)/);
  assert.match(places, /ruleAct\.act\("rule\.add", approvalRule\(id\(\), name\(\), p\)\)/);
  assert.match(places, /"remote-commands": "Remote commands"/);
  assert.match(places, /name: "Remote commands", path: \["remote-commands"\]/);
  // The switch stays usable offline: only a write out disables it.
  const sw = places.slice(places.indexOf("name={`Allow ${remoteWhat()}`}"));
  assert.match(sw.slice(0, sw.indexOf("/>")), /disabled=\{own\.busy\(\)\}/);
  assert.match(sw.slice(0, sw.indexOf("/>")), /label=\{`Allow \$\{remoteWhat\(\)\} on \$\{name\(\)\}`\}/);
  const card = source("asks/AskCard.tsx");
  assert.match(card, /kind\(\) === "change" \? changeYes\(\) : "Approve", kind\(\) === "change"\)/);
  assert.match(card, /props\.always && \(kind\(\) === "approve" \|\| kind\(\) === "change"\)/);
  assert.match(card, /useRow\("node", \(\) => alwaysLineNode\(ask\(\), props\.part\)\)/);
  assert.match(source("asks/Questions.tsx"), /props\.always && \(k\(\) === "approve" \|\| k\(\) === "change"\) && verdict\(\)/);
  assert.match(source("asks/AskView.tsx"), /verdict === "always" \? \{ kind: "always", limits: \{\} \}/);
});

// ------------------------------------------------------------------ in a browser, against a real hub

const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const settle = async (ok, ms = 10_000) => {
  for (let i = 0; i < ms / 100 && !ok(); i++) await new Promise((r) => setTimeout(r, 100));
  return ok();
};
const step = (what) => console.log(`step: ${what}`);
const TITLE = `(document.querySelector('.us-page #us-t')?.textContent ?? '')`;
const PAGE = `(document.querySelector('.us-page')?.textContent ?? '')`;
const row = (name) => `[...document.querySelectorAll('.us-page .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
const rowValue = (name) => `(${row(name)}?.querySelector('.us-row-v')?.textContent ?? '')`;
const named = (name) => `document.querySelector(${J(`.us-page section[data-sec-name="${name}"]`)})`;
/** The quiet note beside a section's name, or null. */
const note = (name) => `(${named(name)}?.querySelector('.us-sec-note')?.textContent.trim() ?? null)`;
const press = (name) => `(${row(name)}.querySelector('button.us-row').click(), true)`;
/** A value said as separate facts (`.rcf`): each fact's words, in order. */
const parts = (name) => `JSON.stringify([...(${row(name)}?.querySelectorAll('.us-row-v .rcf > span') ?? [])].map((x) => x.textContent.trim()))`;
/** A machine's row on the Remote commands list: its facts' values in their columns (Remote commands, Approvals, Connection). */
const listFacts = (id) => `JSON.stringify((() => { const li = document.querySelector('.us-page .prl > li[data-node="${id}"]'); return li ? [...li.querySelectorAll('.prl-v')].map((v) => (v.querySelector('.prl-w') ?? v).textContent.trim()) : null; })())`;
async function openSettings(app, area, ...path) {
  await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: ${J(area)}${path.length ? `, path: ${J(path)}` : ""} } })`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 15_000);
}
const titled = (app, name) => app.until(`${TITLE} === ${J(name)}`, 15_000);
/** No raw id on what is on show. */
const noIds = async (app, where) => assert.doesNotMatch(await app.run(`document.querySelector('main, .main, body').innerText`), /\b(nod|prj|rul|thr|ask)_[0-9A-HJKMNP-TV-Z]{6,}/, where);

test("Remote commands, walked: Places, a machine's approvals added and revoked, the Inbox asks, and a remote job's sheet", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ remoteCommands: true, signal: t.signal });
  try {
    const seeded = app.world.remote;
    assert.ok(seeded?.home && seeded?.studio, J(seeded));
    const node = (id) => rows(app.hub, "node").find((n) => n.id === id);
    assert.equal(node(seeded.home).remote_commands, true, "the Home server takes remote commands");
    assert.equal(node(seeded.studio).remote_commands, false, "the Studio server does not");

    step("Places: Screen and files says on how many machines they are on, and opens the list");
    await openSettings(app, "places");
    await app.until(`${rowValue("Remote commands")} === "On 1 machine"`, 15_000);
    await app.run(press("Remote commands"));
    await titled(app, "Remote commands");
    await app.until(`${listFacts(seeded.home)} === ${J(J(["On", "2", "Offline"]))} && ${listFacts(seeded.studio)} === ${J(J(["Off", "None", "Online"]))}`, 25_000);
    // Each row leads with the machine's mark, and no fact is joined to another by a dot.
    assert.equal(await app.run(`[...document.querySelectorAll('.us-page .prl > li')].every((li) => !!li.querySelector('.prl-id > svg, .prl-id > .ic'))`), true);
    assert.doesNotMatch(await app.run(`document.querySelector('.us-page').innerText`), /·/);
    assert.equal(await app.run(`location.hash`), "#/settings/places/remote-commands");
    await noIds(app, "the list");

    step("the Home server, offline: its name and Offline at the top, its switch on and usable, its approvals by name with their use");
    await app.run(`(document.querySelector('.us-page .prl > li[data-node="${seeded.home}"] > button').click(), true)`);
    await titled(app, "Remote commands");
    assert.equal(await app.run(`location.hash`), `#/settings/places/${seeded.home}/remote-commands`);
    await app.until(`!!${named("Standing approvals")} && document.querySelector('.us-page .prc-id-n')?.textContent === "Home server" && document.querySelector('.us-page .prc-id-c')?.textContent === "Offline"`, 25_000);
    assert.equal(await app.run(`!!${row("State")}`), false, "no State row: Offline is said once, at the top");
    assert.equal(await app.run(`document.querySelector('.us-page .us-tog .us-row-n')?.textContent.trim()`), "Allow remote commands and threads");
    // Offline, the switch still says what it covers; that a change waits is Status's note, read with the switch.
    assert.equal(await app.run(`document.querySelector('.us-page .us-tog .us-row-s')?.textContent.trim()`), "From cloud sandboxes and other machines");
    assert.equal(await app.run(note("Status")), "Takes effect on reconnect");
    assert.equal(await app.run(note("Standing approvals")), "Commands only");
    const sw = `document.querySelector('.us-page [role=switch]')`;
    assert.equal(await app.run(`(${sw}.getAttribute('aria-describedby') ?? '').split(' ').map((id) => document.getElementById(id)?.textContent.trim()).join(', ')`), "From cloud sandboxes and other machines, Takes effect on reconnect");
    assert.equal(await app.run(`${sw}.getAttribute('aria-checked')`), "true");
    assert.equal(await app.run(`${sw}.disabled || ${sw}.getAttribute('aria-disabled') === 'true'`), false, "usable while offline");
    await app.until(`!!${row("Cobalt")} && !!${row("Outside projects")}`, 15_000);
    const cobaltUse = JSON.parse(await app.run(parts("Cobalt")));
    assert.ok(/^\d+ runs?$/.test(cobaltUse[0]) || cobaltUse[0] === "Unused", J(cobaltUse));
    assert.equal(await app.run(rowValue("Outside projects")), "Unused");
    // Every approval row leads with its place's mark: the project's, a house for threads outside a project.
    assert.equal(await app.run(`!!${row("Cobalt")}.querySelector('.us-row-l > *') && !!${row("Outside projects")}.querySelector('.us-row-l > svg')`), true);
    assert.doesNotMatch(await app.run(`document.querySelector('.us-page').innerText`), /·/);
    await noIds(app, "the Home server's page");

    step("the machine's own page names it in Screen and files");
    await openSettings(app, "places", seeded.home);
    await titled(app, "Home server");
    await app.until(`${parts("Remote commands")} === ${J(J(["On", "2 approvals"]))}`, 15_000);

    step("the Studio server: Off, no approvals; turned on, an approval added for Cobalt, then revoked");
    await openSettings(app, "places", seeded.studio, "remote-commands");
    await titled(app, "Remote commands");
    await app.until(`!!document.querySelector('.us-page [role=switch]')`, 15_000);
    assert.equal(await app.run(`!!${named("Standing approvals")}`), false, "nothing to list while off");
    assert.equal(await app.run(`document.querySelector('.us-page .us-tog .us-row-s')?.textContent.trim()`), "From cloud sandboxes and other machines");
    assert.equal(await app.run(note("Status")), null, "online, a change waits on nothing");
    await app.run(`${sw}.click()`);
    assert.ok(await settle(() => node(seeded.studio)?.remote_commands === true), "node.remote_commands_configure took");
    await app.until(`!!${named("Standing approvals")} && ${named("Standing approvals")}.textContent.includes("None yet")`, 15_000);
    await app.until(`!!document.querySelector('.us-page .prc-add .sel, .us-page .prc-add [role=combobox], .us-page .prc-add button')`, 15_000);
    // Nothing picked at first ("Choose a project"): Allow, the primary action, waits on a choice.
    const allowBtn = `[...document.querySelectorAll('.us-page .prc-add button')].find((x) => x.textContent.trim() === "Allow")`;
    const pickSel = `document.querySelector('.us-page .prc-add select')`;
    const pickPlace = (v) => app.run(`(() => { const s = ${pickSel}; s.value = ${J(v)}; s.dispatchEvent(new Event("change", { bubbles: true })); return true; })()`);
    await app.until(`!!${allowBtn} && ${allowBtn}.disabled && ${pickSel}?.value === "" && ${allowBtn}.classList.contains("pri")`, 15_000);
    await pickPlace(seeded.cobalt);
    await app.until(`!${allowBtn}.disabled`, 10_000);
    // Tapped twice (M1): the place sent for is off offer until its approval is listed, so one approval is added.
    await app.run(`(() => { const b = ${allowBtn}; b.click(); b.click(); return true; })()`);
    const studioRules = () => rows(app.hub, "rule").filter((r) => r.state === "active" && String(r.kind?.standing?.gate ?? "").startsWith(`job.remote:${seeded.studio}:`));
    const studioGate = (place) => studioRules().find((r) => r.kind.standing.gate === `job.remote:${seeded.studio}:${place}`);
    assert.ok(await settle(() => studioRules().length > 0), "rule.add took");
    assert.equal(studioRules()[0].kind.standing.gate, `job.remote:${seeded.studio}:${seeded.cobalt}`, "the place picked: Cobalt");
    // Settled (P2-A): nothing is picked now, so Allow waits on a choice and a further tap approves no place no one chose.
    await app.until(`${rowValue("Cobalt")} === "Unused" && !!${allowBtn} && ${allowBtn}.disabled && ${pickSel}?.value === ""`, 15_000);
    assert.equal(await app.run(`${pickSel}.selectedOptions[0]?.textContent.trim()`), "Choose a project");
    await app.run(`(${allowBtn}.click(), true)`);
    await new Promise((r) => setTimeout(r, 1000));
    assert.deepEqual(studioRules().map((r) => r.kind.standing.gate), [`job.remote:${seeded.studio}:${seeded.cobalt}`], "one approval, and no unchosen place");
    // A place picked: Allow again, for that one.
    await pickPlace("-");
    await app.until(`!${allowBtn}.disabled`, 10_000);
    await app.run(`(${allowBtn}.click(), true)`);
    assert.ok(await settle(() => !!studioGate("-")), "the picked place was approved");
    assert.equal(studioRules().length, 2);
    await app.until(`${rowValue("Outside projects")} === "Unused"`, 15_000);
    for (const [label, place] of [["Cobalt", seeded.cobalt], ["Outside projects", "-"]]) {
      const revoke = `document.querySelector('.us-page button[aria-label="Revoke remote command approval for ${label}"]')`;
      await app.until(`!!${revoke} && !${revoke}.disabled`, 15_000);
      await app.run(`${revoke}.click()`);
      assert.ok(await settle(() => !studioGate(place)), `rule.remove took for ${label}`);
      await app.until(`!${row(label)}`, 15_000);
    }
    await noIds(app, "the Studio server's page");

    step("the Inbox: a remote command's ask offers Always, says where it holds, and answers always");
    assert.ok(seeded.asks?.job, "the seeded remote command's ask");
    await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(seeded.asks.job)} } })`);
    const buttons = `[...document.querySelectorAll('button')].filter((b) => b.getClientRects().length).map((b) => b.textContent.trim())`;
    await app.until(`${buttons}.includes("Run command") && ${buttons}.includes("Always")`, 20_000);
    await app.until(`[...document.querySelectorAll('.ask-alw')].some((p) => p.textContent === "Always approves remote commands on Home server in Harbor launch.")`, 15_000);
    // On the card itself: Always shown and pressable, described by its own line, drawn under it.
    const alwaysOn = await app.run(`(() => {
      const b = [...document.querySelectorAll('button')].find((x) => x.getClientRects().length && x.textContent.trim() === "Always");
      const line = b && document.getElementById(b.getAttribute('aria-describedby') || '');
      return b && { disabled: b.disabled || b.getAttribute('aria-disabled') === 'true', line: line?.classList.contains('ask-alw') && line.getClientRects().length ? line.textContent : null, below: !!line && line.getBoundingClientRect().top >= b.getBoundingClientRect().top };
    })()`);
    assert.deepEqual(alwaysOn, { disabled: false, line: "Always approves remote commands on Home server in Harbor launch.", below: true });
    await noIds(app, "the remote command's ask");
    await app.run(`[...document.querySelectorAll('button')].filter((b) => b.getClientRects().length).find((b) => b.textContent.trim() === "Always").click()`);
    const askRow = (id) => rows(app.hub, "ask").find((a) => a.id === id);
    assert.ok(await settle(() => askRow(seeded.asks.job)?.parts?.[0]?.answer?.value?.kind === "always", 15_000), J(askRow(seeded.asks.job)?.parts?.[0]?.answer));
    assert.ok(await settle(() => rows(app.hub, "rule").some((r) => r.state === "active" && r.kind?.standing?.gate === `job.remote:${seeded.home}:${seeded.harbor}`)), "Always made Harbor launch's standing approval");
    await app.until(`document.body.innerText.includes("Approved, and from now on")`, 15_000);
    // Its toast: up, and with no Undo (the command already ran; the hub would refuse to take the answer back).
    await app.until(`[...document.querySelectorAll('.u-toast-item')].some((t) => t.getClientRects().length)`, 10_000);
    assert.equal(await app.run(`[...document.querySelectorAll('.u-toast-a')].some((b) => b.getClientRects().length && b.textContent.includes("Undo"))`), false, "no Undo offered for a command that already ran");

    step("Find: the standing approval Always made, by its machine and project in plain words, never its key (P2-1)");
    await app.run(`document.querySelector('.srw .pal, .srw .srp') || window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true }))`);
    await app.until(`!!document.querySelector('.srw input[aria-label=Search]')`, 10_000);
    for (const q of ["remote", "Home server"]) {
      await app.run(`(() => { const i = document.querySelector('.srw input[aria-label=Search]'); i.focus(); i.select(); return true; })()`);
      await app.send("Input.insertText", { text: q });
      // Two lines, as every hit: the machine on the first, where it holds on the second.
      const hits = `[...document.querySelectorAll('.srw [role=option]')].map((o) => [o.querySelector('.rn')?.firstChild?.textContent.trim() ?? '', o.querySelector('.rw')?.textContent.trim() ?? ''])`;
      await app.until(`${hits}.some(([n, w]) => n === "Remote commands on Home server" && w === "Harbor launch")`, 15_000);
      const all = await app.run(`document.querySelector('.srw').innerText`);
      assert.doesNotMatch(all, /job\.remote|\b(nod|prj|rul)_[0-9A-HJKMNP-TV-Z]{6,}|·/, `Find for ${q}`);
      // Every Rules hit leads with a mark (a project's, or a house for Outside projects), so their words share one edge.
      const edges = await app.run(`JSON.stringify([...document.querySelectorAll('.srw [role=option]')].filter((o) => (o.querySelector('.rn')?.firstChild?.textContent ?? '').startsWith('Remote commands on')).map((o) => Math.round(o.querySelector('.rn').getBoundingClientRect().left)))`);
      assert.equal(new Set(JSON.parse(edges)).size, 1, `one left edge: ${edges}`);
    }
    await app.run(`(document.querySelector('.srw input[aria-label=Search]')?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), true)`);
    await app.until(`!document.querySelector('.srw input[aria-label=Search]')`, 10_000).catch(() => {});

    step("Undo after Always: the command already ran, so the hub keeps the answer (ask.take_back refused) and the toast offers no Undo; the approval is revoked in Places instead");
    const harborRule = () => rows(app.hub, "rule").find((r) => r.state === "active" && r.kind?.standing?.gate === `job.remote:${seeded.home}:${seeded.harbor}`);
    const takeBack = (() => {
      try {
        return JSON.parse(execFileSync(HUB, ["cmd", "ask.take_back", J({ ask: seeded.asks.job, part: askRow(seeded.asks.job).parts[0].id }), "--data", app.hub]).toString());
      } catch (e) {
        return JSON.parse(String(e.stdout || "{}") || "{}");
      }
    })();
    assert.equal(takeBack.ok, false, J(takeBack));
    assert.match(J(takeBack), /answer has been used/);
    assert.equal(refusal.takeBackWords("the answer has been used"), refusal.ALREADY_USED());
    assert.ok(askRow(seeded.asks.job)?.parts?.[0]?.answer?.value?.kind === "always", "the answer stands");
    assert.ok(harborRule(), "its approval stands");
    await openSettings(app, "places", seeded.home, "remote-commands");
    await titled(app, "Remote commands");
    const revokeHarbor = `document.querySelector('.us-page button[aria-label="Revoke remote command approval for Harbor launch"]')`;
    await app.until(`!!${revokeHarbor}`, 15_000);
    await app.run(`${revokeHarbor}.click()`);
    assert.ok(await settle(() => !harborRule(), 15_000), "revoked in Places");
    await app.until(`!${row("Harbor launch")}`, 15_000);

    step("the Inbox: a machine's remote commands asked, with what a yes does and Machine");
    assert.ok(seeded.asks?.configure, "the seeded configure ask");
    await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(seeded.asks.configure)} } })`);
    await app.until(`${buttons}.includes("Allow")`, 20_000);
    await app.until(`[...document.querySelectorAll('.ntc')].some((e) => e.textContent.trim() === "Machine")`, 15_000);
    await app.until(`document.body.innerText.includes("Allow remote commands and threads?") && document.body.innerText.includes("Allow remote commands and threads on Studio server")`, 15_000);
    await noIds(app, "the configure ask");

    step("a remote job's sheet: its machine and folder above its command");
    const job = rows(app.hub, "job").find((j) => j.node === seeded.home && j.folder);
    assert.ok(job, "a seeded remote job");
    await app.run(`__pill.go({ project: ${J(job.project ?? seeded.cobalt)}, screen: { kind: "thread", id: ${J(job.thread)} } })`);
    // Its row in the thread's activity (the lineage panel, opened by its control) opens its sheet.
    await app.until(`!!document.querySelector('button.lnc')`, 20_000);
    await app.run(`(document.querySelector('button.lnc').getAttribute('aria-pressed') === 'true' || document.querySelector('button.lnc').click(), true)`);
    await app.until(`(() => { const b = document.querySelector('li.lnr[data-key="job:${job.id}"] .lnr-b'); if (!b) return false; b.click(); return true; })()`, 20_000);
    await app.until(`!!document.querySelector('.job-sheet .js-kv')`, 20_000);
    const kv = await app.run(`[...document.querySelectorAll('.job-sheet .js-kv > div')].map((d) => [d.querySelector('dt').textContent, d.querySelector('dd').textContent])`);
    assert.deepEqual(kv, [["Machine", "Home server"], ["Folder", job.folder]]);
    await noIds(app, "the remote job's sheet");
  } finally {
    await app.close();
  }
});

/**
 * The hub's word on threads held back from the page until `__offer(true)`: the engine's own status message (the
 * welcome's `features`) with the word left out, as from a hub from before it. All else is as the engine said.
 */
const HOLD_WORD = `(() => {
  const F = ${J(rc.REMOTE_THREADS_FEATURE)};
  const Real = globalThis.Worker;
  const told = new Map();
  let offered = false;
  const as = (d) => (offered ? d : { ...d, status: { ...d.status, features: d.status.features?.filter((f) => f !== F) } });
  const tell = (fn, d) => fn(new MessageEvent("message", { data: as(d) }));
  globalThis.Worker = class extends Real {
    addEventListener(type, fn, o) {
      if (type !== "message" || typeof fn !== "function") return super.addEventListener(type, fn, o);
      super.addEventListener(type, (e) => {
        if (e.data?.op !== "status") return fn(e);
        told.set(fn, e.data);
        tell(fn, e.data);
      }, o);
    }
  };
  globalThis.__heard = () => [...told.values()].some((d) => d.status.features?.includes(F));
  globalThis.__offer = (on) => { offered = on; for (const [fn, d] of told) tell(fn, d); return true; };
})()`;

test("On a hub from before threads were held back, the switch and its ask say commands alone; the hub's next welcome changes both", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ remoteCommands: true, signal: t.signal });
  try {
    const seeded = app.world.remote;
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: HOLD_WORD });
    await app.send("Page.reload", {});
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && typeof __offer === 'function'`, 30_000);
    await app.until(`__heard()`, 30_000);
    const words = `JSON.stringify([document.querySelector('.us-page .us-tog .us-row-n')?.textContent.trim() ?? null, document.querySelector('.us-page .us-tog .us-row-s')?.textContent.trim() ?? null, document.querySelector('.us-page [role=switch]')?.getAttribute('aria-label') ?? null])`;
    const older = J(["Allow remote commands", null, "Allow remote commands on Studio server"]);
    const now = J(["Allow remote commands and threads", "From cloud sandboxes and other machines", "Allow remote commands and threads on Studio server"]);

    step("Places, the Studio server: commands alone, then threads too once the hub says so, and back");
    await openSettings(app, "places", seeded.studio, "remote-commands");
    await titled(app, "Remote commands");
    await app.until(`${words} === ${J(older)}`, 15_000);
    await app.run(`__offer(true)`);
    await app.until(`${words} === ${J(now)}`, 15_000);
    await app.run(`__offer(false)`);
    await app.until(`${words} === ${J(older)}`, 15_000);

    step("the Home server's approvals: for commands only, said only where the switch covers threads too");
    await openSettings(app, "places", seeded.home, "remote-commands");
    await app.until(`!!${named("Standing approvals")} && ${note("Standing approvals")} === null`, 15_000);
    await app.run(`__offer(true)`);
    await app.until(`${note("Standing approvals")} === "Commands only"`, 15_000);
    await app.run(`__offer(false)`);
    await app.until(`${note("Standing approvals")} === null`, 15_000);

    step("the Inbox: the ask's question the same, its button the verb alone on both");
    await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(seeded.asks.configure)} } })`);
    const buttons = `[...document.querySelectorAll('button')].filter((b) => b.getClientRects().length).map((b) => b.textContent.trim())`;
    await app.until(`${buttons}.includes("Allow") && document.body.innerText.includes("Allow remote commands?")`, 20_000);
    await app.run(`__offer(true)`);
    await app.until(`${buttons}.includes("Allow") && document.body.innerText.includes("Allow remote commands and threads?")`, 15_000);
  } finally {
    await app.close();
  }
});

/** A finger: touch on, nothing that hovers. */
async function coarse(app) {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
}

test("On the phone, a machine's remote commands ask is answered on one line: Allow, then Not now", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ remoteCommands: true, width: 390, height: 844, signal: t.signal });
  try {
    await coarse(app);
    await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(app.world.remote.asks.configure)} } })`);
    const bar = `[...document.querySelectorAll('.akb .akb-acts > button')].filter((b) => b.getClientRects().length).map((b) => ({ t: b.textContent.trim(), r: b.getBoundingClientRect() }))`;
    await app.until(`${bar}.some((b) => b.t === "Allow")`, 20_000);
    const [yes, no] = JSON.parse(await app.run(`JSON.stringify(["Allow", "Not now"].map((t) => { const r = ${bar}.find((b) => b.t === t)?.r; return r && { top: Math.round(r.top), left: Math.round(r.left), right: Math.round(r.right), h: Math.round(r.height) }; }))`));
    assert.ok(yes && no, "both answers are on show");
    assert.equal(yes.top, no.top, "on one line");
    assert.ok(yes.right < no.left && no.right <= 390, J([yes, no]));
    assert.ok(yes.h >= 44 && no.h >= 44, "a finger's height each");
  } finally {
    await app.close();
  }
});

test("On the phone, Add approval is a surface of its own, its Allow painted as tall as the picker beside it", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ remoteCommands: true, width: 390, height: 844, signal: t.signal });
  try {
    await coarse(app);
    await openSettings(app, "places", app.world.remote.home, "remote-commands");
    await app.until(`!!${row("Cobalt")} && !!document.querySelector('.us-page .prc-add .u-btn.pri:disabled')`, 20_000);
    const got = JSON.parse(await app.run(`JSON.stringify((() => {
      const add = document.querySelector('.us-page .prc-add');
      const painted = (e) => { const s = getComputedStyle(e); const h = e.getBoundingClientRect().height; return [Math.round(h), Math.round(s.backgroundClip === 'padding-box' ? h - parseFloat(s.borderTopWidth) - parseFloat(s.borderBottomWidth) : h)]; };
      return { line: getComputedStyle(add).borderTopWidth, gap: Math.round(add.getBoundingClientRect().top - add.previousElementSibling.getBoundingClientRect().bottom), allow: painted(add.querySelector('.u-btn.pri')), pick: painted(add.querySelector('select')) };
    })())`));
    assert.deepEqual(got, { line: "0px", gap: 8, allow: [44, 36], pick: [44, 36] }, "each [the finger's box, what it paints]");
  } finally {
    await app.close();
  }
});

test("On the phone, a remote job opened from Lineage: its sheet opens once Lineage has stepped back, and stays (P1-1)", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ remoteCommands: true, width: 390, height: 844, signal: t.signal });
  try {
    await coarse(app);
    const seeded = app.world.remote;
    const checks = rows(app.hub, "thread").find((t) => t.title === "Home server checks");
    assert.ok(checks, "Cobalt's Home server checks");
    const job = rows(app.hub, "job").find((j) => j.thread === checks.id && j.command === "git status --short");
    assert.ok(job, "its git status");

    step("Cobalt → Home server checks → Lineage");
    await app.run(`__pill.go({ project: ${J(seeded.cobalt)}, screen: { kind: "thread", id: ${J(checks.id)} } })`);
    await app.until(`!!document.querySelector('button.lnc')`, 20_000);
    await app.run(`document.querySelector('button.lnc').click()`);
    await app.until(`!!document.querySelector('.lns') && location.hash.endsWith('/lineage')`, 15_000);

    step("Check git status: the sheet opens over the thread, Machine and Folder above its command");
    await app.until(`(() => { const b = document.querySelector('.lns li.lnr[data-key="job:${job.id}"] .lnr-b'); if (!b) return false; b.click(); return true; })()`, 20_000);
    await app.until(`!document.querySelector('.lns') && !location.hash.endsWith('/lineage') && !!document.querySelector('.job-sheet .js-kv')`, 15_000);
    const kv = () => app.run(`[...document.querySelectorAll('.job-sheet .js-kv > div')].map((d) => [d.querySelector('dt').textContent, d.querySelector('dd').textContent])`);
    assert.deepEqual(await kv(), [["Machine", "Home server"], ["Folder", "~/code/cobalt"]]);
    // Past the step back's popstate and hashchange, and a few frames on: still open.
    await new Promise((r) => setTimeout(r, 1500));
    assert.equal(await app.run(`!!document.querySelector('.job-sheet .js-kv')`), true, "the sheet stays open");
    // Why it ended wraps whole inside the sheet: nothing scrolls sideways at 390 (a long reason once ran past the edge).
    const wide = await app.run(`JSON.stringify([...document.querySelectorAll('.job-sheet, .job-sheet *')].filter((e) => e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflowX !== 'visible' && !e.matches('pre, .jop, .jop *, code, .pz-d')).map((e) => e.className || e.tagName).slice(0, 5))`);
    assert.equal(wide, "[]", wide);
    const why = await app.run(`(() => { const q = document.querySelector('.job-sheet .jos > .q'); return q ? getComputedStyle(q).whiteSpace : 'none'; })()`);
    assert.ok(why === "none" || why === "normal", why);
    assert.deepEqual(await kv(), [["Machine", "Home server"], ["Folder", "~/code/cobalt"]]);
    await noIds(app, "the remote job's sheet on the phone");
  } finally {
    await app.close();
  }
});
