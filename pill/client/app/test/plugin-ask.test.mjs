// An agent's ask to add or approve a plugin of the member's own (itm_01MAS5QZSG2Z8S3XJC2BGHJTWC), as pure functions: what
// it asks and what its buttons say; that an approval is never ticked in passing; and how the record's facts are read
// (`plain.rs`, `plugin_facts`), whoever's words they are. plugin-ask-e2e.test.mjs draws it from the real hub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const source = (rel) => asEnglish(readFileSync(resolve(HERE, "../src", rel), "utf8"));

const NODE = "nod_01ARZ3NDEKTSV4RRFFQ69G5F01";
const part = (name, blocks = [], more = {}) => ({ id: "p1", required: true, blocks, spec: { kind: "change", of: { kind: "setting", command: { name, args: { plugin: "com.example.weatherdesk", node: NODE } } }, after: "", ...more } });
const add = (...a) => part("integration.plugin_add", ...a);
const approve = (...a) => part("integration.plugin_approve", ...a);
const ask = (p, more = {}) => ({ id: "ask_1", record_raised: true, state: "open", title: "Approve Weatherdesk", parts: [p], ...more });
const nothingHeld = () => ({});

const [N, Q, R, C] = await loadMany(["asks/native", "asks/quick", "asks/rowAnswer", "asks/rowChoices"]);
const P = await load("asks/PluginAsk", {
  "../kit": "const Facts = null;",
  "../settings/integrations/api": "const useMachines = () => () => [], useCatalog = () => () => [];",
  "../settings/integrations/pluginMachine": "const pluginShut = () => undefined;",
  "../settings/integrations/PluginRuns": "const DetailGroups = null, DetailsFold = null, Lines = null, NETWORK_OFFLINE = 'None', NEVER = 'Cannot use it', SETUP_HELP = () => 'Run when you set it up, outside the limits agents are held to.', called = null, code = null, hashed = null, named = null, otherMachinesFact = (k, says) => ({ k, ...says }), otherMachinesSays = null, portLine = null, setting = null, slashed = null, spaced = null, worded = null;",
});

test("it says what it asks and what a yes does, and what it is about", () => {
  assert.equal(N.changeQuestion(add()), "Add this plugin in test?");
  assert.equal(N.changeQuestion(approve()), "Approve this plugin?");
  assert.equal(N.primaryLabel(add(), "Make it"), "Add in test");
  assert.equal(N.primaryLabel(approve(), "Make it"), "Approve");
  // One name for it: its chip on the ask and its card, and its row in the list.
  for (const p of [add(), approve(), part("integration.plugin_remove")]) assert.equal(N.categoryOf(ask(p)), R.PLUGIN_ROW());
  assert.equal(R.PLUGIN_ROW(), "Custom plugin");
  for (const p of [part("integration.install"), part("integration.set_access"), part("connection.make")]) assert.equal(N.categoryOf(ask(p)), "Integration");
  assert.equal(N.categoryOf(ask(part("workspace.set_asks_first"))), "Setting", "any other setting as it was");
  assert.deepEqual([add(), approve(), part("integration.plugin_remove"), part("rule.add"), { spec: { kind: "approve", action: "integration.plugin_approve" } }, null].map((p) => N.pluginAsked(p)), ["add", "approve", null, null, null, null]);
  assert.equal(N.pluginPart({}, approve()), null, "only an ask the record raised itself is drawn as one");
});

test("approving a plugin always means opening its ask: no tick, no sweep, no key, no menu", () => {
  const a = ask(approve());
  assert.deepEqual(R.rowAnswer(a, nothingHeld), { ok: false, why: R.PLUGIN_ROW() });
  // Nor with an answer the member already picked on the open ask, nor beside another question.
  assert.equal(R.rowAnswer(a, () => ({ picked: ["yes"] })).ok, false);
  assert.equal(R.rowAnswer(ask(null, { parts: [{ id: "p0", required: true, spec: { kind: "approve", does: "x" } }, approve()] }), nothingHeld).ok, false);
  assert.equal(Q.reviewFirst(approve()), true);
  assert.equal(Q.quickPlan(a), null);
  assert.equal(Q.approvablePart(a), null);
  assert.equal(Q.recommendationOf({ ...approve(), recommended: "yes" }), null);
  assert.equal(C.rowChoices(a, R.rowAnswer(a, nothingHeld)), null);
  // Adding one in test lets no agent use it: its row says what the tick does, and ticks.
  const added = R.rowAnswer(ask(add()), nothingHeld);
  assert.deepEqual([added.ok, added.says], [true, ["Add in test"]]);
  assert.equal(Q.reviewFirst(add()), false);
  // Both lists give it its own sign.
  for (const f of ["asks/NeedsYou.tsx", "asks/MobileInbox.tsx"]) assert.match(source(f), /why(?:\(\))? === PLUGIN_ROW\(\)[)}][\s\S]{0,80}<Ic i="i-plugin"/, f);
});

