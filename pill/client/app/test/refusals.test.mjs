// The plain words for a hub refusal (`plainWords`) and the hub line's state in a word (`linkWord`), with no page:
// a plugin's or a sandbox's own sentence is kept, ids, command and field names, JSON, stacks and panics are not.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import ts from "typescript";
import { load } from "./ts.mjs";

const { asSentence, plainWords, toolFailureWords } = await load("shell/refusals");
const { linkWord, lineFault, forgetHub, keepHub, heldHub, holdHub, signInAgain, HUB_KEY, inDesktop, showSignInAgain } = await load("shell/link");

test("a plugin's or a sandbox's own words are kept", () => {
  assert.equal(plainWords("stop: sb-0003 is busy", "Not stopped"), "Stop: sb-0003 is busy");
  assert.equal(plainWords("sb-0003 is busy", "Not stopped"), "sb-0003 is busy");
  // A path names where the plugin is: its dots, dashes and underscores are a file's, never code.
  assert.equal(
    plainWords("there is no plugin at /tmp/pill-sbx-Ab3xYz/pill-sandbox-none on the hub's machine", "Not added"),
    "There is no plugin at /tmp/pill-sbx-Ab3xYz/pill-sandbox-none on the hub's machine",
  );
  assert.equal(
    plainWords("there is no plugin at /var/folders/x1_y2/T/run.d/pill_sandbox.sh on the hub's machine", "Not added"),
    "There is no plugin at /var/folders/x1_y2/T/run.d/pill_sandbox.sh on the hub's machine",
  );
  assert.equal(plainWords("~/bin/pill-sandbox-boat is not installed.", "Not added"), "~/bin/pill-sandbox-boat is not installed");
  assert.equal(plainWords("Home Offbox does not offer stopping a sandbox", "Not stopped"), "Home Offbox does not offer stopping a sandbox");
  assert.equal(plainWords("the provider answered 429 (rate limited)", ""), "The provider answered 429 (rate limited)");
  // An id the hub adds after its sentence is taken off; the sentence stays.
  assert.equal(plainWords("that name is taken (rol_01JQ4ZK3G5M8N2P6R9S7T1V3W5)", "Not saved"), "That name is taken");
});

test("one sentence is said without its last stop; two or more keep it, so none reads as cut off", () => {
  assert.equal(plainWords("that name is taken.", "Not saved"), "That name is taken");
  assert.equal(plainWords("The hub couldn't save this change. Try again in a moment.", "Not saved"), "The hub couldn't save this change. Try again in a moment.");
  assert.equal(plainWords("That is not a program. Choose Standard, Blue or Red.", "Not saved"), "That is not a program. Choose Standard, Blue or Red.");
  assert.equal(plainWords("Is the hub on? Turn it on. 2 machines wait.", "Not saved"), "Is the hub on? Turn it on. 2 machines wait.");
  // One written with no last stop is given none.
  assert.equal(plainWords("nothing was pushed. Make the change there, then pull", "Not saved"), "Nothing was pushed. Make the change there, then pull");
  // A dot inside one sentence ends none: a version's, a file's, or `etc.`'s.
  assert.equal(plainWords("version 1.2 is too old.", "Not saved"), "Version 1.2 is too old");
  assert.equal(plainWords("there is no plugin at /opt/p.d/x on the hub's machine.", "Not added"), "There is no plugin at /opt/p.d/x on the hub's machine");
  assert.equal(plainWords("a name has letters, digits etc. Only.", "Not saved"), "A name has letters, digits etc. Only");
  assert.equal(plainWords("the key is kept; try again.", "Not saved"), "The key is kept; try again");
  // A tool's own words the same.
  assert.equal(toolFailureWords("Error: access denied to registry.npmjs.org.", ""), "Access denied to registry.npmjs.org");
  assert.equal(toolFailureWords("Error: access denied. Sign in at registry.npmjs.org.", ""), "Access denied. Sign in at registry.npmjs.org.");
});

test("a field's error is closed as a sentence, once; a toast's words stay as they were", () => {
  const hub = "that address carries no sign-in code: paste the whole address from the address bar";
  assert.equal(asSentence(plainWords(hub, "")), "That address carries no sign-in code: paste the whole address from the address bar.");
  assert.equal(asSentence(plainWords(`${hub}.`, "")), asSentence(plainWords(hub, "")), "with the hub's own full stop or without");
  for (const said of ["Paste the code first.", "Really?", "Stop!", "Still checking…"]) assert.equal(asSentence(said), said, "closed already");
  for (const said of ['It said "no."', "It said “no.”", "Not now (try later.)", "It said 'stop!'"]) assert.equal(asSentence(said), said, "closed inside its quote or bracket");
  assert.equal(asSentence('It said "no"'), 'It said "no".');
  assert.equal(asSentence("Not saved (busy)"), "Not saved (busy).");
  assert.equal(asSentence("  Not saved \n"), "Not saved.");
  assert.equal(asSentence(""), "", "no error is no sentence");
  assert.equal(asSentence("   "), "");
  assert.equal(plainWords("that name is taken.", ""), "That name is taken", "plainWords still leaves it off");
});

test("ids, command and field names, JSON, stacks and panics are never shown", () => {
  assert.equal(plainWords("no thread thr_01JQ4ZK3G5M8N2P6R9S7T1V3W5 here", "Not sent"), "Not sent");
  assert.equal(plainWords("job 01JQ4ZK3G5M8N2P6R9S7T1V3W5 is gone", "Not sent"), "Not sent");
  assert.equal(plainWords("role.update: unknown field `at_once`", "Not saved"), "Not saved");
  assert.equal(plainWords("sandbox.stop refused", "Not stopped"), "Not stopped");
  assert.equal(plainWords("missing at_once", "Not saved"), "Not saved");
  assert.equal(plainWords('{"error":"bad"}', "Not sent"), "Not sent");
  assert.equal(plainWords("thread 'main' panicked at src/sandboxes.rs:400:13", "Not added"), "Not added");
  assert.equal(plainWords("TypeError: x is undefined at run (/app/main.js:12:5)", "Not added"), "Not added");
  assert.equal(plainWords("Traceback (most recent call last): line 3", "Not added"), "Not added");
  assert.equal(plainWords("No such file or directory (os error 2)", "Not added"), "Not added");
  assert.equal(plainWords("pill_hub::sandboxes failed", "Not added"), "Not added");
  assert.equal(plainWords("x".repeat(300), "Not sent"), "Not sent");
  assert.equal(plainWords("", "Not added"), "Not added");
  assert.equal(plainWords("no answer from the hub: timed out", "Not sent"), "Couldn't reach your hub. Try again.");
});

