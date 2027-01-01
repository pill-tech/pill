// Persona wave P1 (waves/active #89694), with no page: a sign-in's paste offered at once where the page is served from
// another machine, what the guide says of a harness no machine can run yet, its privacy facts and its API key, and New
// project's folded team. On screen: persona-p1-shots.mjs, onboarding.test.mjs, work.test.mjs.

import { after, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { captureBridge } from "./capture-bridge.mjs";
import { asEnglish } from "./i18n-english.mjs";
import { load, loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const raw = (rel) => readFileSync(resolve(SRC, rel), "utf8");
const source = (rel) => asEnglish(raw(rel));

const G = (globalThis.__p1 = { kind: "web", bridge: null });
const [C, A, HUB] = await loadMany(["settings/oauthCapture", "settings/accountCapture", "shell/hubSwitch"], {
  "../features": "const hasFeature = (id) => id === 'oauth_loopback_capture';",
  "../files/download": "const isAppleTouch = () => false;",
  "../platform": "const getPlatform = () => ({ kind: globalThis.__p1.kind, ...globalThis.__p1.bridge }); const isConnectOnly = (k) => k === 'ios' || k === 'android';",
  "../platform/index": "const getPlatform = () => ({ kind: globalThis.__p1.kind });",
  "../sync": "const send = () => ({ answer: Promise.resolve({ ok: true }) });",
});
after(() => HUB.hubSwitched());

/** Runs `fn` on a page served from `hostname`, in a browser unless said. */
async function on(hostname, fn, kind = "web") {
  const had = Object.getOwnPropertyDescriptor(globalThis, "location");
  Object.defineProperty(globalThis, "location", { value: { hostname }, configurable: true });
  Object.assign(G, { kind, bridge: captureBridge({ none: true }).bridge });
  try {
    return await fn();
  } finally {
    if (had) Object.defineProperty(globalThis, "location", had);
    else delete globalThis.location;
    G.kind = "web";
  }
}

const CODEX = "https://auth.openai.com/oauth/authorize?client_id=x&state=st-1&redirect_uri=" + encodeURIComponent("http://localhost:1455/auth/callback");

test("a browser's page from another machine is remote; this computer by any name, and an app's own window, are not", async () => {
  for (const host of ["pill.tail", "app.pill.link", "192.168.1.20", "100.64.0.7", "localhost.example.com", "127.example.com", "[fd7a::1]"]) assert.equal(C.isRemoteWebOrigin(host), true, host);
  for (const host of ["localhost", "LOCALHOST", "pill.localhost", "127.0.0.1", "127.0.1.1", "::1", "[::1]", "", undefined]) assert.equal(C.isRemoteWebOrigin(host), false, String(host));
  for (const kind of ["desktop", "ios", "android"]) await on("pill.tail", () => assert.equal(C.isRemoteWebOrigin(), false, kind), kind);
  await on("pill.tail", () => assert.equal(C.isRemoteWebOrigin(), true, "read off the page"));
  await on("127.0.0.1", () => assert.equal(C.isRemoteWebOrigin(), false));
});

test("remote, how to paste the link is offered from the start, while what listens goes on listening", async () => {
  const account = "remote-1";
  await on("pill.tail", () => {
    A.hearCapture({ account, state: "starting", port: 1455 });
    assert.deepEqual([A.accountCapture(account, CODEX).phase, A.accountCapture(account, CODEX).help], ["starting", true]);
    A.hearCapture({ account, state: "listening", port: 1455 });
    const v = A.accountCapture(account, CODEX);
    assert.deepEqual([v.phase, v.word, v.help], ["listening", "Waiting for sign-in", true], "no minute waited, and still waited for");
    // Its return caught by a machine after all: finished as ever, with nothing left to offer.
    A.hearCapture({ account, state: "caught", port: 1455 });
    assert.deepEqual([A.accountCapture(account, CODEX).phase, A.accountCapture(account, CODEX).help], ["finishing", false]);
  });
});

test("on this computer the offer still comes after a minute", async () => {
  const account = "local-1";
  await on("localhost", () => {
    A.hearCapture({ account, state: "listening", port: 1455 });
    assert.deepEqual([A.accountCapture(account, CODEX).phase, A.accountCapture(account, CODEX).help], ["listening", false]);
  });
  await A.forgetCapture(account);
});

test("the help clock rings at once for a loopback listened for from another machine, never for a page merely opened", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"] });
  await on("pill.tail", () => {
    let rung = 0;
    const clock = C.helpClock(() => rung++);
    // An integration's page opened, whose return may come to Pill's own page: nothing to paste, so nothing hurried.
    clock.again();
    assert.equal(rung, 0);
    clock.begin();
    assert.equal(rung, 1);
    clock.begin();
    clock.again();
    t.mock.timers.tick(C.HELP_AFTER_MS);
    assert.equal(rung, 1, "once");
    clock.stop();
  });
});

test("a page from another machine offers it at once, opened and come back to or not; elsewhere a machine's wait is its own", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"] });
  const listens = (account) => {
    A.hearCapture({ account, state: "listening", port: 1455 });
    A.pageOpened(account);
    return () => A.accountCapture(account, CODEX).help;
  };
  await on("pill.tail", async () => {
    const help = listens("both-remote");
    assert.equal(help(), true);
    t.mock.timers.tick(C.REMOTE_HELP_AFTER_MS);
    assert.equal(help(), true, "and it stays");
    await A.forgetCapture("both-remote");
  });
  await on("localhost", async () => {
    const help = listens("both-local");
    t.mock.timers.tick(C.REMOTE_HELP_AFTER_MS - 1);
    assert.equal(help(), false);
    t.mock.timers.tick(1);
    assert.equal(help(), true);
    await A.forgetCapture("both-local");
  });
});