const meta = (title, items) => ({ kind: "meta", ...(title ? { title } : {}), items: items.map(([label, value, note]) => ({ label, value, ...(note ? { note } : {}) })) });
const SHOWN = [["Kind", "Command-line tool"], ["Runs on", "Studio"], ["Can do", "Full access"], ["Other machines", "Can use it through Studio"]];
const BLOCKS = [
  meta("", SHOWN),
  meta("What it runs", [["Command", "  weather --json"], ["Triggers", "Storm near \u00b7 Listens:\n  storms", "Each runs the program with these arguments added."]]),
  meta("Other machines", [["Access", "Can use it through Studio"], ["Network", "  api.weather.example", "Plus the site or server a profile names."]]),
  meta("Plugin file", [["Plugin ID", "  com.example.weatherdesk"]]),
];

test("the facts that decide it stand first, and everything technical is in Settings' groups", () => {
  const said = P.pluginSaid(approve(BLOCKS));
  assert.deepEqual(said.shown.map((f) => [f.k, ...f.lines]), SHOWN);
  assert.deepEqual(said.groups.map((g) => [g.name, g.facts.map((f) => f.k)]), [["What it runs", ["Command", "Triggers"]], ["Other machines", ["Access", "Network"]], ["Plugin file", ["Plugin ID"]]]);
  assert.deepEqual(said.groups[0].facts[1], { k: "Triggers", lines: ["Storm near \u00b7 Listens:", "  weather --json storms"], help: "" }, "the whole command it runs, as Settings has it");
  assert.deepEqual(said.older, []);
  // One line to open: the whole words' own is never drawn beside it.
  assert.equal(N.nativeStructured({ record_raised: true }, approve(BLOCKS)), true);
  assert.match(source("asks/AskCard.tsx"), /export function FullWords[\s\S]{0,80}<Show when=\{!pluginAsked\(props\.part\)\}>/s);
});

test("a hub from before the groups: its blocks folded away as they are", () => {
  const code = { kind: "code", title: "What it runs", text: "Variables\n  A=1" };
  const said = P.pluginSaid(approve([meta("", [["Plugin", "Weatherdesk"]]), code]));
  assert.deepEqual([said.shown.map((f) => f.k), said.groups, said.older], [["Plugin"], [], [code]]);
  // One of them cut: its ask's words, whole, stand under them, each line as it is, and nothing unfolded is said twice.
  const cut = { ...code, text: `Variables\n  A=1\n${N.TRUNCATED}` };
  const more = P.pluginSaid(approve([meta("", [["Plugin", "Weatherdesk"], ["File", "/w/a"]]), cut], { after: "Plugin: Weatherdesk; File: /w/b; Command: rsync notes backup.example:; Variables: A=1\nPATH=/usr/bin:" }));
  assert.deepEqual([more.shown.map((f) => f.k), more.older], [["Plugin", "File"], [cut]]);
  const asIs = (k, ...lines) => ({ k, lines, help: "", asIs: true });
  assert.deepEqual(more.groups, [{ name: "Everything it says", facts: [asIs("File", "/w/b"), asIs("Command", "rsync notes backup.example:"), asIs("Variables", "A=1", "PATH=/usr/bin:")] }]);
  // Words that are no fields are still all there.
  assert.deepEqual(P.pluginSaid(approve([cut], { after: "all it runs" })).groups[0].facts, [asIs("Full change", "all it runs")]);
  assert.match(source("asks/PluginAsk.tsx"), /<Show when=\{said\(\)\.older\.length\}>\{props\.older\(said\(\)\.older\)\}<\/Show>\s*<DetailGroups groups=\{groups\(\)\} \/>/, "drawn under the older blocks, never in their place");
});