test("a tool's own failure keeps its reason: npm's, a probe's, with its package, address and path", () => {
  const fallback = "Exa could not be added to MacBook.";
  // pill-node's summary (installer_failure_summary): plain words already.
  assert.equal(
    toolFailureWords("the install failed: No matching version found for exa-mcp-server@3.5.2 with a date before 12/12/2026", fallback),
    "The install failed: No matching version found for exa-mcp-server@3.5.2 with a date before 12/12/2026",
  );
  // An older node's raw npm output: its noise left off, its reason kept.
  assert.equal(
    toolFailureWords(
      "the install failed: npm error code ETARGET npm error notarget No matching version found for exa-mcp-server@3.5.2 with a date before 12/12/2026. npm error notarget In most cases you or one of your dependencies are requesting npm error A complete log of this run can be found in: /Users/dana/.npm/_logs/2026-12-19T10_00_00_000Z-debug-0.log",
      fallback,
    ),
    "The install failed: No matching version found for exa-mcp-server@3.5.2 with a date before 12/12/2026",
  );
  assert.equal(
    toolFailureWords("the install failed: npm ERR! code E404 npm ERR! 404 Not Found - GET https://registry.npmjs.org/ex-missing - Not found", fallback),
    "The install failed: Not Found - GET https://registry.npmjs.org/ex-missing - Not found",
  );
  assert.equal(toolFailureWords("the install failed: npm error code E1 npm error A complete log of this run can be found in: /tmp/x.log", fallback), "The install failed");
  // A registry's address is a host, never a command name.
  assert.equal(
    toolFailureWords("the install failed: request to https://registry.npmjs.org/exa-mcp-server failed", fallback),
    "The install failed: request to https://registry.npmjs.org/exa-mcp-server failed",
  );
  assert.equal(
    toolFailureWords("the install failed: request to registry.npmjs.org failed, reason: getaddrinfo ENOTFOUND", fallback),
    "The install failed: request to registry.npmjs.org failed, reason: getaddrinfo ENOTFOUND",
  );
  // A probe's own `Error:` line.
  assert.equal(toolFailureWords("Error: Calendar access denied", ""), "Calendar access denied");
  assert.equal(toolFailureWords("error: Reminders access denied.", ""), "Reminders access denied");
  // Long: cut at a word, at most 220 characters.
  const long = toolFailureWords(`the install failed: npm error notarget ${"No matching version found. ".repeat(20)}`, fallback);
  assert.ok(long.length <= 220 && long.endsWith("…"), long);
});

test("a tool's failure still never shows ids, stacks, code, JSON or internals", () => {
  const fallback = "Exa could not be added to MacBook.";
  for (const reason of [
    "the install failed: npm error for thr_01JQ4ZK3G5M8N2P6R9S7T1V3W5",
    '{"error":"bad"}',
    "Error: {\"error\":\"bad\"}",
    "thread 'main' panicked at src/integrations.rs:400:13",
    "Error: No such file or directory (os error 2)",
    "TypeError: x is undefined at run (/app/main.js:12:5)",
    "Error: role.update refused",
    "the install failed: unknown field `at_once`",
    "Error: missing at_once",
    "pill_node::integrations failed",
    "Error: serde could not read it",
    "",
  ]) {
    assert.equal(toolFailureWords(reason, fallback), fallback, reason);
  }
  assert.equal(toolFailureWords("Error: os error 13", ""), "", "a probe's unsafe reason stays hidden");
  // plainWords is unchanged: an `Error:` line or a host is still never its own words.
  assert.equal(plainWords("Error: Calendar access denied", "Not added"), "Not added");
  assert.equal(plainWords("the install failed: request to https://registry.npmjs.org/x failed", "Not added"), "Not added");
});

test("a Node builtin's frame is a stack; a node named in a sentence is not", () => {
  for (const reason of [
    "Refused at GetAddrInfoReqWrap [as oncomplete] (somewhere)",
    "Refused at node:internal/timers:514:7",
    "Refused (node:dns:120:26)",
    "node:internal/dns/promises:12:5",
  ]) {
    assert.equal(plainWords(reason, "Not added"), "Not added", reason);
    assert.equal(toolFailureWords(reason, "Not added"), "Not added", reason);
  }
  for (const said of ["No node: 3 were asked", "The node:20 image is missing", "Refused at the node (HTTP 401)"]) {
    assert.equal(plainWords(said, "Not added"), said);
    assert.equal(toolFailureWords(said, "Not added"), said);
  }
});

test("a tool's own timeout keeps its words; only the hub's own reads as not reaching it (#31489 P2-1)", () => {
  const fallback = "Exa could not be added to MacBook.";
  for (const [reason, said] of [
    [
      "the install failed: request to https://registry.npmjs.org/exa-mcp-server failed, reason: connect ETIMEDOUT 104.16.1.35:443",
      "The install failed: request to https://registry.npmjs.org/exa-mcp-server failed, reason: connect ETIMEDOUT 104.16.1.35:443",
    ],
    ["the install failed: timeout at: https://registry.npmjs.org/exa-mcp-server", "The install failed: timeout at: https://registry.npmjs.org/exa-mcp-server"],
    ["the install failed: Socket timeout", "The install failed: Socket timeout"],
    ["the install failed: curl: (28) Operation timed out after 30001 milliseconds", "The install failed: curl: (28) Operation timed out after 30001 milliseconds"],
    ["its test timed out after 30s", "Its test timed out after 30s"],
  ]) {
    assert.equal(toolFailureWords(reason, fallback), said, reason);
  }
  for (const reason of ["no answer from the hub: timed out", "timed out: nothing went for 5000 ms", "the hub is unreachable"]) {
    assert.equal(toolFailureWords(reason, fallback), "Couldn't reach your hub. Try again.", reason);
  }
  // plainWords: a machine's own words for a tool's test are the tool's, however it ended (itm_01MAD0VGE81JJTW3RSH5FKSFTF);
  // any other timeout is still the hub's there.
  assert.equal(plainWords("its test timed out after 30s", "Not added"), "Its test timed out after 30s");
  assert.equal(plainWords("its test failed: request timed out", "Not added"), "Its test failed: request timed out");
  assert.equal(plainWords("the send timed out", "Not added"), "Couldn't reach your hub. Try again.");
  assert.equal(plainWords("timed out: nothing went for 5000 ms", "Not added"), "Couldn't reach your hub. Try again.");
});

test("one of Pill's commands that reads as an address is never said; a host or a link with it in is (#58709 M1)", () => {
  const fallback = "Exa could not be added to MacBook.";
  // Every command of the hub's that ends as a host may: one added later fails here until refusals.ts knows it.
  const table = readFileSync(new URL("../../../crates/proto/src/command.rs", import.meta.url), "utf8");
  const commands = [...table.matchAll(/^ {4}"([a-z_]+(?:\.[a-z_]+)+)" => /gm)].map((m) => m[1]);
  assert.ok(commands.length > 100, `${commands.length} commands read`);
  const asHosts = commands.filter((name) => /\.(?:com|org|net|io|dev|app|co|sh|ai|me|link|cloud|xyz|tech|so)$/.test(name));
  assert.ok(asHosts.includes("thread.link"), asHosts.join());
  for (const name of asHosts) {
    for (const reason of [`${name} timed out`, `the install failed: \`${name}\` timed out`, `request timed out at ${name}.`]) assert.equal(toolFailureWords(reason, fallback), fallback, reason);
  }
  for (const host of ["thread.link.example.com", "my-thread.link", "https://pr.link/x", "api.replicate.com"]) {
    assert.equal(toolFailureWords(`request to ${host} timed out`, fallback), `Request to ${host} timed out`, host);
  }
});

test("a tool's upper-case code or variable is said; a lower-case internal name is not (#31489 M1)", () => {
  const fallback = "Exa could not be added to MacBook.";
  assert.equal(
    toolFailureWords("the install failed: request to registry.npmjs.org failed, reason: getaddrinfo EAI_AGAIN registry.npmjs.org", fallback),
    "The install failed: request to registry.npmjs.org failed, reason: getaddrinfo EAI_AGAIN registry.npmjs.org",
  );
  assert.equal(toolFailureWords("the install failed: GITEA_TOKEN is not set", fallback), "The install failed: GITEA_TOKEN is not set");
  assert.equal(toolFailureWords("the install failed: npm error code ERR_SOCKET_TIMEOUT npm error network Socket timeout", fallback), "The install failed: Socket timeout");
  for (const reason of ["Error: missing at_once", "the install failed: no profile_id given", "Error: bad at_once value"]) {
    assert.equal(toolFailureWords(reason, fallback), fallback, reason);
  }
});