test("the offer is named for what it does on an account, and the help says a page that doesn't load is fine", () => {
  const status = source("settings/CaptureStatus.tsx");
  assert.match(status, /props\.dialog && isRemoteWebOrigin\(\) \? "Paste the link instead" : "Not working\?"/);
  assert.match(status, /<span>Copy the link from the address bar of the page you land on\.<\/span>\s*<span class="oac-calm">It's fine if that page doesn't load\.<\/span>/);
});

test("a version Pill rules out keeps its row, said to update on first use, never installed here", async () => {
  const { installedHarnesses } = await load("home/installedHarnesses");
  const machine = (...harnesses) => [{ node: "n", name: "Sandbox", connected: true, harnesses }];
  const none = () => false;
  const found = { harness: "opencode", installed: true, version: "2.4.0", signed_in: null, error: null };
  assert.deepEqual(installedHarnesses(machine(found), none), [{ harness: "opencode", signedIn: false }]);
  // Too old for Pill: still offered, marked, and installed anew on its first use.
  const old = { ...found, version: "1.4.0", error: "OpenCode 2.3.1 or later is required" };
  assert.deepEqual(installedHarnesses(machine(old), none), [{ harness: "opencode", signedIn: false, outdated: true }]);
  // One slow to say its version is run as it is, not installed again: it is here.
  assert.equal(installedHarnesses(machine({ ...found, version: null, error: "/x/opencode did not say its version in 15 s" }), none)[0].outdated, undefined);
  assert.deepEqual(installedHarnesses(machine({ ...found, installed: false }), none), []);
  // Another machine that runs it, whichever answers first: installed there.
  for (const both of [[old, found], [found, old]]) assert.deepEqual(installedHarnesses(both.flatMap((h) => machine(h)), none), [{ harness: "opencode", signedIn: false }]);
  const row = source("onboarding/HarnessesStep.tsx");
  assert.match(row, /if \(h\(\)\.here && h\(\)\.outdated\) return "Updates on first use";/);
  assert.match(row, /if \(h\(\)\.here\) return h\(\)\.signedInHere \? "Installed and signed in here" : "Installed here";/);
});

test("a row says it installs on first use only once every machine has said what it has", async () => {
  const { allLooked } = await load("home/installedHarnesses");
  const looked = { node: "n", name: "Sandbox", at: 1_798_000_000_000, harnesses: [], error: null };
  assert.equal(allLooked([looked]), true);
  assert.equal(allLooked([{ name: "older hub", harnesses: [] }]), true);
  assert.equal(allLooked([]), false, "the read failed");
  assert.equal(allLooked([looked, { ...looked, at: null, error: "no answer in 30 s" }]), false, "its look failed");
  assert.equal(allLooked([looked, { ...looked, at: null }]), false, "never reached");
  assert.match(source("onboarding/HarnessesStep.tsx"), /if \(s\.allLooked\(\)\) return "Installs on first use";/);
});