test("where a value was cut, it is whole in its place: its group, its note and whose words each line is as ever", () => {
  const note = "Each runs the program with these arguments added.";
  const cutTo = (value) => `${value}\n${N.TRUNCATED}`;
  const cut = [
    meta("", SHOWN),
    meta("What it runs", [["Command", "  rsync -a notes backup.example:"], ["Variables", cutTo("  A=1")], ["Triggers", cutTo("Storm near \u00b7 Listens:\n  sto"), note]]),
    meta("Sign-in", [["Read-only limits", cutTo("browser:\nOnly")]]),
    meta("Other machines", [["Access", "Can use it through Studio"], ["Network", "None"]]),
  ];
  const after = "Kind: Command-line tool; Runs on: Studio; Can do: Full access; Other machines: Can use it through Studio; Command:   rsync -a notes backup.example:; Variables:   A=1\n  PATH=/usr/bin:; Triggers: Storm near \u00b7 Listens:\n  storms\nTide high \u00b7 Listens:\n  tides; Read only limits: browser:\nOnly the Read-only scopes; Network: None";
  const p = approve(cut, { after });
  assert.equal(N.nativeStructured({ record_raised: true }, p), true, "its words are never a wall beside it");
  const said = P.pluginSaid(p);
  assert.deepEqual([said.shown.map((f) => [f.k, ...f.lines]), said.older], [SHOWN, []]);
  assert.deepEqual(said.groups.map((g) => [g.name, g.facts.map((f) => f.k)]), [["What it runs", ["Command", "Variables", "Triggers"]], ["Sign-in", ["Read-only limits"]], ["Other machines", ["Access", "Network"]]]);
  const [command, variables, triggers] = said.groups[0].facts;
  const by = (f) => f.lines.map((l) => P.saidLine(f.k, l)).map((l) => [l.by, l.text]);
  assert.deepEqual(by(command), [["manifest", "rsync -a notes backup.example:"]]);
  assert.deepEqual(by(variables), [["manifest", "A=1"], ["manifest", "PATH=/usr/bin:"]]);
  assert.deepEqual([by(triggers), triggers.help], [[["head", "Storm near \u00b7 Listens"], ["manifest", "rsync -a notes backup.example: storms"], ["head", "Tide high \u00b7 Listens"], ["manifest", "rsync -a notes backup.example: tides"]], ""]);
  assert.deepEqual(by(said.groups[1].facts[0]), [["head", "browser"], ["hub", "Only the Read-only scopes"]]);
  assert.deepEqual(P.gateOf(said), { mode: "cli", offline: true }, "an offline tool is still known as one");

  // What the agent says of where it came from has another label in the words.
  const from = P.pluginSaid(add([meta("", [["From", cutTo("a repo\nb"), "According to the agent."]])], { after: "From (according to the agent): a repo\nb and more; Command: weather" }));
  assert.deepEqual([from.shown, from.groups], [[{ k: "From", lines: ["a repo", "b and more"], help: "According to the agent." }], []]);

  // What reads as a field of its own has one space escaped in the words alone (`plugin_words`): the value is known all
  // the same, and shown as its block shows it. An escape the manifest writes itself stays its own.
  for (const [block, words, lines] of [
    ["  say 'a; Kind: b", "  say 'a;\\u{20}Kind: b;\\u{20}Can do: c'\n  then", ["  say 'a; Kind: b; Can do: c'", "  then"]],
    ["  say 'a;\\u{20}Kind: b", "  say 'a;\\u{20}Kind: b c'", ["  say 'a;\\u{20}Kind: b c'"]],
  ]) {
    const held = P.pluginSaid(approve([meta("What it runs", [["Command", cutTo(block)]])], { after: `Command: ${words}; Network: None` }));
    assert.deepEqual([held.groups.map((g) => g.name), held.groups[0].facts[0].lines], [["What it runs"], lines]);
  }

  // Words that do not go on as the block began, or do not say it: they stand whole, as they are, under what the blocks hold.
  for (const words of ["Command: weather; Variables: B=2", "Command: weather"]) {
    const lost = P.pluginSaid(approve([meta("What it runs", [["Variables", cutTo("  A=1")]])], { after: words }));
    assert.deepEqual(lost.groups.map((g) => g.name), ["What it runs", "Everything it says"]);
    assert.deepEqual(lost.groups[1].facts.map((f) => [f.k, f.lines, f.asIs]), words.split("; ").map((w) => w.split(": ")).map(([k, v]) => [k, [v], true]));
  }
});