test("a word a tool quotes in backticks is said; code in backticks is not (#31489 M2)", () => {
  const fallback = "Exa could not be added to MacBook.";
  assert.equal(
    toolFailureWords("the install failed: could not find `ex-tool` in registry `crates-io` with version `=9.9.9`", fallback),
    "The install failed: could not find ex-tool in registry crates-io with version =9.9.9",
  );
  assert.equal(toolFailureWords("the install failed: Failed to fetch: `https://pypi.org/simple/`", fallback), "The install failed: Failed to fetch: https://pypi.org/simple/");
  for (const reason of ["the install failed: ran `rm -rf /`", "the install failed: `foo { bar }`", "the install failed: an unpaired ` backtick", "the install failed: unknown field `at_once`"]) {
    assert.equal(toolFailureWords(reason, fallback), fallback, reason);
  }
});

test("the hub line in a word: connected, reconnecting, or offline", () => {
  assert.equal(linkWord({ line: "open" }, false, true), "Connected");
  assert.equal(linkWord({ line: "dialling" }, false, true), "Reconnecting");
  assert.equal(linkWord({ line: "offline" }, false, true), "Reconnecting");
  // Down a while, the browser offline, or the line stopped: offline.
  assert.equal(linkWord({ line: "offline" }, true, true), "Offline");
  assert.equal(linkWord({ line: "dialling" }, false, false), "Offline");
  assert.equal(linkWord({ line: "stopped" }, false, true), "Offline");
  assert.equal(linkWord(null, false, true), "Reconnecting");
});

test("a signed-out or unpaired device says signed out, never offline", () => {
  // The hub answered and refused the device: it is reachable, so the word is not "Offline".
  assert.equal(linkWord({ line: "open", signedOut: "revoked" }, false, true), "Signed out");
  assert.equal(linkWord({ line: "stopped", signedOut: "not paired" }, false, true), "Signed out");
  assert.equal(linkWord({ line: "offline", signedOut: "revoked" }, true, true), "Signed out");
  // Signed out wins even with the browser offline: the hub already said why it stopped.
  assert.equal(linkWord({ line: "stopped", signedOut: "revoked" }, true, false), "Signed out");
  // A genuine network or hub drop, with no sign-out, stays offline.
  assert.equal(linkWord({ line: "offline" }, true, true), "Offline");
  assert.equal(linkWord({ line: "offline" }, false, false), "Offline");
  assert.equal(linkWord({ line: "stopped" }, false, true), "Offline");
});

test("the health mark's words for the line: signed out and offline are faults, reconnecting is still well", () => {
  assert.equal(lineFault("Signed out"), "Signed out");
  assert.equal(lineFault("Offline"), "Hub offline");
  // Reconnecting: no words, and the mark stays well.
  assert.equal(lineFault("Reconnecting"), "");
  // Connected: the hub's health row says.
  assert.equal(lineFault("Connected"), null);
  // From the line itself: a signed-out device is never "Hub offline", nor "all well".
  assert.equal(lineFault(linkWord({ line: "stopped", signedOut: "revoked" }, false, true)), "Signed out");
  assert.equal(lineFault(linkWord({ line: "offline" }, true, true)), "Hub offline");
});

/** A storage over a Map, as `localStorage` answers (`null` for a key it does not hold). */
const storeOf = (kept) => ({ getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, String(v)), removeItem: (k) => void kept.delete(k) });

test("signing in again forgets the kept hub, and a storage it may not touch forgets nothing", () => {
  assert.equal(HUB_KEY, "pill.hub");
  const mine = '{"url":"wss://hub/","token":"t"}';
  const kept = new Map([[HUB_KEY, mine], ["pill.theme", "dark"]]);
  assert.equal(forgetHub(storeOf(kept), mine), true);
  assert.equal(kept.has(HUB_KEY), false);
  assert.equal(kept.get("pill.theme"), "dark");
  assert.equal(
    forgetHub({
      getItem: () => mine,
      removeItem: () => {
        throw new Error("SecurityError");
      },
    }, mine),
    false,
  );
  assert.equal(
    forgetHub({
      getItem: () => {
        throw new Error("SecurityError");
      },
      removeItem: () => assert.fail("removed without reading"),
    }, mine),
    false,
  );
});

test("signing in again in one tab leaves another tab's fresh pairing, and still loads the page again", () => {
  const stale = '{"url":"wss://hub/","token":"old"}';
  const fresh = '{"url":"wss://hub/","token":"new"}';

  // Tab B kept the stale hub; tab A has since paired and written a fresh one.
  keepHub(stale);
  const kept = new Map([[HUB_KEY, fresh]]);
  assert.equal(forgetHub(storeOf(kept)), false);
  assert.equal(kept.get(HUB_KEY), fresh);
  let reloads = 0;
  signInAgain(() => reloads++, storeOf(kept));
  assert.equal(kept.get(HUB_KEY), fresh);
  assert.equal(reloads, 1);

  // Still the kept one: forgotten, then the page loads again onto the sign-in page.
  keepHub(stale);
  kept.set(HUB_KEY, stale);
  signInAgain(() => reloads++, storeOf(kept));
  assert.equal(kept.has(HUB_KEY), false);
  assert.equal(reloads, 2);

  // A sign-in this screen made is the kept one too.
  keepHub(fresh);
  kept.set(HUB_KEY, fresh);
  assert.equal(forgetHub(storeOf(kept)), true);
  assert.equal(kept.has(HUB_KEY), false);

  // A storage that throws still loads the page again.
  signInAgain(() => reloads++, {
    getItem: () => {
      throw new Error("SecurityError");
    },
    removeItem: () => {},
  });
  assert.equal(reloads, 3);
  keepHub(null);
});

test("the kept hub is this device's while its token is the same, however else it was written since", () => {
  const mine = JSON.stringify({ url: "wss://hub/", token: "x" });
  const kept = new Map();

  // Rewritten for the same device (a hub key learned, routes moved): still this screen's, so forgotten.
  keepHub(mine);
  kept.set(HUB_KEY, JSON.stringify({ url: "wss://hub/", token: "x", hubKey: "k1", routes: ["relay", "direct"] }));
  assert.equal(forgetHub(storeOf(kept)), true);
  assert.equal(kept.has(HUB_KEY), false);

  // Another device (another tab paired since, a new token): kept, whatever else matches.
  keepHub(mine);
  const theirs = JSON.stringify({ url: "wss://hub/", token: "y" });
  kept.set(HUB_KEY, theirs);
  assert.equal(forgetHub(storeOf(kept)), false);
  assert.equal(kept.get(HUB_KEY), theirs);

  // Without a token on both sides, only the very same words are this screen's.
  keepHub("not json");
  kept.set(HUB_KEY, "not json");
  assert.equal(forgetHub(storeOf(kept)), true);
  keepHub("not json");
  kept.set(HUB_KEY, "other words");
  assert.equal(forgetHub(storeOf(kept)), false);
  assert.equal(kept.get(HUB_KEY), "other words");
  keepHub(JSON.stringify({ url: "wss://hub/" }));
  kept.set(HUB_KEY, JSON.stringify({ url: "wss://hub/", token: "x" }));
  assert.equal(forgetHub(storeOf(kept)), false);
  keepHub(mine);
  kept.set(HUB_KEY, JSON.stringify({ url: "wss://hub/", token: "" }));
  assert.equal(forgetHub(storeOf(kept)), false);
  keepHub(null);
});

