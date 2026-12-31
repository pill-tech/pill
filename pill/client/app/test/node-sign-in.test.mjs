// A node's own sign-in (Muse Code's, from before the hub signed every account harness in itself), with no page and no
// hub: the words for each state a node says, what each row offers, a row read again taking its machine's place, the
// usage meters; and Settings and onboarding drawing the hub's one sign-in alone, never a second on each node.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const N = await load("settings/nodeSignIn");
const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));

const row = (node, name, state, more = {}) => ({ node, name, online: state !== "offline", supported: !["offline", "unsupported"].includes(state), state, ...more });

test("each state is said in plain words, and a signed-in row says who", () => {
  assert.equal(N.stateWords(row("n1", "Laptop", "signed_in", { label: "a@example.com" })), "a@example.com");
  assert.equal(N.stateWords(row("n1", "Laptop", "signed_in")), "Signed in");
  assert.equal(N.stateWords(row("n1", "Laptop", "signed_out")), "Not signed in");
  assert.equal(N.stateWords(row("n1", "Laptop", "waiting")), "Waiting for approval");
  assert.equal(N.stateWords(row("n1", "Laptop", "not_installed")), "Not installed");
  assert.equal(N.stateWords(row("n1", "Laptop", "offline")), "Offline");
  assert.equal(N.stateWords(row("n1", "Laptop", "offline"), "Updating"), "Updating", "why it is away, as its State on Places says it");
  assert.equal(N.stateWords(row("n1", "Laptop", "signed_out"), "Offline"), "Not signed in", "only of one that is away");
  assert.equal(N.stateWords(row("n1", "Laptop", "unsupported")), "Needs a Pill update");
  assert.equal(N.stateWords(row("n1", "Laptop", "error")), "Couldn't check");
  assert.equal(N.stateWords(row("n1", "Laptop", "from_a_newer_node")), "Unknown");
  for (const state of ["signed_in", "signed_out", "waiting", "not_installed", "offline", "unsupported", "error"]) {
    assert.ok(!/[·—–]/.test(N.stateWords(row("n", "N", state))), state);
  }
});

test("each row offers only what its state allows", () => {
  const offers = (state) => ["canSignIn", "isWaiting", "canSignOut", "canRetry", "showsCliHint"].filter((f) => N[f]({ state }));
  assert.deepEqual(offers("signed_out"), ["canSignIn"]);
  assert.deepEqual(offers("waiting"), ["isWaiting"]);
  assert.deepEqual(offers("signed_in"), ["canSignOut"]);
  assert.deepEqual(offers("error"), ["canRetry"]);
  assert.deepEqual(offers("offline"), ["showsCliHint"]);
  assert.deepEqual(offers("unsupported"), ["showsCliHint"]);
  assert.deepEqual(offers("not_installed"), []);
  assert.equal(N.cliHint("muse"), "pill-node sign-in muse");
});

test("only machines whose sign-in waits are read again, every two seconds", () => {
  assert.equal(N.POLL_MS, 2000);
  assert.deepEqual(N.waitingNodes(null), []);
  assert.deepEqual(N.waitingNodes([row("a", "A", "waiting"), row("b", "B", "signed_in"), row("c", "C", "waiting")]), ["a", "c"]);
});

test("a row read again takes its machine's place, a new machine joins, and the list stays by name", () => {
  const shown = [row("a", "Away box", "offline"), row("l", "laptop", "waiting", { user_code: "ABCD-1234" }), row("o", "Old desk", "unsupported")];
  const merged = N.mergeRows(shown, [row("l", "laptop", "signed_in", { label: "a@example.com" }), row("b", "Basement", "signed_out")]);
  assert.deepEqual(
    merged.map((r) => [r.node, r.state]),
    [
      ["a", "offline"],
      ["b", "signed_out"],
      ["l", "signed_in"],
      ["o", "unsupported"],
    ],
  );
  assert.equal(merged.find((r) => r.node === "l").user_code, undefined, "the code goes once it no longer waits");
  assert.deepEqual(N.mergeRows(null, [row("x", "X", "signed_out")]).map((r) => r.node), ["x"]);
  assert.deepEqual(shown.map((r) => r.state), ["offline", "waiting", "unsupported"], "the rows shown are not changed in place");
});

test("usage meters pin at full past quota but say the percent, and a reset only when there is one", () => {
  const meters = N.usageMeters({
    tier: "pro",
    windows: [
      { label: "Session", used_percent: 42.4, resets_at_ms: 1794873600000 },
      { label: "Week", used_percent: 104.5 },
      { label: "Odd", used_percent: -3, resets_at_ms: 0 },
    ],
  });
  assert.deepEqual(meters, [
    { label: "Session", fill: 42, percent: 42, over: false, resetsAt: 1794873600000 },
    { label: "Week", fill: 100, percent: 105, over: true, resetsAt: null },
    { label: "Odd", fill: 0, percent: 0, over: false, resetsAt: null },
  ]);
  assert.deepEqual(N.usageMeters(undefined), []);
  assert.equal(N.tierWords("pro"), "Pro");
  assert.equal(N.tierWords(""), "");
  assert.equal(N.tierWords(undefined), "");
});