test("a trigger and a step each say the whole command they run, as Settings does", () => {
  const added = "Each runs the program with these arguments added.";
  const ran = "Run when you set it up, with these arguments added, outside the limits agents are held to.";
  const full = (k, value, help, { run } = { run: "  weather --json" }) => { const f = P.inFull({ k, lines: value.split("\n"), help }, run); return [f.lines.join("\n"), f.help]; };
  assert.deepEqual(full("Triggers", "Storm near \u00b7 Listens:\nTide high \u00b7 Listens:\n  tides", added), ["Storm near \u00b7 Listens:\n  weather --json\nTide high \u00b7 Listens:\n  weather --json tides", ""], "one with nothing of its own runs the program as it is");
  assert.deepEqual(full("Steps", "Sign in:\n  login\nCheck:\nCalls whoami {}", ran), ["Sign in:\n  weather --json login\nCheck:\nCalls whoami {}", "Run when you set it up, outside the limits agents are held to."], "a tool called is no argument");
  // As the record wrote it, note and all: a tool's calls alone, no program known, a value still cut, more than a page should hold.
  const calls = ["Polls:\nCalls list_storms", ""];
  assert.deepEqual(full("Triggers", ...calls), calls);
  assert.deepEqual(full("Triggers", "A:\n  a", added, {}), ["A:\n  a", added]);
  assert.deepEqual(full("Triggers", `A:\n  a\n${N.TRUNCATED}`, added), [`A:\n  a\n${N.TRUNCATED}`, added]);
  assert.deepEqual(full("Triggers", "A:\n  a", added, { run: `  ${"x".repeat(40_000)}` }), ["A:\n  a", added]);
  // Its notes and Settings' are these.
  const plain = readFileSync(resolve(HERE, "../../../crates/record/src/reduce/plain.rs"), "utf8");
  for (const word of [added, ran]) assert.ok(plain.includes(`"${word}"`), word);
  assert.ok(source("settings/integrations/PluginRuns.tsx").includes(`SETUP_HELP = () => "${full("Steps", "Check:\n  a", ran)[1]}"`));
});

test("each line is read by whose words it is, and a manifest's never as the hub's", () => {
  assert.deepEqual(P.saidLine("Installs", "Downloads version 1.4.2, checked by SHA-256"), { by: "hub", text: "Downloads version 1.4.2, checked by SHA-256" });
  assert.deepEqual(P.saidLine("Installs", "Linux, x86-64:"), { by: "head", text: "Linux, x86-64" });
  assert.deepEqual(P.saidLine("Installs", "  https://example.com/a"), { by: "manifest", text: "https://example.com/a" });
  // The Python a uv install pins: its label, then the manifest's word for it.
  assert.deepEqual(["Python package pydesk-cli==2.3.0, with uv", "Python:", "  3.13"].map((l) => P.saidLine("Installs", l)), [{ by: "hub", text: "Python package pydesk-cli==2.3.0, with uv" }, { by: "head", text: "Python" }, { by: "manifest", text: "3.13" }]);
  assert.deepEqual(P.saidLine("Triggers", "Calls list_storms {}"), { by: "call", text: "list_storms {}" });
  // Set in, it is the manifest's, whatever it says.
  for (const text of ["Calls whoami", "Checked by Pill:", "  Downloads nothing", "Registered by Pill with the server"]) assert.deepEqual(P.saidLine("Triggers", `  ${text}`), { by: "manifest", text });
  assert.deepEqual(P.saidLine("Client", "Calls whoami"), { by: "hub", text: "Calls whoami" });
  // A colon ends what a line belongs to only where lines belong to something: elsewhere it is the text's own.
  for (const k of ["From", "Written by", "Runs on", "Access", "Machine", "Extra ports"]) assert.deepEqual(P.saidLine(k, "a repo:"), { by: "hub", text: "a repo:" });
  assert.deepEqual(P.portOf("993 TLS"), { port: "993", held: "TLS" });
  assert.deepEqual(P.portOf("smtp_port (defaults 587, 2587) SMTP STARTTLS"), { port: "smtp_port", from: "defaults 587, 2587", held: "SMTP STARTTLS" });
});