test("what config() read or a sign-in wrote is what Sign in again forgets", () => {
  const kept = new Map();
  const store = storeOf(kept);

  // Read at start: the device's own hub.
  kept.set(HUB_KEY, JSON.stringify({ url: "wss://hub/", token: "a" }));
  assert.equal(heldHub(store), kept.get(HUB_KEY));
  assert.equal(forgetHub(store), true);
  assert.equal(kept.has(HUB_KEY), false);

  // Nothing held: read as nothing, and a sign-in this screen then makes is its own.
  assert.equal(heldHub(store), null);
  holdHub({ url: "wss://hub/", token: "b" }, store);
  assert.deepEqual(JSON.parse(kept.get(HUB_KEY)), { url: "wss://hub/", token: "b" });
  assert.equal(forgetHub(store), true);
  assert.equal(kept.has(HUB_KEY), false);

  // Held at start, then another tab signs in: that one is left.
  kept.set(HUB_KEY, JSON.stringify({ url: "wss://hub/", token: "c" }));
  heldHub(store);
  kept.set(HUB_KEY, JSON.stringify({ url: "wss://hub/", token: "d" }));
  assert.equal(forgetHub(store), false);
  assert.equal(JSON.parse(kept.get(HUB_KEY)).token, "d");
  keepHub(null);
});

test("Sign in again shows only for a signed-out screen outside the desktop app", () => {
  assert.equal(showSignInAgain("Signed out", false), true);
  assert.equal(showSignInAgain("Signed out", true), false);
  for (const word of ["Offline", "Connected", "Reconnecting"]) {
    assert.equal(showSignInAgain(word, false), false, word);
    assert.equal(showSignInAgain(word, true), false, word);
  }
  // The desktop window is the hub's page on loopback, or carries Tauri's mark.
  assert.equal(inDesktop("http://127.0.0.1:7420"), true);
  assert.equal(inDesktop("https://hub.tail", { __TAURI_INTERNALS__: {} }), true);
  assert.equal(inDesktop("https://hub.tail"), false);
  assert.equal(inDesktop("https://app.pill.link"), false);
  assert.equal(inDesktop("http://100.64.0.7:7420"), false);
  assert.equal(inDesktop("not a url"), false);
});

// Asks v2, slice 5b: a `file` part's answer refused by the record (`PartSpec::takes`) or the hub (`fill_answer_files`),
// said in plain words, never with a command, a field or an id.
test("a file answer's refusals, in plain words", async () => {
  const { refusalWords } = await load("asks/refusal");
  const cases = [
    ["the answer to part p1: upload at least one file", "Upload a file."],
    ["the answer to part p1: this upload takes one file", "Only one file is needed."],
    ["the answer to part p1: upload at most 24 files", "Too many files. Upload at most 24."],
    ["one answer uploads at most 256 different files", "Too many files. Upload at most 256."],
    ["the answer to part p1: duplicate file in upload", "The same file is in there twice. Remove one."],
    ["no file `att_01JQ4ZK3G5M8N2P6R9S7T1V3W5` is kept on the hub: upload it with `attachment.upload` and name the id it gives", "One of the files is no longer available. Upload it again."],
    ["this hub keeps no files", "This hub can't take files."],
    ["the answer to part p1: a `file` part takes `files` with uploaded attachment ids, or `text` with words in it", "Upload a file, or answer in words."],
  ];
  for (const [reason, said] of cases) assert.equal(refusalWords(reason), said, reason);
  // The words refusals already had are the same.
  assert.equal(refusalWords("the answer to part p1: `text` needs words in it"), "Write an answer first.");
  assert.equal(refusalWords("the answer to part p1: pick at most 2"), "Pick at most 2.");
});

// Always as the record makes it (`itm_01M9SCK0YCA0RJSKSPQ5BZVTTA`): the hub keeps where it would hold on the ask
// (`always_scope`). A project-less helper of a sealed project's thread has no project of its own, and its Always is
// that project's, never the workspace's; where the asking thread straddles a sealed wall, Always is not offered.
test("Always is offered and said where the hub keeps it", async () => {
  const { canAlways, alwaysScope, alwaysScopeProject } = await load("asks/refusal");
  const approve = (action = "Restart the cache") => ({ id: "p1", spec: { kind: "approve", action } });
  const send = approve("channel.send:imessage:ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV:prj_a");
  const project = { kind: "project", project: "prj_a" };

  // Offered: not where it is refused; where it holds in a project or the workspace; as before on an older hub.
  assert.equal(canAlways({ gate: "outside", always_scope: { kind: "refused" } }, approve()), false, "refused: a straddler");
  assert.equal(canAlways({ gate: "outside", always_scope: { kind: "refused" } }, send), false, "refused: a send too");
  assert.equal(canAlways({ gate: "outside", always_scope: project }, approve()), true);
  assert.equal(canAlways({ gate: "outside", always_scope: { kind: "workspace" } }, approve()), true);
  assert.equal(canAlways({ gate: "outside" }, approve()), true, "an older hub keeps none");
  assert.equal(canAlways({ gate: null, always_scope: project }, approve()), false, "a gate, always");
  assert.equal(canAlways({ gate: "outside", always_scope: project }, { id: "p1", spec: { kind: "spend" } }), false, "only an approval");
  // A standing approval covers one gate: never offered on an ask for several, in any order, whatever the hub kept of it.
  for (const gates of [["spends", "irreversible"], ["irreversible", "spends"], ["outside", "spends"], ["spends", "outside"]])
    for (const always_scope of [undefined, project, { kind: "workspace" }, { kind: "refused" }])
      assert.equal(canAlways({ gate: gates[0], gates, always_scope }, approve()), false, JSON.stringify([gates, always_scope]));
  for (const gates of [undefined, null, [], ["outside"], ["outside", "outside"]])
    assert.equal(canAlways({ gate: "outside", gates, always_scope: project }, approve()), true, `one gate still: ${JSON.stringify(gates)}`);

  // Its project, by id.
  const helper = { gate: "outside", project: null, always_scope: project };
  assert.equal(alwaysScopeProject(helper), "prj_a", "the project a helper outside projects works for");
  assert.equal(alwaysScopeProject({ gate: "outside", project: "prj_b", always_scope: { kind: "workspace" } }), null);
  assert.equal(alwaysScopeProject({ gate: "outside", project: "prj_b", always_scope: { kind: "refused" } }), null);
  assert.equal(alwaysScopeProject({ gate: "outside", project: "prj_b" }), "prj_b", "an older hub: the ask's own");
  assert.equal(alwaysScopeProject({ gate: "outside" }), null);
  assert.equal(alwaysScopeProject(null), null);

  // What it says: the helper's project, by name or not yet known, for a gate and for a send; never the workspace.
  assert.equal(alwaysScope(helper, approve(), "Client A", null), "Always approves every outside action in Client A.");
  assert.equal(alwaysScope(helper, approve(), null, null), "Always approves every outside action in this project.");
  assert.equal(alwaysScope(helper, send, "Client A", "Dana Reyes"), "Always approves every message to Dana Reyes on iMessage in Client A.");
  assert.equal(alwaysScope(helper, send, null, null), "Always approves every message to this contact on iMessage in this project.");
  for (const said of [alwaysScope(helper, approve(), null, null), alwaysScope(helper, send, null, null)]) {
    assert.doesNotMatch(said, /anywhere in the workspace/, said);
  }
  // The workspace, when the hub says so, even with a project on the ask.
  const workspace = { gate: "outside", project: "prj_b", always_scope: { kind: "workspace" } };
  assert.equal(alwaysScope(workspace, approve(), null, null), "Always approves every outside action anywhere in the workspace.");
  // A send's place is its key's whatever the scope: the hub matches the key whole, so it covers sends from that project.
  assert.equal(alwaysScope(workspace, send, null, "Dana Reyes"), "Always approves every message to Dana Reyes on iMessage in this project.");
  // An older hub: the ask's project, else the workspace, as before.
  assert.equal(alwaysScope({ gate: "outside", project: "prj_b" }, approve(), "Spring launch", null), "Always approves every outside action in Spring launch.");
  assert.equal(alwaysScope({ gate: "outside" }, approve(), null, null), "Always approves every outside action anywhere in the workspace.");
});