test("only an https sign-in page with a host is offered as a link", () => {
  assert.equal(N.safeSignInHref("https://muse.invalid/device"), "https://muse.invalid/device");
  assert.equal(N.safeSignInHref("  https://muse.invalid/device?code=1  "), "https://muse.invalid/device?code=1");
  assert.equal(N.safeSignInHref("HTTPS://Muse.Invalid"), "https://muse.invalid/");
  for (const bad of ["javascript:alert(1)", "JavaScript:alert(1)", "file:///etc/passwd", "http://muse.invalid/device", "data:text/html,hi", "vscode://open", "https://", "muse.invalid/device", "not a url", "", "   ", null, undefined, 42, {}]) {
    assert.equal(N.safeSignInHref(bad), "", String(bad));
  }
  assert.equal(N.COPIED_MS, 1500);
});

test("the account panel check holds when Wave A adds pillRouter to it", () => {
  const re = /<AccountPanel\s+harness=\{props\.harness\}\s+label=\{props\.label\}\s+accounts=\{props\.accounts\}[^>]*\/>/;
  assert.match("<AccountPanel harness={props.harness} label={props.label} accounts={props.accounts} />", re);
  assert.match("<AccountPanel harness={props.harness} label={props.label} accounts={props.accounts} pillRouter={props.pillRouter} />", re);
  assert.doesNotMatch("<AccountPanel harness={props.harness} label={props.label} />", re);
});

test("one sign-in at the hub for every account harness: Muse Code and OpenCode included, never a second on each node", async () => {
  const H = await load("settings/harnessAuth");
  // Every harness pill ships reaches the gateway, and every account harness has the Account / API Provider choice.
  assert.deepEqual([...H.PILL_ROUTER_UNREACHABLE], []);
  assert.deepEqual([...H.SIGNS_IN_ON_NODES], []);
  for (const name of ["claude-code", "codex", "antigravity", "muse", "Muse Code", "opencode", "OpenCode"]) {
    assert.ok(!H.ownSignInOnly(name) && H.hasToggle(name) && H.accountCapable(name) && !H.signsInOnNodes(name), name);
    // The hub's account panel alone, whatever the hub or the nodes say.
    for (const [hub, nodes] of [[false, true], [true, true], [true, false]]) assert.deepEqual(H.accountViews(name, hub, nodes), { account: true, nodes: false }, name);
  }
  // Settings, Harnesses and onboarding draw the account panel alone on their Account side: no node panel, no node reads.
  const page = read("settings/Harnesses.tsx");
  const step = asEnglish(read("onboarding/HarnessesStep.tsx"));
  for (const [src, where] of [[page, "Harnesses.tsx"], [step, "HarnessesStep.tsx"]]) {
    assert.ok(!/<NodeSignInPanel\b/.test(src), `no node panel in ${where}`);
    assert.ok(!/from "\.\.?\/(settings\/)?NodeSignIn"/.test(src), `${where} imports nothing of the node panel`);
    assert.ok(!/ensureNodeSignIn|watchNodeSignIn|nodeOwnSignIn|nodeSignInWordsOf/.test(src), `${where} reads no node's sign-in`);
    assert.ok(!/"On each machine"|"On each node"/.test(src), `${where} says no "On each machine"`);
    assert.ok(!/\bhubAccount\b|\bnodePanel\b|\bhubHolds\b/.test(src), `${where} keeps no node-panel predicate`);
  }
  assert.match(page, /when=\{!ownOnly\(\) && side\(\) === "account" && accountCapable\(props\.harness\)\}[\s\S]*?>\s*\{\/\*[^*]*\*\/\}\s*<AccountPanel harness=\{props\.harness\} label=\{props\.label\} accounts=\{props\.accounts\} onManageAccount=\{manageAccount\} \/>\s*<\/Show>/);
  assert.match(step, /when=\{shown\(\) === "account" && account\(\)\}[\s\S]*?<div class="stk s10g acx">\s*\{\/\*[^*]*\*\/\}\s*<AccountPanel harness=\{name\(\)\} label=\{props\.label\} accounts=\{s\.accounts\(\)\} direct=\{props\.direct \? accountName\(\) : undefined\} beside=\{others\(\)\} \/>\s*<\/div>/);
  // The Harnesses list's row says what the hub says, never a node's own sign-in.
  assert.match(page, /const auth = \(\) => harnessRowWords\(d\.authOf\(h\(\)\), pr\(\), null, \{ harness: h\(\), accounts: d\.accounts\(\) \}\);/);
});