test("how its machine stands is asked only of a plugin that runs on one, in words the record is known to write", () => {
  const gate = (shown, network) => P.gateOf(P.pluginSaid(approve([meta("", shown), meta("Other machines", [["Access", "x"], ["Network", network]])])));
  assert.deepEqual(gate(SHOWN, "  api.weather.example"), { mode: "cli", offline: false });
  assert.deepEqual(gate(SHOWN, "None"), { mode: "cli", offline: true });
  assert.deepEqual(gate([["Kind", "MCP server"], ["Runs on", "Studio"], ["Other machines", "x"]], "None"), { mode: "stdio_mcp", offline: true });
  assert.equal(gate([["Kind", "MCP server"], ["Runs on", "mcp.weather.example"]], "None"), null, "a hosted server's, from a hub that does not say it there");
  const hosted = [meta("", [["Kind", "MCP server"], ["Runs on", "mcp.weather.example"], ["Other machines", "Can use it"]]), meta("What it runs", [["Address", "  https://mcp.weather.example/mcp"]]), meta("Other machines", [["Access", "Hosted server, all machines"]])];
  assert.equal(P.gateOf(P.pluginSaid(approve(hosted))), null, "a hosted server runs on none");
  assert.equal(gate([...SHOWN.filter(([k]) => k !== "Other machines"), ["Other machines", "Cannot use it"]], "None"), null, "one that lets no other machine in keeps its hub's words, however its machine stands");
  assert.equal(gate([["Kind", "something new"], ["Other machines", "x"]], "None"), null);
  // The words the record writes, and Settings' own.
  const plain = readFileSync(resolve(HERE, "../../../crates/record/src/reduce/plain.rs"), "utf8");
  for (const word of ['"Command-line tool"', '"MCP server"', '"Cannot use it"', '"Cannot use it until approved"', '"Hosted server, all machines"', '"Can use it"', '"Only the site or server a profile names"', '"Plus the site or server a profile names."', '"Besides 443."']) assert.ok(plain.includes(word), word);
});

test("opened first, it asks for what its machine can do; its card, which holds every word, offers no Read it all", () => {
  assert.match(source("asks/PluginAsk.tsx"), /const machines = useMachines\(\);[\s\S]{0,300}\n  useCatalog\(\);/);
  assert.match(source("asks/AskCard.tsx"), /if \(parts\[0\] && pluginPart\(ask, parts\[0\]\)\) return false;\n  return words\(ask\) > LARGE;/);
});

test("a hosted server's address says what fills it in, and its sign-in where else it goes, each line by whose words it is", () => {
  const said = P.pluginSaid(approve([meta("", [["Kind", "MCP server"]]), meta("What it runs", [["Address", "  https://books.example.{region.tld}/mcp\n{region.tld} is one of:\n  com eu"]]), meta("Sign-in", [["Addresses", "Besides the server's own:\n  login.example.net"]])]));
  const by = (f) => f.lines.map((l) => P.saidLine(f.k, l)).map((l) => [l.by, l.text]);
  assert.deepEqual(by(said.groups[0].facts[0]), [["manifest", "https://books.example.{region.tld}/mcp"], ["head", "{region.tld} is one of"], ["manifest", "com eu"]]);
  assert.deepEqual(by(said.groups[1].facts[0]), [["head", "Besides the server's own"], ["manifest", "login.example.net"]]);
});

test("what of its machine's own it uses: each line by whose words it is, one path or permission as many", () => {
  const said = P.pluginSaid(approve([meta("", SHOWN), meta("Machine access", [["Needs", "A Mac"], ["Files", "  ~/Library/Messages\n  ~/Notes:", "Outside its own folders."], ["Mac permissions", "Full Disk Access\nCalendars"]])]));
  const [needs, files, permits] = said.groups[0].facts;
  const by = (f) => f.lines.map((l) => P.saidLine(f.k, l)).map((l) => [l.by, l.text]);
  assert.equal(said.groups[0].name, "Machine access");
  assert.deepEqual([by(needs), by(files), files.help], [[["hub", "A Mac"]], [["manifest", "~/Library/Messages"], ["manifest", "~/Notes:"]], "Outside its own folders."]);
  assert.deepEqual(by(permits), [["hub", "Full Disk Access"], ["hub", "Calendars"]]);
  // What of it is not sandboxed: a line of its own under who may use it, both the hub's.
  const others = P.pluginSaid(approve([meta("", [["Other machines", "Can use it through Studio\nTriggers not sandboxed"]])])).shown[0];
  assert.deepEqual(by(others), [["hub", "Can use it through Studio"], ["hub", "Triggers not sandboxed"]]);
});