test("Home: one row to connect an AI, by name where one is added and not set up yet", () => {
  const home = raw("home/GettingStartedCard.tsx");
  assert.equal(home.split('openSystem("Harnesses"').length, 2, "one way in");
  assert.match(home, /const only = \(\) => \(s\.added\(\)\.length === 1 \? str\(s\.added\(\)\[0\]!\.name\) : ""\);/);
  assert.match(home, /name \? go\(settingsAt\("models", name\)\) : openSystem\("Harnesses", null, true\)/, "its own page, where its sign-in is");
  assert.match(home, /only\(\) \? t\("panels\.steps\.connect", \{ name: harnessName\(only\(\)\) \}\) : t\("panels\.steps\.setUp"\)/);
  assert.match(home, /\.filter\(\(h\) => !h\.outdated\)/, "one too old for Pill has no one-tap Add here");
  assert.doesNotMatch(raw("design/start.css"), /\.gr\.to\b/);
  for (const [lang, all, one] of [["en", "Connect AI", "Connect {name}"], ["zh-CN", "连接 AI", "连接{name}"], ["zh-TW", "連接 AI", "連接{name}"]]) {
    const words = raw(`i18n/catalogs/${lang}/panels.ts`);
    assert.ok(words.includes(`"steps.setUp": "${all}"`) && words.includes(`"steps.connect": "${one}"`), lang);
  }
});

test("Connect: plain words, two privacy facts by the computer the files are on, and an API key in one press", () => {
  const connect = source("onboarding/flow/Connect.tsx");
  assert.match(connect, /h="Connect your AI"/);
  assert.match(connect, /onHubsComputer\(\) \? "Files stay on this computer" : props\.s\.machine\(\) \? `Files stay on \$\{props\.s\.machine\(\)\}` : "Files stay on your computer"/);
  assert.match(connect, /<li>\{files\(\)\}<\/li>\s*<li>Sent only to your AI<\/li>\s*<\/ul>/);
  // Added where it is not yet, then straight to its providers; one the hub refused opens nothing.
  assert.match(connect, /if \(!s\.rowOf\(KEY_HARNESS\) && !\(await s\.addHarness\(KEY_HARNESS\)\)\) return;\s*s\.api\.setAdding\(KEY_HARNESS\);/);
  assert.ok(connect.indexOf("Bring an API key") < connect.indexOf("<Collapsible"), "over More, never in it");
  // On screen, pill-router connected or not: onboarding-flow-browser.test.mjs.
  assert.match(connect, /<Show when=\{open\(\) !== KEY_HARNESS\}>\s*<button type="button" class="onb-btn onb-key"/);
  const css = raw("onboarding/onboarding.css").split("\n").filter((l) => /\.onb-(priv|key)/.test(l)).join("\n");
  assert.doesNotMatch(css, /border:|box-shadow/);
  assert.doesNotMatch(css, /flex-wrap/, "always one line");
});

test("New project's folded line: what the team runs on, each said once; the role with no model asks for one", async () => {
  const { teamLine } = await load("project/newProjectState");
  const on = (role, model, harness) => ({ role, model, harness });
  const line = (hive, workhorse) => teamLine([on("Hive", ...hive), on("Workhorse", ...workhorse)], "Choose a model");
  assert.deepEqual(line(["Sonnet 5.5", "Claude"], ["Sonnet 5.5", "Claude"]), ["Sonnet 5.5", "Claude"]);
  assert.deepEqual(line(["Sonnet 5.5", "Claude"], ["Sonnet 5.5", "OpenCode"]), ["Sonnet 5.5", "Claude, OpenCode"]);
  assert.deepEqual(line(["Sonnet 5.5", "OpenCode"], ["Sonnet 5.5", "Claude"]), ["Sonnet 5.5", "OpenCode, Claude"], "in the roles' order");
  assert.deepEqual(line(["Opus 5.6", "Claude"], ["Sonnet 5.6", "OpenCode"]), ["Opus 5.6, Sonnet 5.6"]);
  assert.deepEqual(line(["Opus 5.6", "Claude"], ["Sonnet 5.6", "Claude"]), ["Opus 5.6, Sonnet 5.6"]);
  for (const unknown of [["Claude", ""], ["", "Claude"], ["", ""]]) assert.deepEqual(line(["Opus 5.6", unknown[0]], ["Opus 5.6", unknown[1]]), ["Opus 5.6"], "a harness not known");
  assert.deepEqual(line(["Opus 5.6", "Claude"], ["", ""]), ["Workhorse", "Choose a model"]);
  assert.deepEqual(line(["", ""], ["Opus 5.6", "Claude"]), ["Hive", "Choose a model"]);
  assert.deepEqual(line(["", ""], ["", ""]), ["Choose a model"]);
  assert.deepEqual(teamLine([], "Choose a model"), []);
  assert.match(raw("project/newProjectState.ts"), /\.join\(nameComma\(\)\)/, "the language's own comma");
  // Each opening is a new draft: its team folded.
  assert.match(source("project/NewProject.tsx"), /setName\(""\);\s*setTeamOpen\(false\);/);
});