test("a harness a member added on its own sign-in keeps its one line; stranded, it goes back with one tap", () => {
  const page = read("settings/Harnesses.tsx");
  assert.match(page, /const ownOnly = \(\) => ownSignInOnly\(props\.harness, props\.row\?\.settings\);/);
  assert.match(page, /const stranded = \(\) => ownOnly\(\) && \(auth\(\)\.mode === "api" \|\| auth\(\)\.mode === "pill_router"\);/);
  assert.match(page, /<Show when=\{ownOnly\(\)\}>\s*<Show\s+when=\{stranded\(\)\}\s+fallback=\{<p class="u-set-lead hx-own">Runs on its own sign-in on each machine\.<\/p>\}\s*>[\s\S]*?Use its own sign-in/);
  // Other props may join it (Wave A adds pillRouter): only those it had are held to.
  assert.match(page, /<AccountPanel\s+harness=\{props\.harness\}\s+label=\{props\.label\}\s+accounts=\{props\.accounts\}[^>]*\/>/, "the account panel is as it was");
  assert.ok(page.includes("const stuck = () => side() === \"api\" && accountAlone(props.harness);"), "stuck() is as it was");
  assert.ok(!page.includes("Signs in on each node:"), "the command alone is no longer the way in");
  const step = asEnglish(read("onboarding/HarnessesStep.tsx"));
  assert.match(step, /const stranded = \(\) => own\(\) && \(auth\(\)\.mode === "api" \|\| auth\(\)\.mode === "pill_router"\);/);
  assert.match(step, /when=\{!stranded\(\)\}[\s\S]*Use its own sign-in[\s\S]*<Why why=\{why\(\)\} \/>/);
  assert.match(step, /const ownSignIn = \(\) => \{\s*const args = setAuthArgs\(name\(\), "account"\);\s*if \(args\) void act\("harness\.set_auth", args\)/);
  assert.match(step, /<p class="q hx-own">Runs on its own sign-in on each machine\.<\/p>/);
  assert.ok(!/[·—–]/.test(step.replace(/\/\/.*$|\/\*[\s\S]*?\*\//gm, "")), "no mid-dot or dash in what the step says");
});

test("onboarding's rows say each way a harness can get in, none pushed over the others: Pi on a provider, or on pill-router once it is connected", async () => {
  const D = await load("onboarding/data");
  const of = (id) => D.HARNESSES.find((h) => h.id === id);
  assert.equal(of("opencode").account, "OpenCode");
  assert.equal(of("muse").account, "Meta");
  assert.equal(of("pi").account, undefined, "Pi runs on an API provider alone");
  const step = asEnglish(read("onboarding/HarnessesStep.tsx"));
  // Added, not able to run yet: Not set up (never "Not signed in", which pushes a subscription).
  assert.match(step, /waiting\(\) \? \(props\.open && captureOffered\(\) \? "" : "Waiting for you to sign in"\) : ownSignInOnly\(h\(\)\.id\) \? "Signs in on each machine" : "Not set up"/);
  // Not added: every way it can take, pill-router among them only once it is connected.
  assert.match(step, /if \(s\.pillRouter\(\) && pillRouterRoutable\(h\(\)\.id\)\) return accountCapable\(h\(\)\.id\) \? "pill-router, account, or API" : "pill-router or API";/);
  assert.doesNotMatch(step, /Signs in with \$\{|"Not signed in"|"Choose provider"|Sign in with the subscription/);
});

test("the node panel itself stays as it was, inert while nothing draws it", () => {
  const rows = read("settings/NodeSignIn.tsx");
  assert.match(rows, /<Show when=\{canSignIn\(r\(\)\) && !props\.hubHolds\}>/);
  assert.match(rows, /<Show when=\{canSignOut\(r\(\)\) && !props\.hubHolds\}>\s*<Btn disabled=\{busy\(\)\} onClick=\{\(\) => props\.onSignOut\(r\(\)\)\}>\s*Sign out/);
  assert.match(rows, /<Show when=\{isWaiting\(r\(\)\) && !props\.hubHolds && r\(\)\.user_code\}>\s*\{\(code\) =>[\s\S]*?Open sign-in page[\s\S]*?<Btn disabled=\{busy\(\)\} onClick=\{\(\) => void props\.onAct\(r\(\), "cancel"\)\}>\s*Cancel\s*<\/Btn>/);
  const panel = rows;
  assert.ok(!/<p[\s>]/.test(panel), "no <p> in the panel");
  assert.match(panel, /target="_blank" rel="noopener noreferrer"/);
  assert.match(panel, /const href = \(\) => safeSignInHref\(r\(\)\.verification_url\);/);
  assert.ok(!/href=\{r\(\)\.verification_url/.test(panel) && !/when=\{r\(\)\.verification_url\}/.test(panel), "the raw address is never a link");
  assert.ok(!/[·—–]/.test(panel.replace(/\/\/.*$/gm, "")), "no mid-dot or dash in what the panel says");
});

test("a node on the hub's Muse key says so, never Muse's own word for a stored key", () => {
  assert.equal(N.stateWords({ state: "signed_in", label: "stored key" }), "On the hub's account");
  assert.equal(N.stateWords({ state: "signed_in", label: "a@example.com" }), "a@example.com");
  assert.equal(N.stateWords({ state: "signed_in" }), "Signed in");
  assert.ok(!N.ownSignInOn([{ state: "signed_in", label: "Stored Key" }]));
});

test("the Harnesses row says how a harness stands across its nodes, signed in on any one winning", () => {
  const w = (rows, opts) => N.nodeSignInAuthWords(rows, opts);
  const S = { words: "Signed in", bad: false };
  const NOT = { words: "Not set up", bad: false };
  // One node, each state.
  assert.deepEqual(w([row("a", "A", "signed_in", { label: "a@example.com" })]), S, "the account's name is for the page, not the row");
  assert.deepEqual(w([row("a", "A", "waiting")]), { words: "Waiting for approval", bad: false });
  assert.deepEqual(w([row("a", "A", "signed_out")]), NOT);
  assert.deepEqual(w([row("a", "A", "error")]), { words: "Couldn't check", bad: true });
  assert.deepEqual(w([row("a", "A", "offline")]), { words: "Offline", bad: false });
  assert.deepEqual(w([row("a", "A", "unsupported")]), { words: "Needs a Pill update", bad: false });
  assert.deepEqual(w([row("a", "A", "not_installed")]), NOT);
  assert.deepEqual(w([row("a", "A", "from_a_newer_node")]), NOT);
  assert.deepEqual(w([]), NOT, "no nodes yet");
  // Several nodes: signed in anywhere wins over every other state.
  for (const other of ["offline", "signed_out", "not_installed", "unsupported", "error", "waiting"]) {
    assert.deepEqual(w([row("a", "A", other), row("b", "B", "signed_in")]), S, other);
    assert.deepEqual(w([row("b", "B", "signed_in"), row("a", "A", other)]), S, `${other}, in either order`);
  }
  assert.deepEqual(w([row("a", "A", "signed_out"), row("b", "B", "waiting"), row("c", "C", "error")]), { words: "Waiting for approval", bad: false });
  assert.deepEqual(w([row("a", "A", "error"), row("b", "B", "signed_out"), row("c", "C", "offline")]), NOT, "signed out before an error");
  assert.deepEqual(w([row("a", "A", "offline"), row("c", "C", "error")]), { words: "Couldn't check", bad: true }, "an error before away");
  assert.deepEqual(w([row("a", "A", "unsupported"), row("b", "B", "offline")]), { words: "Offline", bad: false }, "away before too old");
  assert.deepEqual(w([row("a", "A", "unsupported"), row("b", "B", "not_installed")]), { words: "Needs a Pill update", bad: false });
  assert.deepEqual(w([row("a", "A", "not_installed"), row("b", "B", "not_installed")]), NOT);
  // Nothing read yet.
  assert.deepEqual(w(null), NOT);
  assert.deepEqual(w(undefined), NOT);
  assert.deepEqual(w(null, { reading: true }), { words: "Checking", bad: false }, "never a false Not set up while checking");
  assert.deepEqual(w(null, { failed: true }), { words: "Couldn't check", bad: true });
  assert.deepEqual(w(null, { reading: true, failed: true }), { words: "Couldn't check", bad: true });
  // Rows read stand while they are read again, or after reading them again failed.
  assert.deepEqual(w([row("a", "A", "signed_in")], { reading: true, failed: true }), S);
  const all = [null, [], ...["signed_in", "signed_out", "waiting", "not_installed", "offline", "unsupported", "error", "x"].map((s) => [row("a", "A", s)])];
  for (const rows of all) for (const opts of [undefined, { reading: true }, { failed: true }]) assert.ok(!/[·—–]/.test(w(rows, opts).words));
});

const E = (more = {}) => ({ ...N.emptyNodeSignIn(1), ...more });

test("rows read well a moment ago are not read again; a read under way is never asked twice", () => {
  assert.equal(N.FRESH_MS, 5000);
  const t = 1_000_000;
  const fresh = E({ rows: [row("a", "A", "signed_in")], updatedAt: t });
  assert.equal(N.shouldFetchNodeSignIn(undefined, 1, t), true, "nothing read yet");
  assert.equal(N.shouldFetchNodeSignIn(fresh, 1, t + N.FRESH_MS - 1), false, "fresh");
  assert.equal(N.shouldFetchNodeSignIn(fresh, 1, t + N.FRESH_MS - 1, true), true, "forced");
  assert.equal(N.shouldFetchNodeSignIn(fresh, 1, t + N.FRESH_MS), true, "stale");
  assert.equal(N.shouldFetchNodeSignIn({ ...fresh, failed: true }, 1, t), true, "failed");
  assert.equal(N.shouldFetchNodeSignIn({ ...fresh, rows: [row("a", "A", "waiting")] }, 1, t), true, "one waits");
  assert.equal(N.shouldFetchNodeSignIn(E({ rows: null, updatedAt: t }), 1, t), true, "no rows");
  assert.equal(N.shouldFetchNodeSignIn({ ...fresh, reading: true }, 1, t + 99_999), false, "already reading");
  assert.equal(N.shouldFetchNodeSignIn({ ...fresh, reading: true }, 1, t + 99_999, true), false, "already reading, even forced");
  assert.equal(N.shouldFetchNodeSignIn({ ...fresh, reading: true }, 2, t), true, "a read on an old line does not hold a new one");
  assert.equal(N.shouldFetchNodeSignIn(fresh, 2, t), true, "rows from an old line are not fresh");
});

test("a new line to the hub never shows the old line's rows, nor takes its answers", () => {
  const old = E({ rows: [row("a", "A", "signed_in")], reading: true, failed: true, error: "x", updatedAt: 5, seq: 7, appliedSeq: 7, activeReadSeq: 7 });
  assert.equal(N.nodeSignInOn(old, 1), old, "the same line: as it is");
  const next = N.nodeSignInOn(old, 2);
  assert.deepEqual(next, { ...N.emptyNodeSignIn(2), seq: 7, appliedSeq: 8 }, "a new line starts over, its count carried on, nothing asked before taken");
  assert.deepEqual(N.nodeSignInOn(undefined, 3), N.emptyNodeSignIn(3));
  // A read asked on line 1 answering once line 2 is open.
  const { entry: asked, seq } = N.beginNodeSignInRead(E(), 1);
  const moved = N.beginNodeSignInRead(asked, 2).entry;
  assert.equal(N.nodeSignInReadDone(moved, 2, 1, seq, [row("a", "A", "signed_in")], 9), moved, "the old line's answer is dropped");
  assert.equal(N.nodeSignInReadFailed(moved, 2, 1, seq, "gone"), moved);
  assert.equal(N.nodeSignInReadSettled(moved, 1, seq), moved, "nor does it end the new line's read");
  // Answered on the same line it was asked, but the device's line moved since.
  assert.equal(N.nodeSignInReadDone(asked, 2, 1, seq, [row("a", "A", "signed_in")], 9), asked);
  const { entry: m, seq: ms } = N.beginNodeSignInMutation(asked, 1);
  assert.equal(N.nodeSignInMutationDone(N.nodeSignInOn(m, 2), 2, 1, ms, [row("a", "A", "signed_in")], 9).rows, null);
});

test("a full read keeps the rows shown until it answers, and a failed one never wipes them", () => {
  const shown = [row("a", "A", "signed_in")];
  const { entry: r1, seq: s1 } = N.beginNodeSignInRead(E({ rows: shown, appliedSeq: 0 }), 1);
  assert.equal(r1.rows, shown, "no flicker");
  assert.equal(r1.reading, true);
  assert.equal(r1.activeReadSeq, s1);
  const got = [row("a", "A", "signed_out"), row("b", "B", "offline")];
  const done = N.nodeSignInReadDone({ ...r1, failed: true, error: "old" }, 1, 1, s1, got, 42);
  assert.deepEqual(done.rows, got, "a full read takes the place of all shown");
  assert.notEqual(done.rows, got, "a copy");
  assert.deepEqual([done.appliedSeq, done.failed, done.error, done.updatedAt, done.reading], [s1, false, "", 42, true]);
  assert.equal(N.nodeSignInReadSettled(done, 1, s1).reading, false);
  // Failing with rows read: they stay, the reason is kept, and it is not said as Couldn't check.
  const failed = N.nodeSignInReadFailed(r1, 1, 1, s1, "Couldn't reach the hub");
  assert.equal(failed.rows, shown);
  assert.equal(failed.failed, false);
  assert.equal(failed.error, "Couldn't reach the hub");
  // Failing with nothing read: Couldn't check.
  const { entry: r0, seq: s0 } = N.beginNodeSignInRead(undefined, 1);
  const none = N.nodeSignInReadSettled(N.nodeSignInReadFailed(r0, 1, 1, s0, "Couldn't reach the hub"), 1, s0);
  assert.deepEqual([none.rows, none.failed, none.reading, none.error], [null, true, false, "Couldn't reach the hub"]);
  assert.deepEqual(N.nodeSignInAuthWords(none.rows, none), { words: "Couldn't check", bad: true });
});

test("an older read ending never clears a newer read's Checking", () => {
  const { entry: a, seq: sa } = N.beginNodeSignInRead(E(), 1);
  const { entry: b, seq: sb } = N.beginNodeSignInRead(a, 1);
  assert.ok(sb > sa);
  assert.equal(b.activeReadSeq, sb);
  const late = N.nodeSignInReadSettled(b, 1, sa);
  assert.equal(late, b, "still reading");
  assert.equal(N.nodeSignInReadSettled(late, 1, sb).reading, false);
  // The older one answering after the newer is dropped.
  const newer = N.nodeSignInReadDone(b, 1, 1, sb, [row("a", "A", "signed_in")], 2);
  assert.equal(N.nodeSignInReadDone(newer, 1, 1, sa, [row("a", "A", "signed_out")], 3), newer);
  assert.equal(N.nodeSignInReadFailed(newer, 1, 1, sa, "late"), newer);
});

test("a slow read asked before Sign in or Sign out never undoes it, however the answers cross", () => {
  const start = E({ rows: [row("a", "A", "signed_in"), row("b", "B", "signed_out")] });
  const { entry: reading, seq: readSeq } = N.beginNodeSignInRead(start, 1);
  const { entry: acting, seq: mutSeq } = N.beginNodeSignInMutation(reading, 1);
  assert.ok(mutSeq > readSeq);
  assert.equal(acting.activeReadSeq, readSeq, "an action is not a read: the read's end still clears Checking");
  const signedOut = [row("a", "A", "signed_out")];
  const stale = [row("a", "A", "signed_in"), row("b", "B", "signed_out")];
  // The action answers first, then the read asked before it.
  const afterMut = N.nodeSignInMutationDone(acting, 1, 1, mutSeq, signedOut, 10);
  assert.deepEqual(afterMut.rows.map((r) => [r.node, r.state]), [["a", "signed_out"], ["b", "signed_out"]], "merged by node");
  assert.equal(afterMut.appliedSeq, mutSeq);
  assert.equal(N.nodeSignInReadDone(afterMut, 1, 1, readSeq, stale, 11), afterMut, "the older read is dropped");
  assert.equal(N.nodeSignInReadFailed(afterMut, 1, 1, readSeq, "x"), afterMut);
  assert.equal(N.nodeSignInReadSettled(afterMut, 1, readSeq).reading, false);
  // The read answers first, then the action: both are taken, the action last.
  const afterRead = N.nodeSignInReadDone(acting, 1, 1, readSeq, stale, 10);
  assert.equal(afterRead.appliedSeq, readSeq);
  const then = N.nodeSignInMutationDone(afterRead, 1, 1, mutSeq, signedOut, 11);
  assert.equal(then.rows.find((r) => r.node === "a").state, "signed_out");
  // An action's answer clears a failure, and joins rows never read.
  const fromNothing = N.nodeSignInMutationDone({ ...N.beginNodeSignInMutation(E({ failed: true, error: "x" }), 1).entry }, 1, 1, 1, [row("z", "Z", "waiting")], 5);
  assert.deepEqual([fromNothing.rows.map((r) => r.node), fromNothing.failed, fromNothing.error, fromNothing.updatedAt], [["z"], false, "", 5]);
  // An older action answering after a newer one is dropped.
  const { entry: m1, seq: s1 } = N.beginNodeSignInMutation(start, 1);
  const { entry: m2, seq: s2 } = N.beginNodeSignInMutation(m1, 1);
  const newest = N.nodeSignInMutationDone(m2, 1, 1, s2, [row("a", "A", "signed_out")], 1);
  assert.equal(N.nodeSignInMutationDone(newest, 1, 1, s1, [row("a", "A", "signed_in")], 2), newest);
});

test("a waiting node read again never overwrites Cancel, a read or another action asked meanwhile", () => {
  const waiting = E({ rows: [row("a", "A", "waiting", { user_code: "C" }), row("b", "B", "waiting", { user_code: "D" })], seq: 3, appliedSeq: 3 });
  const mark = N.nodeSignInPollMark(waiting, 1);
  assert.deepEqual(mark, { seq: 3, link: 1 });
  // Nothing asked meanwhile: each node's answer is taken, neither outdating the other.
  const one = N.nodeSignInPollDone(waiting, 1, mark, [row("a", "A", "signed_in")], 7);
  const two = N.nodeSignInPollDone(one, 1, mark, [row("b", "B", "waiting", { user_code: "D" })], 8);
  assert.deepEqual(two.rows.map((r) => r.state), ["signed_in", "waiting"]);
  assert.equal(two.seq, 3, "a poll asks nothing new");
  assert.equal(two.updatedAt, 8);
  // Cancel asked while the poll was out: the poll's waiting answer is dropped, Cancel's is taken.
  const { entry: cancelling, seq: cs } = N.beginNodeSignInMutation(waiting, 1);
  const cancelled = N.nodeSignInMutationDone(cancelling, 1, 1, cs, [row("a", "A", "signed_out")], 9);
  assert.equal(N.nodeSignInPollDone(cancelling, 1, mark, [row("a", "A", "waiting", { user_code: "C" })], 9), cancelling, "before Cancel answers");
  assert.equal(N.nodeSignInPollDone(cancelled, 1, mark, [row("a", "A", "waiting", { user_code: "C" })], 10), cancelled, "after Cancel answers");
  // A Refresh asked meanwhile, too.
  const refreshing = N.beginNodeSignInRead(waiting, 1).entry;
  assert.equal(N.nodeSignInPollDone(refreshing, 1, mark, [row("a", "A", "signed_in")], 9), refreshing);
  // Or the line moved.
  assert.equal(N.nodeSignInPollDone(waiting, 2, mark, [row("a", "A", "signed_in")], 9), waiting);
  assert.equal(N.nodeSignInPollDone(N.nodeSignInOn(waiting, 2), 2, mark, [row("a", "A", "signed_in")], 9).rows, null);
});

test("the Harnesses list reads no node's sign-in: each row says what the hub runs it on", () => {
  // The list lives on the page Models (U1-B1 retired the window's Harnesses tab and its HarnessesPart).
  const settings = read("settings/Harnesses.tsx");
  assert.ok(!/installedNodeSignIn|nodeSignInKey|seenNodeSignIn/.test(settings), "no node reads from the list");
  assert.ok(!/refreshNodeSignIn/.test(settings), "the list never forces a read");
  assert.match(settings, /const auth = \(\) => harnessRowWords\(d\.authOf\(h\(\)\), pr\(\), null, \{ harness: h\(\), accounts: d\.accounts\(\) \}\);/);
  // The row's words live with the rest of a harness's auth words, so the guide reads the same ones (#35823 P2-1).
  assert.match(read("settings/harnessAuth.ts"), /return authWords\(auth, pillRouter, nodeSignIn, among\);/);
});

test("the panel and the list share one store, and the panel reads it before asking", () => {
  const panel = read("settings/NodeSignIn.tsx");
  const pure = asEnglish(readFileSync(resolve(SRC, "settings/nodeSignIn.ts"), "utf8"));
  assert.ok(!/from "solid-js"|from "@solidjs|from "\.\.\/sync"|document\.|window\./.test(pure), "the pure module needs no page");
  assert.match(panel, /createSignal<ReadonlyMap<string, NodeSignInEntry>>\(entries, \{ ownedWrite: true \}\)/);
  for (const name of ["nodeSignInWordsOf", "refreshNodeSignIn", "ensureNodeSignIn"]) assert.match(panel, new RegExp(`export function ${name}\\(harness: string\\)`), name);
  assert.match(panel, /if \(!e \|\| e\.link !== link\(\)\) return nodeSignInAuthWords\(null, \{ reading: true \}\);/, "Checking before the first read");
  assert.match(panel, /createEffect\(\s*\(\) => `\$\{link\(\)\}\|\$\{props\.harness\}`,\s*\(\) => void ensureNodeSignIn\(props\.harness\),?\s*\)/);
  assert.match(panel, /try \{\s*return the\(\)\.harnessSignIn\(harness, action, node\);\s*\} catch/, "a hub not started fails as an answer");
  assert.match(panel, /mutateNodeSignIn\(props\.harness, \(\) => ask\(action, row\.node\)\)/);
  assert.match(panel, /const waiting = pollableWaitingNodes\(entries\.get\(id\), link\(\), activeActions\.get\(id\) \?\? 0\);/);
  assert.match(panel, /pollNodeSignIn\(id, waiting, \(node\) => askHub\(id, "status", node\)\)\.finally\(\(\) => polling\.delete\(id\)\)/);
  assert.match(panel, /export function watchNodeSignIn\(harness: string\): \(\) => void/);
  assert.match(panel, /export function clearNodeSignIn\(harness: string\): void/);
  assert.match(panel, /if \(pollTimer === undefined\) pollTimer = setInterval\(pollTick, POLL_MS\);/, "one timer for every view");
  assert.match(panel, /if \(watchers\.size === 0 && pollTimer !== undefined\) \{\s*clearInterval\(pollTimer\);/, "and none once no view shows a harness");
  assert.match(panel, /if \(stopped\) return;/, "a stop called twice counts once");
  assert.match(panel, /createEffect\(\s*\(\) => harnessId\(props\.harness\),\s*\(id\) => watchNodeSignIn\(id\),?\s*\)/, "the page watches its harness");
  assert.ok(!/setInterval/.test(panel.slice(panel.indexOf("export function NodeSignInPanel"))), "no timer of the page's own");
  assert.match(panel, /activeActions\.set\(id, \(activeActions\.get\(id\) \?\? 0\) \+ 1\);\s*\/\/[^\n]*\n\s*return Promise\.resolve\(\)\s*\.then\(run\)/, "an action thrown at once still fails as a promise");
  assert.match(panel, /\.finally\(\(\) => \{\s*const left = \(activeActions\.get\(id\) \?\? 1\) - 1;/, "and is never left counted");
  assert.match(panel, /if \(reading\(\) \|\| busy\(\)\) return;/, "Refresh waits for an action");
  assert.match(panel, /disabled=\{reading\(\) \|\| !!busy\(\)\} onClick=\{refresh\}/);
  assert.match(panel, /const ask = \(action: HarnessSignInAction, node\?: string\) => the\(\)\.harnessSignIn\(props\.harness, action, node\);/);
  assert.match(panel, /void refreshNodeSignIn\(props\.harness\)\.catch\(failed\)/);
  assert.match(panel, /<Why why=\{shownWhy\(\)\} \/>/);
  assert.ok(!/setRows|setReading/.test(panel), "no rows of its own");
});

test("reading again after a failure says Checking, not the old reason, and keeps rows read", () => {
  const { entry: r0, seq: s0 } = N.beginNodeSignInRead(undefined, 1);
  const failed = N.nodeSignInReadSettled(N.nodeSignInReadFailed(r0, 1, 1, s0, "Couldn't reach the hub"), 1, s0);
  assert.deepEqual(N.nodeSignInAuthWords(failed.rows, failed), { words: "Couldn't check", bad: true });
  const { entry: again } = N.beginNodeSignInRead(failed, 1);
  assert.deepEqual([again.rows, again.failed, again.error, again.reading], [null, false, "", true]);
  assert.deepEqual(N.nodeSignInAuthWords(again.rows, again), { words: "Checking", bad: false });
  // With rows read: they stay, and the old reason goes.
  const shown = [row("a", "A", "signed_in")];
  const { entry: withRows } = N.beginNodeSignInRead(E({ rows: shown, error: "Couldn't reach the hub" }), 1);
  assert.equal(withRows.rows, shown);
  assert.deepEqual([withRows.failed, withRows.error], [false, ""]);
});

test("waiting nodes are read again only when nothing else is under way, on this line", () => {
  const rows = [row("a", "A", "waiting"), row("b", "B", "signed_in"), row("c", "C", "waiting")];
  const idle = E({ rows });
  assert.deepEqual(N.pollableWaitingNodes(idle, 1), ["a", "c"]);
  assert.deepEqual(N.pollableWaitingNodes(idle, 1, 0), ["a", "c"]);
  assert.deepEqual(N.pollableWaitingNodes({ ...idle, reading: true }, 1), [], "a full read under way");
  assert.deepEqual(N.pollableWaitingNodes(idle, 1, 1), [], "an action under way");
  assert.deepEqual(N.pollableWaitingNodes(idle, 2), [], "rows of another line");
  assert.deepEqual(N.pollableWaitingNodes(undefined, 1), []);
  assert.deepEqual(N.pollableWaitingNodes(E({ rows: [row("b", "B", "signed_in")] }), 1), []);
  // A harness removed keeps no rows on any line (`clearNodeSignIn` leaves it on line -1).
  assert.deepEqual(N.pollableWaitingNodes(N.emptyNodeSignIn(-1, 9), 1), []);
  const back = N.beginNodeSignInRead(N.emptyNodeSignIn(-1, 9), 1);
  assert.equal(back.seq, 10, "its count carries on, so an answer asked before it went is never taken");
  for (const before of [5, 9]) {
    assert.equal(N.nodeSignInReadDone(back.entry, 1, 1, before, rows, 1).rows, null, `a read asked before it went (${before})`);
    assert.equal(N.nodeSignInMutationDone(back.entry, 1, 1, before, rows, 1).rows, null, `an action asked before it went (${before})`);
  }
  assert.equal(N.nodeSignInReadDone(back.entry, 1, 1, back.seq, rows, 1).rows.length, 3, "its own read is taken");
});