test("itm_01MB00TYSCGKXF821RDPYJYA4J: what is not sandboxed is still said where its machine lets no other in", () => {
  const facts = (lines) => {
    const said = P.pluginSaid(approve([meta("", [...SHOWN.filter(([k]) => k !== "Other machines"), ["Other machines", lines]]), meta("Other machines", [["Access", lines], ["Network", "None"]])]));
    return [said.shown.find((f) => f.k === "Other machines"), said.groups[0].facts.find((f) => f.k === "Access")];
  };
  const SAYS = { cannot: { v: "Cannot use it yet", help: "Not supported on Studio." }, offline: { v: "Not known yet", help: "Studio is offline." }, unknown: { v: "Not known yet", help: "Waiting to hear from Studio." } };
  const held = "Can use it through Studio", out = `${held}\nTriggers not sandboxed`;
  // The record's own second line, under both labels; a tool with none says none.
  for (const [why, says] of Object.entries(SAYS)) {
    assert.deepEqual(facts(out).map((f) => P.othersFact(f, { why, says })), [{ k: "Other machines", ...says, also: "Triggers not sandboxed" }, { k: "Access", ...says, also: "Triggers not sandboxed" }], why);
    assert.deepEqual(facts(held).map((f) => P.othersFact(f, { why, says })), [{ k: "Other machines", ...says }, { k: "Access", ...says }], why);
    assert.deepEqual(facts("Cannot use it until approved").map((f) => P.othersFact(f, { why, says }).also), [undefined, undefined], "one to add in test");
  }
  // On a machine that is gone nothing of it runs.
  const says = { v: "Cannot use it", help: "Its machine is gone." };
  assert.deepEqual(P.othersFact(facts(out)[0], { why: "gone", says }), { k: "Other machines", ...says });
  // It is what draws both.
  assert.match(source("asks/PluginAsk.tsx"), /\(f\.k === OTHERS \|\| f\.k === ACCESS\) && !f\.asIs \? shut\(\) : null;\n    return now \? othersFact\(f, now\) : detailFact\(f\);/);
});

test("its groups, labels and notes are Settings' own", () => {
  const plain = readFileSync(resolve(HERE, "../../../crates/record/src/reduce/plain.rs"), "utf8");
  const runs = source("settings/integrations/PluginRuns.tsx");
  for (const word of ["What it runs", "Sign-in", "Other machines", "Plugin file", "Command", "Address", "Variables", "Installs", "Triggers", "Profile files", "More variables", "Secret variables", "Steps", "Addresses", "Parameters", "Scopes", "Client", "Redirect URI", "Read-only limits", "Accepts tokens for", "Access", "Helper programs", "Network", "Extra ports", "Machine access", "Needs", "A Mac", "Not sandboxed", "Triggers not sandboxed", "Files", "Outside its own folders.", "Mac permissions", "Full Disk Access", "Automation", "Accessibility", "Contacts", "Calendars", "Reminders", "File", "Checksum", "Machine", "Names only. Values stay in the keystore.", "Only when signed in this way.", "Added to the address the sign-in opens.", "Besides the server's own", "is one of", "starts as", "Besides the server's own address.", "Client secret, form field", "Client secret, HTTP Basic", "Registered beforehand", "Server must confirm the scopes it granted"]) {
    assert.ok(plain.includes(`"${word}"`), `the record: ${word}`);
    assert.ok(runs.includes(`"${word}"`) || runs.includes(`${word}"`) || runs.includes(`${word}\``), `Settings: ${word}`);
  }
  // What the ask's words call each, where a cut value is read from them; and every fact with lines under others is known.
  for (const [k, worded] of Object.entries(P.WORDED)) assert.ok(plain.includes(`"${k}", "${worded}"`) || new RegExp(`worded: "${worded}"[^\\n]*"${k}"`).test(plain), `${k}: ${worded}`);
  for (const k of P.HEADED) assert.ok(plain.includes(`"${k}"`), k);
});

test("its facts and what holds them are flex columns, never grids of one column: nested this deep those froze WebKit", () => {
  // plugin-ask-webkit.test.mjs opens it in WebKit, where there is one.
  const css = (rel) => readFileSync(resolve(HERE, "../src/design", rel), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  for (const [file, name] of [["unified.css", ".u-facts"], ["asks-blocks.css", ".rbks"], ["asks-blocks.css", ".rbk-plg"]]) {
    const rules = [...css(file).matchAll(/(?:^|\n)([^\n{}]+?)\s*\{([^{}]*)\}/g)].filter((r) => r[1] === name).map((r) => r[2].replace(/\s/g, ""));
    assert.equal(rules.length, 1, `${name} has one rule of its own`);
    assert.match(rules[0], /(?:^|;)display:flex;flex-direction:column;/, name);
  }
});