test("a straddler's send key reads as its channel and contact", async () => {
  const { sendTo, canAlways } = await load("asks/refusal");
  const action = "channel.send:iMessage:ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV:sealed";
  assert.deepEqual(sendTo(action), { channel: "iMessage", contact: "ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV", place: "sealed" });
  assert.equal(canAlways({ gate: "outside", always_scope: { kind: "refused" } }, { id: "send", spec: { kind: "approve", action } }), false);
});

test("a tool's own `GitHub is unreachable` or `Docker Hub unreachable` keeps its words; the hub's is only as it starts (IC-1 r1)", () => {
  const fallback = "Exa could not be added to MacBook.";
  for (const [reason, said] of [
    ["the install failed: GitHub is unreachable", "The install failed: GitHub is unreachable"],
    ["the install failed: Docker Hub unreachable", "The install failed: Docker Hub unreachable"],
    ["GitHub is unreachable", "GitHub is unreachable"],
    ["Docker Hub is unreachable right now", "Docker Hub is unreachable right now"],
  ]) {
    assert.equal(toolFailureWords(reason, fallback), said, reason);
  }
  assert.equal(plainWords("GitHub is unreachable", "Not added"), "GitHub is unreachable");
  assert.equal(plainWords("the pull failed: Docker Hub unreachable", "Not added"), "The pull failed: Docker Hub unreachable");
  for (const reason of ["hub unreachable", "the hub is unreachable", "Your hub is unreachable", "no answer from the hub", "timed out: nothing went for 5000 ms"]) {
    assert.equal(toolFailureWords(reason, fallback), "Couldn't reach your hub. Try again.", reason);
    assert.equal(plainWords(reason, "Not added"), "Couldn't reach your hub. Try again.", reason);
  }
});

test("a check's Last error: the tool's sentence, never the JSON body or docs link it printed after it", async () => {
  const { checkFailureWords } = await load("shell/refusals");
  const fallback = "Check did not pass";
  const t401 = 'its test failed: gh: Bad credentials (HTTP 401) {"message":"Bad credentials","documentation_url":"https://docs.github.com/rest","status":"401"}';
  const said = checkFailureWords(t401, fallback);
  // The node's `its test failed:` lead-in is the row's own label: the tool's sentence alone, as it wrote it.
  assert.equal(said, "gh: Bad credentials (HTTP 401)");
  assert.doesNotMatch(said, /[{}"]|documentation_url|docs\.github\.com/);
  // A tool's own timeout is its own, never the hub's.
  // Said as the check's, never "Its …" with nothing on the row it names.
  assert.equal(checkFailureWords("its test timed out after 30s", fallback), "Check timed out after 30s");
  // A timeout the tool printed after the lead-in is still the tool's, never the hub's.
  assert.equal(checkFailureWords("its test failed: timed out waiting for response", fallback), "Check failed: timed out waiting for response");
  assert.equal(checkFailureWords("no answer from the hub", fallback), "Couldn't reach your hub. Try again.");
  // Nothing plain left: the fallback, never the raw text.
  for (const raw of ['{"message":"Bad credentials"}', 'Error: {"error":"bad"}', "pill_node::integrations failed", "thread 'main' panicked at src/x.rs:1:2", "failed for ipr_01JQ4ZK3G5M8N2P6R9S7T1V3W5", "", "   "]) {
    assert.equal(checkFailureWords(raw, fallback), fallback, raw);
  }
  // A plain reason is said as it is: an address or a program it starts with is never capitalised.
  assert.equal(checkFailureWords("https://api.example.com answered 503", fallback), "https://api.example.com answered 503");
  assert.equal(checkFailureWords("gh: not found", fallback), "gh: not found");
  assert.equal(checkFailureWords("gh auth login", fallback), "gh auth login");
  // Plain words start with a capital, as every row's sentence does (itm_01MAEB7H0KYMAZEGWGSH80TSCN R2).
  assert.equal(checkFailureWords("its test failed: request timed out", fallback), "Request timed out");
  // A sentence that starts capitalised stays so; npm's or an `Error:` lead-in is still taken off.
  assert.equal(checkFailureWords("its test failed: Token expired", fallback), "Token expired");
  assert.equal(checkFailureWords("error: expired token", fallback), "Expired token");
  assert.equal(toolFailureWords("https://registry.npmjs.org answered 503", fallback), "https://registry.npmjs.org answered 503");
});

test("a check's Last error: FastMCP's wrapper is taken off, so its tool's name never hides what it said (itm_01MAT5ZQ5CZ0PK22S57XP2EXGP)", async () => {
  const { checkFailureWords } = await load("shell/refusals");
  const fallback = "Check did not pass";
  const dojo = "Could not reach DefectDojo at https://localhost:3448 (ConnectError). Check DEFECTDOJO_URL, network access and TLS settings.";
  assert.equal(checkFailureWords(`its test tool get_current_user failed: Error executing tool get_current_user: ${dojo}`, fallback), dojo);
  assert.equal(checkFailureWords("Error executing tool get_current_user: Invalid API key", fallback), "Invalid API key");
  // `at <address> (…)` is a sentence's, never a stack's frame; a frame's place in a page's script still is one.
  assert.equal(checkFailureWords("Could not reach Acme at http://10.0.0.5:8080 (ConnectError)", fallback), "Could not reach Acme at http://10.0.0.5:8080 (ConnectError)");
  for (const raw of ["x is undefined at load (https://a.example.com/app.js:1:2)", "x is undefined at https://a.example.com/app.js:1:2", "boom at get [as x] (y)"]) assert.equal(checkFailureWords(raw, fallback), fallback, raw);
  // The tool's own timeout is never the hub's.
  for (const lead of ["", "its test tool get_x failed: "]) assert.equal(checkFailureWords(`${lead}Error executing tool get_x: timed out waiting for response`, fallback), "Check failed: timed out waiting for response");
  // Nothing after it, or nothing plain: the fallback.
  for (const raw of ["Error executing tool get_x:", 'Error executing tool get_x: {"code":401}', "Error executing tool get_x: bad field_name"]) assert.equal(checkFailureWords(raw, fallback), fallback, raw);
});

test("a check's Last error never ends on a dangling lead-in: the fallback when only JSON followed it (#48816 P2-1)", async () => {
  const { checkFailureWords } = await load("shell/refusals");
  const fallback = "Check did not pass";
  for (const raw of [
    'its test failed: {"error":"bad credentials"}',
    'its test failed: gh: {"message":"Bad credentials"}',
    'its test tool search failed: {"code":401}',
    'its test failed:{"code":401}',
    "its test failed:",
    "its test failed: gh:",
    "its test failed: https://docs.github.com/rest",
  ]) {
    const said = checkFailureWords(raw, fallback);
    assert.equal(said, fallback, raw);
    assert.doesNotMatch(said, /:\s*$/, raw);
  }
});

test("a check's Last error drops a documentation link outside the JSON, keeps an address the sentence is about (#48816 M1)", async () => {
  const { checkFailureWords } = await load("shell/refusals");
  const fallback = "Check did not pass";
  assert.equal(checkFailureWords("its test failed: gh: Bad credentials (HTTP 401) https://docs.github.com/rest", fallback), "gh: Bad credentials (HTTP 401)");
  assert.equal(checkFailureWords("Bad credentials (see https://docs.github.com/rest)", fallback), "Bad credentials");
  // A bare link after a sentence that ended is a page to read, never the reason.
  assert.equal(checkFailureWords("its test failed: gh: Bad credentials (HTTP 401). https://github.com/settings/tokens", fallback), "gh: Bad credentials (HTTP 401)");
  // The address the sentence is about stays, first or last.
  assert.equal(checkFailureWords("https://api.example.com answered 503", fallback), "https://api.example.com answered 503");
  assert.equal(checkFailureWords("curl: (7) Failed to connect to https://api.example.com", fallback), "curl: (7) Failed to connect to https://api.example.com");
});

test("a check's Last error drops a docs link mid-sentence with its clause, never leaving broken prose (itm_01MAEB7H0KYMAZEGWGSH80TSCN R1)", async () => {
  const { checkFailureWords } = await load("shell/refusals");
  const fallback = "Check did not pass";
  // `see` is a whole word: `oversee` is the sentence's own, never cut to `over`.
  assert.equal(checkFailureWords("Access denied, oversee https://docs.example.com/y", fallback), "Access denied, oversee");
  // From `see` to the end of its clause: never `Unauthorized. for details`.
  assert.equal(checkFailureWords("Unauthorized. See https://docs.stripe.com/keys for details", fallback), "Unauthorized");
  assert.equal(checkFailureWords("Unauthorized. See https://docs.stripe.com/keys for details. Try again.", fallback), "Unauthorized. Try again.");
  assert.equal(checkFailureWords("Access denied; see https://docs.example.com/y for more. Retry later", fallback), "Access denied. Retry later");
  assert.equal(checkFailureWords("Unauthorized, for details see https://docs.example.com/a.", fallback), "Unauthorized");
  // In brackets: the link and its separator, the bracket closed, never `Bad credentials (HTTP 401,`.
  assert.equal(checkFailureWords("its test failed: gh: Bad credentials (HTTP 401, https://docs.github.com/rest)", fallback), "gh: Bad credentials (HTTP 401)");
  assert.equal(checkFailureWords("its test failed: gh: Bad credentials (HTTP 401, https://docs.github.com/rest", fallback), "gh: Bad credentials (HTTP 401)");
  assert.equal(checkFailureWords("Bad credentials (see https://docs.github.com/rest) and retry", fallback), "Bad credentials and retry");
  // Nothing but the pointer to a page: the fallback.
  assert.equal(checkFailureWords("More info at https://docs.example.com/a", fallback), fallback);
  // Its clause ends at a stop a sentence ends with, never a host's, a version's or `e.g.`'s dot (Review 1 P2-1).
  assert.equal(checkFailureWords("Unauthorized. See https://docs.x.com/a for details about api.stripe.com keys", fallback), "Unauthorized");
  assert.equal(checkFailureWords("Unauthorized. See https://docs.x.com/a for v1.2 keys", fallback), "Unauthorized");
  assert.equal(checkFailureWords("Unauthorized. See https://docs.x.com/a, e.g. the keys page", fallback), "Unauthorized");
  assert.equal(checkFailureWords("Bad key. See https://docs.a.com/x or https://docs.b.com/y for help", fallback), "Bad key");
  assert.equal(checkFailureWords("Unauthorized. See https://docs.x.com/a for details. 2 keys left", fallback), "Unauthorized. 2 keys left");
  // A sentence left pointing at nothing goes whole; words after the link with no `see` before it take its sentence
  // with it; a bare link at its clause's end goes alone (Review 1 P2-2).
  assert.equal(checkFailureWords("Unauthorized. See the docs at https://docs.x.com/a", fallback), "Unauthorized");
  assert.equal(checkFailureWords("Unauthorized. Check the docs: https://docs.x.com/a", fallback), "Unauthorized");
  assert.equal(checkFailureWords("Unauthorized. Learn more at https://docs.x.com/a", fallback), "Unauthorized");
  assert.equal(checkFailureWords("Unauthorized. For details, visit https://docs.x.com/a.", fallback), "Unauthorized");
  assert.equal(checkFailureWords("Unauthorized, learn more at https://docs.x.com/a", fallback), "Unauthorized");
  assert.equal(checkFailureWords("Access denied, check https://docs.x.com/a", fallback), "Access denied");
  assert.equal(checkFailureWords("Visit https://docs.x.com/a to create a key", fallback), fallback);
  assert.equal(checkFailureWords("Create a key at https://docs.x.com/a and retry", fallback), fallback);
  assert.equal(checkFailureWords("Invalid key (more at https://docs.x.com/a)", fallback), "Invalid key");
  assert.equal(checkFailureWords("Bad credentials (HTTP 401, more at https://docs.github.com/rest)", fallback), "Bad credentials (HTTP 401)");
  assert.equal(checkFailureWords("Invalid key https://docs.x.com/a", fallback), "Invalid key");
  assert.equal(checkFailureWords("Invalid key https://docs.x.com/a. Retry later", fallback), "Invalid key. Retry later");
  // The sentence after a cut starts with a capital (Review 1 M2).
  assert.equal(checkFailureWords("Unauthorized. See https://docs.x.com/a for details; retry later", fallback), "Unauthorized. Retry later");
  assert.equal(checkFailureWords("Access denied; see https://docs.x.com/a for details; retry later", fallback), "Access denied. Retry later");
  // A polite or `find` lead-in points at nothing once the link is gone: never `Please` or `… Please` (Review 2 P2-1).
  assert.equal(checkFailureWords("Please see https://docs.x.com/a", fallback), fallback);
  assert.equal(checkFailureWords("Invalid API key. Please refer to https://docs.x.com/a", fallback), "Invalid API key");
  assert.equal(checkFailureWords("Invalid API key. Kindly see https://docs.x.com/a for details", fallback), "Invalid API key");
  assert.equal(checkFailureWords("Unauthorized (please see https://docs.x.com/a)", fallback), "Unauthorized");
  assert.equal(checkFailureWords("Unauthorized. For more information, please see https://docs.x.com/a", fallback), "Unauthorized");
  assert.equal(checkFailureWords("You can find more at https://docs.x.com/a", fallback), fallback);
  // A polite pointer in a later clause of the sentence goes alone, its clauses back to the reason kept; a clause that
  // only points (`for details`) goes with it (Review 3 P2-1).
  assert.equal(checkFailureWords("Invalid API key, please see https://docs.x.com/a", fallback), "Invalid API key");
  assert.equal(checkFailureWords("Rate limited, please see https://docs.x.com/a for details", fallback), "Rate limited");
  assert.equal(checkFailureWords("Token expired - please see https://docs.x.com/a", fallback), "Token expired");
  assert.equal(checkFailureWords("Bad key – please see https://docs.x.com/a; retry later", fallback), "Bad key. Retry later");
  assert.equal(checkFailureWords("Unauthorized, for details, please see https://docs.x.com/a", fallback), "Unauthorized");
  assert.equal(checkFailureWords("Missing scope, add it in https://docs.x.com/a", fallback), "Missing scope");
  assert.equal(checkFailureWords("its test failed: Unauthorized, please see https://docs.x.com/a", fallback), "Unauthorized");
  assert.equal(checkFailureWords("For details, please see https://docs.x.com/a", fallback), fallback);
  // A conjunction before the link goes alone, never a dangling `or` (Review 3 M2).
  assert.equal(checkFailureWords("Retry in 30s, or see https://docs.x.com/a", fallback), "Retry in 30s");
  assert.equal(checkFailureWords("HTTP 429, please retry later or see https://docs.x.com/a", fallback), "HTTP 429, please retry later");
  assert.equal(checkFailureWords("Bad credentials (HTTP 401 or see https://docs.x.com/a)", fallback), "Bad credentials (HTTP 401)");
  // A program after a `;` cut keeps its own first letter (Review 2 M1).
  assert.equal(checkFailureWords("Unauthorized. See https://docs.x.com/a for details; gh auth login", fallback), "Unauthorized. gh auth login");
  // A dash before the cut goes with it; a colon never does: a lead-in with nothing after it is the fallback (Review 2 M2).
  assert.equal(checkFailureWords("Bad key - see https://docs.x.com/a", fallback), "Bad key");
  assert.equal(checkFailureWords("Bad key — see https://docs.x.com/a", fallback), "Bad key");
  assert.equal(checkFailureWords("Bad key: see https://docs.x.com/a", fallback), fallback);
  // Brackets in the link or in its bracket: where it ends is a guess, so the fallback (Review 1 M3).
  assert.equal(checkFailureWords("Invalid key (see https://docs.x.com/a (section 2)) retry", fallback), fallback);
  assert.equal(checkFailureWords("Rate limited. See https://docs.x.com/x?q=(a) for details", fallback), fallback);
  for (const said of [
    checkFailureWords("Unauthorized. See https://docs.stripe.com/keys for details", fallback),
    checkFailureWords("its test failed: gh: Bad credentials (HTTP 401, https://docs.github.com/rest", fallback),
  ]) {
    assert.doesNotMatch(said, /docs\.|for details|[,(]$|\.\s*for\b/, said);
  }
});

test("a check's Last error names the machine, never a dangling `its machine` (itm_01MAEB7H0KYMAZEGWGSH80TSCN R2)", async () => {
  const { checkFailureWords } = await load("shell/refusals");
  const fallback = "Check did not pass";
  assert.equal(checkFailureWords("its machine did not answer the check: Mac is away", fallback), "Machine did not answer the check: Mac is away");
  // Plain words start with a capital, a sentence's full stop is taken off as every row's is.
  assert.equal(checkFailureWords("its test failed: not logged in to gh", fallback), "Not logged in to gh");
  assert.equal(checkFailureWords("Calendar access denied.", fallback), "Calendar access denied");
  // A program keeps its own first letter: its lead-in (`gh:`, `uber:`), or a command's name.
  assert.equal(checkFailureWords("uber: command not found on Studio", fallback), "uber: command not found on Studio");
  assert.equal(checkFailureWords("gh auth login", fallback), "gh auth login");
  assert.equal(checkFailureWords("errSecAuthFailed: the sign-in in Keychain was rejected", fallback), "errSecAuthFailed: the sign-in in Keychain was rejected");
});

test("an MCP server's test tool: its lead-in and name taken off, the server's own words kept (itm_01MAEB7H0KYMAZEGWGSH80TSCN R3)", async () => {
  const { checkFailureWords } = await load("shell/refusals");
  const fallback = "Check did not pass";
  // A snake_case tool name is the node's, never the reason the row falls back for.
  assert.equal(checkFailureWords("its test tool dia_profiles failed: Dia Browser is not running. Open Dia and retry.", fallback), "Dia Browser is not running. Open Dia and retry.");
  assert.equal(checkFailureWords("its test tool search failed: 401 Unauthorized", fallback), "401 Unauthorized");
  assert.equal(checkFailureWords("its test tool perplexity_search failed: 401", fallback), "401");
  // The test's cleanup note is never why it failed.
  assert.equal(checkFailureWords("its test tool dia_profiles failed: Dia Browser is not running; its test's cleanup did not finish in time", fallback), "Dia Browser is not running");
  assert.equal(checkFailureWords("its test failed: Token expired; its test's cleanup did not finish: rm: no such file", fallback), "Token expired");
  // With nothing said after it, the check's own words; a tool's timeout is still the tool's.
  assert.equal(checkFailureWords("its test tool search_docs failed", fallback), "Check failed");
  assert.equal(checkFailureWords("its test tool search answered with no result", fallback), "Check answered with no result");
  // Its test tool's own refusal is the tool's, never the check's: never `Check is listed as destructive` (Review 1 P2-3).
  const never = ": a setup check never calls one that may change anything";
  assert.equal(checkFailureWords(`its test tool search is listed as destructive${never}`, fallback), `Test tool is listed as destructive${never}`);
  assert.equal(checkFailureWords(`its test tool dia_profiles is not listed as read-only${never}`, fallback), `Test tool is not listed as read-only${never}`);
  assert.equal(checkFailureWords("its test timed out after 30s", fallback), "Check timed out after 30s");
  assert.equal(checkFailureWords("its test tool search failed: request timed out", fallback), "Request timed out");
  // Only JSON after it: the fallback, never a dangling lead-in or the tool's name.
  for (const raw of ['its test tool get_scan_count did not pass: its answer\'s JSON does not say `status` is "success": {"status":"error"}', "its test tool search failed: {\"code\":401}", "its test tool dia_profiles failed:"]) {
    const said = checkFailureWords(raw, fallback);
    assert.equal(said, fallback, raw);
  }
});

test("a check's Last error drops a conditional lead-in to a docs link, never keeping it as the reason (itm_01MAF0X14E9XQ02CP05X66W03K R1)", async () => {
  const { checkFailureWords } = await load("shell/refusals");
  const fallback = "Check did not pass";
  // `If this persists` leads in to the page, never says why: the sentence before it stays.
  assert.equal(checkFailureWords("Request failed. If this persists, please see https://docs.x.com/a", fallback), "Request failed");
  assert.equal(checkFailureWords("Request failed. If this persists see https://docs.x.com/a", fallback), "Request failed");
  // Nothing but a conditional lead-in and a pointer: the fallback.
  assert.equal(checkFailureWords("If you believe this is an error, please visit https://docs.x.com/a", fallback), fallback);
  assert.equal(checkFailureWords("Should this persist, see https://docs.x.com/a", fallback), fallback);
  assert.equal(checkFailureWords("Unless you meant to, check https://docs.x.com/a", fallback), fallback);
  // A reason before it in the same sentence stays.
  assert.equal(checkFailureWords("Invalid token, if this persists, see https://docs.x.com/a", fallback), "Invalid token");
  assert.equal(checkFailureWords("Invalid token, when in doubt, please see https://docs.x.com/a", fallback), "Invalid token");
  assert.equal(checkFailureWords("Invalid token. If this persists, see https://docs.x.com/a. Retry later", fallback), "Invalid token. Retry later");
  // A reason that is not a lead-in keeps its own `if`/`when`: only a clause that starts with one goes.
  assert.equal(checkFailureWords("Rate limited, retry when the quota resets, see https://docs.x.com/a", fallback), "Rate limited, retry when the quota resets");
  assert.equal(checkFailureWords("Iffy token, see https://docs.x.com/a", fallback), "Iffy token");
});

/**
 * What `words` reads `raw` as, its quickest read under 100 ms: read again until one is, or until two seconds have gone
 * in reading. A busy machine holds up a few reads, however many land in one stall; a slow (quadratic) one is slow every time.
 */
function readFast(words, raw, fallback) {
  let said;
  let quickest = Infinity;
  let spent = 0;
  while (quickest >= 100 && spent < 2_000) {
    const started = performance.now();
    said = words(raw, fallback);
    const took = performance.now() - started;
    quickest = Math.min(quickest, took);
    spent += took;
  }
  assert.ok(quickest < 100, `${raw.length} characters read in ${quickest}ms at best`);
  return said;
}

test("a check's Last error reads a huge failure as fast as any (itm_01MAF0X14E9XQ02CP05X66W03K R2)", async () => {
  const { checkFailureWords } = await load("shell/refusals");
  const fallback = "Check did not pass";
  // Every clause rejected, back to the sentence's start: within the cap, still the fallback, never `Please, …`.
  assert.equal(checkFailureWords(`${"please, ".repeat(400)}please see https://docs.x.com/a`, fallback), fallback);
  for (const raw of [
    `${"please, ".repeat(16_000)}please see https://docs.x.com/a`,
    `${"if x, ".repeat(20_000)}please see https://docs.x.com/a`,
    "x {".repeat(40_000),
  ]) {
    const said = readFast(checkFailureWords, raw, fallback);
    assert.ok(said.length <= 220, said);
    assert.doesNotMatch(said, /https?:|docs\.|[{}]/, said);
  }
  // A reason at its start is still said.
  assert.match(checkFailureWords(`Token expired. Retry ${"later ".repeat(20_000)}`, fallback), /^Token expired\. Retry later later .*…$/);
});

test("a check's Last error keeps a reason's own words around a conjunction (itm_01MAF0X14E9XQ02CP05X66W03K R3)", async () => {
  const { checkFailureWords } = await load("shell/refusals");
  const fallback = "Check did not pass";
  // `and/or` goes whole, never `…and/`.
  assert.equal(checkFailureWords("Retry later and/or see https://docs.x.com/a", fallback), "Retry later");
  assert.equal(checkFailureWords("Retry later, and/or see https://docs.x.com/a", fallback), "Retry later");
  // A scope's or a path's last part is the reason's own, never a dangling `read`/`see`/`docs`.
  assert.equal(checkFailureWords("Missing scope repo:read and see https://docs.x.com/a", fallback), "Missing scope repo:read");
  assert.equal(checkFailureWords("Missing scope repo:read https://docs.x.com/a", fallback), "Missing scope repo:read");
  assert.equal(checkFailureWords("Missing scope repo:read, see https://docs.x.com/a", fallback), "Missing scope repo:read");
  // A prose `read` still points at nothing.
  assert.equal(checkFailureWords("Unauthorized. Please read https://docs.x.com/a", fallback), "Unauthorized");
  // `OR` in capitals is a name (Oregon), kept; prose `or`, and a sentence's `Or`, go.
  assert.equal(checkFailureWords("Region OR https://docs.x.com/a", fallback), "Region OR");
  assert.equal(checkFailureWords("Retry later or https://docs.x.com/a", fallback), "Retry later");
  assert.equal(checkFailureWords("Retry later. Or see https://docs.x.com/a", fallback), "Retry later");
  assert.equal(checkFailureWords("Retry later and https://docs.x.com/a", fallback), "Retry later");
});

test("a check's Last error: a JSON body past the read cap still goes, its sentence kept; a header or a rule keeps its words (itm_01MAF0X14E9XQ02CP05X66W03K Review 1)", async () => {
  const { checkFailureWords } = await load("shell/refusals");
  const fallback = "Check did not pass";
  // P2-1: a body longer than what is read is still taken off whole, never cut into and so never the fallback.
  const big = JSON.stringify({ message: "Bad credentials", documentation_url: "https://docs.github.com/rest", detail: "x".repeat(5_000) });
  assert.ok(big.length > 4_096);
  assert.equal(checkFailureWords(`its test failed: gh: Bad credentials (HTTP 401) ${big}`, fallback), "gh: Bad credentials (HTTP 401)");
  const errors = JSON.stringify({ message: "Validation Failed", errors: Array.from({ length: 300 }, (_, i) => ({ resource: "Issue", field: `f${i}`, code: "invalid" })) });
  assert.ok(errors.length > 11_000);
  assert.equal(checkFailureWords(`Validation failed (HTTP 422) ${errors}`, fallback), "Validation failed (HTTP 422)");
  assert.equal(checkFailureWords(`its test failed:${big}`, fallback), fallback);
  // Read once however long: never slower on `{` after `{`, with or without the `}` it would end on.
  for (const raw of ["x {".repeat(40_000), `${"x {".repeat(40_000)}}`, `${" ".repeat(100_000)}{}`, `a${" {".repeat(40_000)} }`]) {
    const said = readFast(checkFailureWords, raw, fallback);
    assert.doesNotMatch(said, /[{}]/, said);
  }
  // M1: an HTTP header's name is the reason's own, never an `If` lead-in.
  assert.equal(checkFailureWords("If-Match precondition failed (HTTP 412), see https://docs.x.com/a", fallback), "If-Match precondition failed (HTTP 412)");
  assert.equal(checkFailureWords("If-Modified-Since header invalid (HTTP 400), see https://docs.x.com/a", fallback), "If-Modified-Since header invalid (HTTP 400)");
  // M2: `Should` is a lead-in only as it inverts an `if`; a rule a value breaks is the reason.
  assert.equal(checkFailureWords("Should be a valid API key, see https://docs.x.com/a", fallback), "Should be a valid API key");
  assert.equal(checkFailureWords("Should this persist, please see https://docs.x.com/a", fallback), fallback);
  assert.equal(checkFailureWords("Invalid token. Should you need help, visit https://docs.x.com/a", fallback), "Invalid token");
  // M3: `AND` and `and/Or` go in any case; `OR` in capitals is still a name.
  assert.equal(checkFailureWords("TOKEN EXPIRED AND see https://docs.x.com/a", fallback), "TOKEN EXPIRED");
  assert.equal(checkFailureWords("Retry later and/Or see https://docs.x.com/a", fallback), "Retry later");
  assert.equal(checkFailureWords("Billing address PORTLAND, OR https://docs.x.com/a", fallback), "Billing address PORTLAND, OR");
  // M4: a conditional lead-in in brackets goes with the link, as outside them.
  assert.equal(checkFailureWords("Bad credentials (HTTP 401, if this persists see https://docs.x.com/a)", fallback), "Bad credentials (HTTP 401)");
  assert.equal(checkFailureWords("Bad credentials (if this persists, see https://docs.x.com/a)", fallback), "Bad credentials");
  assert.equal(checkFailureWords("Bad credentials (HTTP 401, if this persists, please see https://docs.x.com/a)", fallback), "Bad credentials (HTTP 401)");
});

// The card is a page's file, so its `dismissable` is compiled on its own, over the real `gatesOf`.
test("Dismiss is left off an ask whose gate carries its own Deny, wherever that gate stands among several", async () => {
  const { gatesOf } = await load("asks/quick");
  const card = readFileSync(new URL("../src/asks/AskCard.tsx", import.meta.url), "utf8");
  const code = /^const DENY_GATES[\s\S]*?^export function dismissable[\s\S]*?^}$/m.exec(card)?.[0];
  assert.ok(code, "AskCard.tsx has DENY_GATES, then dismissable");
  const js = ts.transpileModule(code.replace("export function", "function"), { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
  const str = (v) => (typeof v === "string" ? v : "");
  const dismissable = new Function("gatesOf", "str", "spec", "options", `${js}\nreturn dismissable;`)(gatesOf, str, (p) => p.spec ?? {}, (p) => p.spec?.options ?? []);

  const own = "integration_request_access";
  const ask = (more) => ({ state: "open", parts: [{ id: "p1", spec: { kind: "approve", action: "Connect it" } }], ...more });
  assert.equal(dismissable(ask({ gate: own })), false, "the one gate");
  assert.equal(dismissable(ask({ kind: own })), false, "its kind");
  for (const gates of [[own, "spends"], ["spends", own], ["outside", "spends", own]]) assert.equal(dismissable(ask({ gate: gates[0], gates })), false, gates.join());
  for (const gates of [["spends", "irreversible"], ["outside", "spends"]]) assert.equal(dismissable(ask({ gate: gates[0], gates })), true, gates.join());
  assert.equal(dismissable(ask({})), true, "no gate");
  assert.equal(dismissable(ask({ state: "answered" })), false, "not open");
});
