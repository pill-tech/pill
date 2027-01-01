// The setup guide (src/onboarding): its pure rules first (when it may open by itself, its addresses, the tour's roles
// and the agent's prompt, the live checklist), then the guide against a real hub: opened by itself once on a workspace
// that cannot run anything, its tour, naming the assistant, harnesses, devices and pill.link, the agent mode whose
// checklist ticks as `pill-hub` commands land, closing with Escape, and opening it again by hand.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { load } from "./ts.mjs";

// The setup guide as it was is drawn only on a hub that does not offer the rebuilt one (`onboarding/flow/on.ts`): the
// demo's is told to leave that out.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-onboarding_flow" });

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const step = (what) => console.log(`step: ${what}`);
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const clickText = (sel, text) => `(() => { const e = [...document.querySelectorAll(${J(sel)})].find((x) => x.textContent.trim() === ${J(text)}); if (!e) return false; e.click(); return true; })()`;
const BAD_COPY = /[·—–]/;
// A line that asks for a subscription sign-in before anything else (the guide offers pill-router, an account or an API
// provider, none pushed over the others).
const PUSHED = /Sign in to .+ to use it/;

// ------------------------------------------------------------ pure rules

test("the tour's roles: Computer use on Codex, Reviewer on Claude Code, Creative on Antigravity; the shipped harness ids", async () => {
  const d = await load("onboarding/data");
  assert.equal(d.BEATS.length, d.BEAT_COUNT, "each idea of the tour has its address (address.ts)");
  const on = Object.fromEntries(d.ROLES.filter((r) => !r.core).map((r) => [r.id, r.on]));
  assert.deepEqual(on, { reviewer: "claude-code", "computer-use": "codex", creative: "antigravity" });
  assert.deepEqual(d.ROLES.map((r) => r.id), ["hive", "workhorse", "reviewer", "computer-use", "creative"]);
  // Every role's harness is one Pill ships, and the tour's choices for Hive and Workhorse are too.
  assert.deepEqual(d.HARNESS_IDS, ["claude-code", "codex", "antigravity", "opencode", "pi", "muse"]);
  for (const r of d.ROLES.filter((x) => x.on)) assert.ok(d.HARNESS_IDS.includes(r.on), r.id);
  for (const [id] of d.RUNS_ON) assert.ok(d.HARNESS_IDS.includes(id), id);
  for (const [id, label, before] of [["claude-code", "Claude", "Claude Code"], ["codex", "ChatGPT", "Codex"], ["muse", "Muse", "Muse Code"]]) {
    for (const n of [id, label, before]) assert.deepEqual([d.shippedHarness(n)?.id, d.shippedHarness(n)?.label], [id, label], n);
  }
  for (const n of ["Codex Security", "ChatGPT Desktop", "pip", ""]) assert.equal(d.shippedHarness(n), undefined, n);
  // The @ menu's second words never say a model's name again.
  for (const [model, maker] of d.MODELS) assert.notEqual(model, maker);
  assert.equal(d.shippedHarness("claude_code")?.id, "claude-code");
  assert.equal(d.HARNESS_IDS.includes("muse-code"), false);
  // pill.link first: the default everywhere.
  assert.deepEqual(d.WAYS.map((w) => w[0]), ["relay", "tailscale", "custom", "local"]);
  assert.equal(d.wayLabel("relay"), "pill.link");
});

test("the agent's prompt: the `pill-hub` commands Pill ships, with the hub's own CLI and folder, and no `pill setup`", async () => {
  const d = await load("onboarding/data");
  // Before the hub has said where it is: bare `pill-hub`, and the agent told to find its folder.
  const bare = d.agentPrompt("Fern");
  for (const line of [
    "pill-hub read hub.status",
    "pill-hub read memory.detect",
    `pill-hub cmd workspace.name_assistant '{"name":"Fern"}'`,
    `pill-hub cmd harness.add '{"name":"<harness>","version":"latest"}'`,
  ])
    assert.ok(bare.includes(line), `the prompt runs ${line}`);
  // Nothing the hub refuses its command line once a device is paired, as the one showing this is (`socket.rs`).
  assert.doesNotMatch(bare, /set_connection|device\.|pairing link/);
  assert.deepEqual(bare.match(/^\d+(?=\. )/gm), ["1", "2", "3", "4"], "its steps, numbered with no gap");
  assert.match(bare, /--data <folder>/);
  // pill-router, an account or an API provider, asked of the person: never a subscription sign-in pushed first.
  assert.ok(bare.includes(`pill-hub cmd pill_router.connect '{"url":"<url>"}'`), "the prompt connects pill-router");
  assert.ok(bare.includes(`pill-hub cmd harness.set_auth '{"harness":"<harness>","mode":"pill_router"}'`), "the prompt puts a harness on pill-router");
  assert.match(bare, /on pill-router, on an account I am signed in to, or on an API provider/);
  assert.doesNotMatch(bare, /Use the accounts I am signed in to/);
  assert.doesNotMatch(bare, /get status/, "process stats are not setup: `read hub.status` is");
  // Only what is installed, never a usage-only tool.
  assert.match(bare, /"installed": true, skipping any marked "usage_only"/);
  // Once the hub has said (`hub.status`'s `cli`): every command names its CLI and folder, quoted for a shell.
  const p = d.agentPrompt("Fern", { bin: "/Applications/Pill Hub.app/pill-hub", data: "/Users/sam/it's here/hub" });
  const hub = `'/Applications/Pill Hub.app/pill-hub' --data '/Users/sam/it'\\''s here/hub'`;
  for (const line of [`${hub} read hub.status`, `${hub} read memory.detect`, `${hub} cmd workspace.name_assistant '{"name":"Fern"}'`]) assert.ok(p.includes(line), `the prompt runs ${line}`);
  assert.doesNotMatch(p, /--data <folder>/);
  assert.doesNotMatch(p, /not on the PATH/);
  // Half known: the folder but not the binary keeps the PATH hint (and asks for no folder); the binary alone asks for the folder.
  const dataOnly = d.agentPrompt("Fern", { bin: null, data: "/var/lib/pill" });
  assert.ok(dataOnly.includes(`pill-hub --data /var/lib/pill read hub.status`));
  assert.match(dataOnly, /If `pill-hub` is not on the PATH/);
  assert.doesNotMatch(dataOnly, /--data <folder>/);
  const binOnly = d.agentPrompt("Fern", { bin: "/opt/pill/pill-hub", data: null });
  assert.doesNotMatch(binOnly, /not on the PATH/);
  assert.match(binOnly, /add `--data <folder>` to each command/);
  for (const text of [dataOnly, binOnly]) assert.doesNotMatch(text, BAD_COPY);
  assert.equal(d.hubCommand({ bin: "/opt/pill/pill-hub", data: "/var/lib/pill" }), "/opt/pill/pill-hub --data /var/lib/pill");
  assert.equal(d.hubCommand(null), "pill-hub");
  assert.equal(d.shQuote("a b"), "'a b'");
  assert.equal(d.shQuote("it's"), "'it'\\''s'");
  for (const text of [bare, p]) {
    assert.doesNotMatch(text, /pill setup/);
    assert.doesNotMatch(text, BAD_COPY);
  }
  // Offered the guide's Memory step: past sessions are one more step, after the harnesses; without it, to the letter as above.
  assert.equal(d.agentPrompt("Fern", null, { memory: false }), bare);
  const past = d.agentPrompt("Fern", null, { memory: true });
  assert.deepEqual(past.match(/^\d+(?=\. )/gm), ["1", "2", "3", "4", "5"]);
  assert.match(past, /^4\. Optional: my past sessions\. `pill-hub read memory\.detect` also counts them \(`sessions`, and `sessions_extra` for other folders\)\. Tell me what you found and ask which to add to Memory\. Skip "usage_only" and a count of 0\.$/m);
  assert.ok(past.includes(`   For each one: \`pill-hub cmd source.add '{"node":"<node>","path":"<folder>","name":"<harness>","format":{"kind":"harness","harness":"<harness>"}}'\``));
  assert.match(past, /Do not wait for it\.\n5\. Ask me before anything that costs money/);
  assert.doesNotMatch(past, BAD_COPY);
  assert.equal(past.replace(/^4\. Optional[\s\S]*?(?=^5\. )/m, "").replace("\n5. ", "\n4. "), bare, "nothing else is said otherwise");
  // A name never breaks out of its quotes.
  assert.equal(d.promptName(`O'Neil "the" \`bot\`\n`), "ONeil the bot");
  assert.equal(d.promptName("   "), "Pill-E");
  assert.ok(d.agentPrompt(`a'b`).includes(`'{"name":"ab"}'`));
});

test("the guide's copy: no mid-dot, em dash or en dash, and pill.dev only as a domain", async () => {
  const d = await load("onboarding/data");
  // Every word of the guide is the catalog's; the tables hold some by their key.
  const { onboarding } = await load("i18n/catalogs/en/onboarding");
  assert.ok(Object.keys(onboarding).length > 300);
  const words = JSON.stringify([onboarding, d.STEPS, d.BEATS, d.FACTS, d.DIAL, d.ASKS, d.DISCS, d.HOME_THREADS, d.OUTCOMES, d.ROLES, d.PLUGS, d.HARNESSES, d.WAYS, d.CHECKS]);
  assert.doesNotMatch(words, BAD_COPY);
  assert.doesNotMatch(words, /pill\.dev/);
  // The screens' own words too.
  for (const f of ["steps.tsx", "HarnessesStep.tsx", "DevicesStep.tsx", "AgentStep.tsx", "MiniPreview.tsx", "Onboarding.tsx", "parts.tsx"]) {
    const text = readFileSync(resolve(here, "../src/onboarding", f), "utf8").replace(/\/\/.*$|\/\*[\s\S]*?\*\//gm, "");
    assert.doesNotMatch(text, BAD_COPY, f);
  }
  // Every rule of its stylesheet is the guide's: under `.onb`, or an `onb-` class or keyframes.
  const css = readFileSync(resolve(here, "../src/onboarding/onboarding.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const selectors = [...css.matchAll(/(^|[}{])\s*([^{}@][^{}]*)\{/g)].map((m) => m[2].trim()).filter((x) => x && !x.startsWith("@") && !/^(from|to|\d+%)/.test(x));
  // Split on the commas between selectors, never those inside `:is(...)`.
  const parts = (sel) => {
    const out = [""];
    let depth = 0;
    for (const ch of sel) {
      if (ch === "(") depth++;
      if (ch === ")") depth--;
      if (ch === "," && depth === 0) out.push("");
      else out[out.length - 1] += ch;
    }
    return out.map((x) => x.trim()).filter(Boolean);
  };
  for (const sel of selectors) for (const one of parts(sel)) assert.match(one, /\.onb\b|\.onbw\b|onb-/, `scoped: ${one}`);
  // No orange outside the logo.
  assert.doesNotMatch(css, /#(ff|f[0-9a-f])[6-9a][0-9a-f]{3}\b|orange/i);
});

test("opening by itself: never before the first sync settled, only for a fresh workspace never closed here", async () => {
  const s = await load("onboarding/state");
  const base = { settled: true, ready: false, threads: 0, projects: 0, seen: null };
  assert.equal(s.shouldAutoOpenOnboarding(base), "open");
  // The app's one first-sync guard (`syncSettled`, held steady): opened at Home, a newly paired device's first part
  // carries no thread and no project, so it is never decided on before its first whole catch-up.
  assert.equal(s.shouldAutoOpenOnboarding({ ...base, settled: false }), "wait");
  assert.equal(s.shouldAutoOpenOnboarding({ ...base, settled: undefined }), "wait");
  // Not before the hub has said whether it can run anything, nor before the lists are read.
  assert.equal(s.shouldAutoOpenOnboarding({ ...base, ready: undefined }), "wait");
  assert.equal(s.shouldAutoOpenOnboarding({ ...base, threads: undefined }), "wait");
  assert.equal(s.shouldAutoOpenOnboarding({ ...base, projects: undefined }), "wait");
  // A workspace that can run things, or holds a thread or a project, or a device that closed it: never.
  assert.equal(s.shouldAutoOpenOnboarding({ ...base, ready: true }), "skip");
  assert.equal(s.shouldAutoOpenOnboarding({ ...base, threads: 1 }), "skip");
  assert.equal(s.shouldAutoOpenOnboarding({ ...base, projects: 1 }), "skip");
  assert.equal(s.shouldAutoOpenOnboarding({ ...base, seen: "1" }), "skip");
  assert.equal(s.WELCOME_SEEN, "pill.welcome-seen");
  // The guard itself (`workspaceKnown`, under `syncSettled`): a device that held a whole copy knows at once; one that
  // started empty only once a whole catch-up ended.
  const l = await load("shell/link");
  assert.equal(l.workspaceKnown({ ...l.NO_LATCHES, startedEmpty: true, hadWholeCopy: false, firstSeen: true }), false);
  assert.equal(l.workspaceKnown({ ...l.NO_LATCHES, startedEmpty: true, hadWholeCopy: false, caughtUpOnce: true }), true);
  assert.equal(l.workspaceKnown({ ...l.NO_LATCHES, startedEmpty: false, hadWholeCopy: true }), true);
});

test("the guide's addresses: each screen written and read back, never the Assistant's", async () => {
  const s = await load("onboarding/state");
  const cases = [
    [[], { step: "welcome" }, "onboarding"],
    [["how", "3"], { step: "how", beat: 3 }, "onboarding/how/3"],
    [["how"], { step: "how", beat: 1 }, "onboarding/how/1"],
    [["how", "9"], { step: "how", beat: 5 }, "onboarding/how/5"],
    [["assistant"], { step: "assistant" }, "onboarding/assistant"],
    [["harnesses"], { step: "harnesses" }, "onboarding/harnesses"],
    [["devices"], { step: "devices" }, "onboarding/devices"],
    [["agent"], { step: "agent" }, "onboarding/agent"],
    [["ready"], { step: "ready" }, "onboarding/ready"],
    [["nope"], { step: "welcome" }, "onboarding"],
  ];
  for (const [parts, place, path] of cases) {
    assert.deepEqual(s.onboardingFromParts(parts), place, parts.join("/"));
    assert.equal(s.onboardingPath(place), path);
  }
  const done = { how: true, assistant: true, harnesses: false, devices: false, ready: false };
  assert.equal(s.firstOpen(done), "harnesses");
  assert.equal(s.navStepOf("agent", done), "harnesses");
  assert.equal(s.navStepOf("welcome", done), "how");
  assert.equal(s.firstOpen({ ...done, harnesses: true, devices: true }), "ready");
});

test("adding a phone: the way a way that cannot pair falls back to, and the one move each offers", async () => {
  const s = await load("onboarding/state");
  // Keyed, on only (a key not said yet), and unkeyed: pill.link only while it can be turned on or is on, else Local.
  assert.equal(s.fallbackWay({ relayKeyed: true, relayOn: false }), "relay");
  assert.equal(s.fallbackWay({ relayKeyed: false, relayOn: true }), "relay");
  assert.equal(s.fallbackWay({ relayKeyed: true, relayOn: true }), "relay");
  assert.equal(s.fallbackWay({ relayKeyed: false, relayOn: false }), "local", "never a pill.link that cannot be turned on");
  const c = { relayKeyed: false, relayOn: false, tsFound: "", tsOn: true };
  assert.equal(s.pairMove("relay", c), "relay-on");
  assert.equal(s.pairMove("tailscale", { ...c, tsFound: "https://x.ts.net", tsOn: false }), "tailscale-on");
  assert.equal(s.pairMove("tailscale", c), "use-local", "Tailscale not on the hub's computer: nothing to turn on");
  assert.equal(s.pairMove("custom", c), "use-local");
  assert.equal(s.pairMove("custom", { ...c, relayKeyed: true }), "use-relay");
  assert.deepEqual(Object.keys(s.PAIR_MOVE).sort(), ["relay-on", "tailscale-on", "use-local", "use-relay"]);
  for (const w of Object.values(s.PAIR_MOVE)) assert.doesNotMatch(w, BAD_COPY);
});

test("the live checklist: each line from the workspace's own rows, and what only the person can do", async () => {
  const s = await load("onboarding/state");
  const facts = { wantName: "Fern", name: "Pill-E", ready: [], signInWaiting: false, unready: [], named: false, relayOn: false, relayReady: false, paired: [], pairWaiting: false };
  const at = (f) => Object.fromEntries(s.checklist(f).map((r) => [r.id, r]));
  let r = at(facts);
  assert.deepEqual(Object.keys(r), ["name", "harness", "relay", "pair"]);
  assert.ok(Object.values(r).every((x) => !x.done && x.state === "To do"));
  r = at({ ...facts, name: "Fern", ready: ["Claude"], relayOn: true, relayReady: true, paired: ["iPhone"] });
  assert.ok(Object.values(r).every((x) => x.done), J(r));
  assert.equal(r.harness.state, "Claude");
  assert.equal(r.pair.state, "iPhone");
  r = at({ ...facts, signInWaiting: true, pairWaiting: true, relayOn: true });
  assert.equal(r.harness.need, "sign-in");
  assert.equal(r.pair.need, "approve");
  assert.equal(r.relay.state, "Connecting");
  // Added but not able to run yet: the person's sign-in, in place.
  r = at({ ...facts, unready: ["Pi"] });
  assert.equal(r.harness.need, "sign-in");
  assert.equal(r.harness.state, "Pi added, not set up", "by its name: the form under it says only what it is set up with");
  assert.equal(at({ ...facts, unready: ["Pi", "Codex"] }).harness.state, "Pi and Codex added, not set up");
  // The name as the prompt sends it: an apostrophe it drops still ticks; the default ticks only once named.
  assert.equal(at({ ...facts, wantName: "O'Neil", name: "ONeil" }).name.done, true);
  assert.equal(at({ ...facts, wantName: "", name: "Pill-E" }).name.done, false, "the default before the agent ran");
  assert.equal(at({ ...facts, wantName: "", name: "Pill-E", named: true }).name.done, true);
  // P2-A: a fresh workspace already carries Pill-E, and no command renames it to itself: copying the prompt that keeps
  // it is the naming. Any other name waits on the agent's rename.
  assert.equal(s.namedByCopy("Pill-E", "Pill-E"), true);
  assert.equal(s.namedByCopy("", "Pill-E"), true, "an emptied field asks for the default");
  assert.equal(s.namedByCopy("Fern", "Fern"), true);
  assert.equal(s.namedByCopy("Fern", "Pill-E"), false);
  assert.equal(s.namedByCopy("Pill-E", "Fern"), false);
  // Progress kept on the device: a broken or older copy is never trusted.
  assert.equal(s.readProgress("{oops").tourDone, false);
  assert.equal(s.readProgress(J({ v: 0, tourDone: true })).tourDone, false);
  const kept = s.readProgress(J({ v: 1, tourDone: true, nameDone: true, tour: { facts: [1], plugDraft: "half typed" } }));
  assert.equal(kept.tourDone, true);
  assert.deepEqual(kept.tour.facts, [1]);
  assert.equal(kept.tour.plugDraft, "");
  // A hand-edited copy of the wrong shape: each field the fresh tour's, never a crash.
  const odd = s.readProgress(J({ v: 1, tour: { facts: "x", roles: { a: 1 }, plugged: null, asks: [1], dial: "loud", runsOn: 3, plugLog: [[1, 2], ["me", "hi"]] } }));
  assert.deepEqual([odd.tour.facts, odd.tour.roles, odd.tour.plugged, odd.tour.asks, odd.tour.dial], [[], [], [], {}, "nothing"]);
  assert.deepEqual(odd.tour.runsOn, { hive: "claude-code", workhorse: "codex" });
  assert.deepEqual(odd.tour.plugLog, [["me", "hi"]]);
});

// ------------------------------------------------------------ against a real hub

/** Every account removed: a bare workspace that cannot run anything, and the hub says so. */
async function unready(app) {
  for (const a of rows(app.hub, "account")) {
    const gone = cmd(app.hub, "account.remove", { account: a.name });
    assert.ok(gone.ok, J(gone));
  }
  await app.until(`(__pill.the().list({ kind: 'account' }) ?? ['unread']).length === 0`, 15_000);
}

test("a fresh workspace: the guide opens by itself, its tour, the assistant's name, harnesses, devices and pill.link, the agent mode, Escape, and opened again", async (t) => {
  const app = await openApp({ bare: true, signal: t.signal });
  try {
    await unready(app);
    step("opened by itself, once the copy is whole, as a screen of its own");
    await app.send("Page.reload", {});
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.onb #onb-h')`, 30_000);
    assert.equal(await app.run(`location.hash`), "#/onboarding");
    assert.equal(await app.run(`__pill.onboarding.isOpen()`), true);
    assert.equal(await app.run(`document.querySelector('#onb-h').textContent.trim()`), "Welcome to Pill");
    assert.ok(await app.run(`!!document.querySelector('.onb').closest('[role=dialog]')`));
    // The lockup, and a heading for the screen and nothing else as h1.
    assert.equal(await app.run(`document.querySelectorAll('.onb .onb-logo svg').length`), 2);
    assert.equal(await app.run(`document.querySelectorAll('.onb h1').length`), 1);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.onb .onb-steps .onb-st')].map((a) => a.textContent.trim())`), ["How it works", "Assistant", "Harnesses", "Devices", "Ready"]);
    assert.ok(!BAD_COPY.test(await app.run(`document.querySelector('.onb').textContent`)));
    // Nothing of the prototype's stand-ins.
    assert.doesNotMatch(await app.run(`document.querySelector('.onb').textContent`), /Dashed buttons|Start over|Paste a sample|Fail it|Run the agent|Let the link expire/);

    step("the five ideas: a fact every agent hears, the dial, places, roles and plugging in, on a sample workspace");
    await app.run(clickText(".onb a", "See how it works"));
    await app.until(`location.hash === '#/onboarding/how/1' && document.querySelector('#onb-h')?.textContent.trim() === 'One hive mind'`);
    // Focus moves to the new screen's heading once it is drawn (the next frame): waited for, not raced.
    assert.ok(await app.until(`document.activeElement?.id === 'onb-h'`, 5_000).catch(() => false), "focus on the screen's heading");
    await app.run(clickText(".onb .onb-chip", "We ship on Fridays"));
    await app.until(`[...document.querySelectorAll('.onb .onb-fact')].some((f) => f.textContent.includes('We ship on Fridays'))`);
    await app.until(`[...document.querySelectorAll('.onb .onb-who small')].map((s) => s.textContent).filter((t) => t === 'Knows 1 thing').length === 3`, 5_000);
    await app.run(`__pill.onboarding.open('how', 2)`);
    await app.until(`document.querySelector('#onb-h')?.textContent.trim() === 'Two calm places'`);
    const waitingAt = async () => Number((await app.run(`document.querySelector('.onb .onb-mh .onb-tag')?.textContent ?? '0'`)).split(" ")[0]);
    assert.equal(await waitingAt(), 3, "the gates every project has");
    await app.run(clickText(".onb .onb-opts [data-slot=segmented-control-item]", "Ask before everything"));
    await app.until(`document.querySelector('.onb .onb-mh .onb-tag')?.textContent === '6 waiting'`);
    await app.run(`[...document.querySelectorAll('.onb .onb-ask button')].find((b) => b.textContent.trim() === 'Approve').click()`);
    await app.until(`document.querySelector('.onb .onb-mh .onb-tag')?.textContent === '5 waiting'`);
    await app.run(`__pill.onboarding.open('how', 4)`);
    await app.until(`document.querySelector('#onb-h')?.textContent.trim() === 'Roles for strengths, not job titles'`);
    // The owner's ruling: Computer use runs on Codex, Reviewer on Claude Code.
    const roleOn = `Object.fromEntries([...document.querySelectorAll('.onb .onb-rr')].map((r) => [r.dataset.role, r.dataset.on]))`;
    assert.deepEqual(await app.run(roleOn), { hive: "claude-code", workhorse: "codex", reviewer: "claude-code", "computer-use": "codex", creative: "antigravity" });
    await app.run(`document.querySelector('.onb [aria-label="Add Computer use"]').click()`);
    await app.until(`document.querySelector('.onb .onb-rr[data-role=computer-use] .onb-tag')?.textContent.trim() === 'ChatGPT'`);
    await app.run(clickText(".onb .onb-seg [data-slot=segmented-control-item]", "Antigravity"));
    await app.until(`document.querySelector('.onb .onb-rr[data-role=hive]')?.dataset.on === 'antigravity'`);
    await app.run(`__pill.onboarding.open('how', 5)`);
    await app.until(`document.querySelector('#onb-h')?.textContent.trim() === 'Plug in anything'`);
    await app.run(clickText(".onb .onb-chip", "GitHub"));
    await app.until(`(document.querySelector('.onb textarea.onb-cpt')?.value ?? '').startsWith('Connect GitHub')`);
    await app.run(`document.querySelector('.onb .onb-snd[aria-label=Send]').click()`);
    await app.until(`[...document.querySelectorAll('.onb .onb-li b')].some((b) => b.textContent === 'GitHub')`, 5_000);
    // A sample: nothing reached the hub.
    assert.equal(rows(app.hub, "thread").length, 0);
    assert.equal(rows(app.hub, "project").length, 0);

    step("the assistant's name: saved on the workspace");
    await app.run(clickText(".onb a", "Set up Pill"));
    await app.until(`location.hash === '#/onboarding/assistant' && !!document.querySelector('#onb-name')`);
    await app.run(`(() => { const i = document.querySelector('#onb-name'); i.value = 'Juniper'; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await app.run(clickText(".onb .onb-acts button", "Continue"));
    await app.until(`location.hash === '#/onboarding/harnesses'`, 15_000);
    assert.equal(rows(app.hub, "workspace")[0]?.assistant_name, "Juniper");
    assert.ok(await app.run(`[...document.querySelectorAll('.onb .onb-st')].find((a) => a.textContent.includes('Assistant'))?.textContent.includes('done')`));

    step("harnesses: the shipped ones, one added for real, its way in the app's own");
    await app.until(`document.querySelector('#onb-h')?.textContent.trim() === 'Connect your harnesses'`);
    // Continue is held until a harness can run, and says why.
    assert.equal(await app.run(`document.querySelector('.onb .onb-acts .onb-btn.pri').getAttribute('aria-disabled')`), "true");
    assert.match(await app.run(`document.querySelector('#onb-why')?.textContent ?? ''`), /Add one harness to continue/);
    // pill-router is never pushed: folded under Advanced, and in no word of the step.
    assert.doesNotMatch(await app.run(`document.querySelector('.onb .onb-pane').innerText`), /pill-router/i);
    assert.equal(await app.run(`document.querySelector('.onb .onb-adv button').getAttribute('aria-expanded')`), "false");
    await app.run(clickText(".onb .onb-lk", "More harnesses"));
    await app.until(`document.querySelectorAll('.onb .onb-hr[data-harness]').length >= 5`);
    const listed = await app.run(`[...document.querySelectorAll('.onb .onb-hr[data-harness]')].map((r) => r.dataset.harness).sort()`);
    for (const h of ["claude-code", "codex", "antigravity", "opencode", "pi", "muse"]) assert.ok(listed.includes(h), `${h} offered: ${J(listed)}`);
    if (!rows(app.hub, "harness").some((h) => h.name === "opencode" && h.state !== "available")) {
      await app.run(`document.querySelector('.onb .onb-hr[data-harness=opencode] [aria-label="Add OpenCode"]').click()`);
      for (let i = 0; i < 150 && !rows(app.hub, "harness").some((h) => h.name === "opencode" && h.state !== "available"); i++) await sleep(100);
      assert.ok(rows(app.hub, "harness").some((h) => h.name === "opencode"), "harness.add reached the hub");
    }
    // Added, not able to run yet: its row opens by itself on its way in (its own account at the hub, or the app's own
    // API provider picker), and the keyboard is on that row, never dropped on the page.
    await app.until(`!!document.querySelector('.onb .onb-hr[data-harness=opencode]') && !document.querySelector('.onb .onb-hr[data-harness=opencode] .onb-add')`, 15_000);
    if ((await app.run(`document.querySelector('.onb .onb-hr[data-harness=opencode] .onb-hb').getAttribute('aria-expanded')`)) !== "true") {
      // Added before this page drew it (a re-run on a kept hub): opened by hand.
      await app.run(`document.querySelector('.onb .onb-hr[data-harness=opencode] .onb-hb').click()`);
    } else
      // The keyboard lands on the row a frame or two after it opens (the row's header takes it once it is drawn).
      assert.equal(await app.until(`!!document.activeElement?.closest('.onb-hr[data-harness=opencode]')`, 2_000).catch(() => false), true, "focus stays on the added row");
    const oc = `document.querySelector('.onb .onb-hr[data-harness=opencode]')`;
    await app.until(`!!${oc}.querySelector('.onb-hx :is(.acx-acct, .hx-api)')`, 10_000);
    // OpenCode signs in once, at the hub, like every account harness: Account or an API provider, never each machine.
    // Every way in, none pushed over the others: its account or an API provider; no pill-router, which is not connected.
    assert.deepEqual(await app.run(`[...${oc}.querySelectorAll('.onb-seg [data-slot=segmented-control-item]')].map((b) => b.textContent.trim())`), ["Account", "API provider"]);
    assert.ok(!(await app.run(`/On each (machine|node)|Signs in on each machine/.test(${oc}.innerText)`)), "one sign-in at the hub");
    // API provider: the app's own picker.
    await app.run(`[...${oc}.querySelectorAll('.onb-seg [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === 'API provider')?.click()`);
    await app.until(`!!${oc}.querySelector('.onb-hx .hx-api')`, 10_000);
    // A harness with an account: the subscription first, an API provider the other choice.
    if (rows(app.hub, "harness").some((h) => h.name === "claude-code" && h.state !== "available")) {
      await app.run(`document.querySelector('.onb .onb-hr[data-harness=claude-code] .onb-hb').click()`);
      await app.until(`!!document.querySelector('.onb .onb-hr[data-harness=claude-code] .onb-hx')`);
      assert.equal(await app.run(`document.querySelector('.onb .onb-hr[data-harness=claude-code] .onb-seg [aria-checked=true]')?.textContent.trim() ?? 'Account'`), "Account");
    }

    step("devices: pill.link first with its real switch, a real pairing link, this computer listed");
    await app.run(`__pill.onboarding.open('devices')`);
    await app.until(`document.querySelector('#onb-h')?.textContent.trim() === 'Add your phone'`);
    await app.until(`!!document.querySelector('.onb .onb-relay [role=switch]')`);
    assert.equal(await app.run(`document.querySelector('.onb .onb-relay [role=switch]').getAttribute('aria-checked')`), "false");
    assert.equal(await app.run(`document.querySelector('.onb .onb-relay [role=status]').textContent.trim()`), "Off");
    // pill.link is the default way once it is on and keyed, and the hub's preference with it off.
    assert.equal(await app.run(`__pill.onboarding.defaultVia({ relay: { on: true, available: true, hub_id: 'h', hub_key: 'k' }, tailscale: { found: 'https://x.ts.net' } })`), "relay");
    assert.equal(await app.run(`__pill.onboarding.defaultVia({ relay: { on: false, available: true, hub_id: 'h', hub_key: 'k' }, tailscale: { found: 'https://x.ts.net' } })`), "tailscale");
    assert.equal(await app.run(`__pill.onboarding.defaultVia({ relay: { on: true, available: false }, custom: 'https://pill.example.com' })`), "custom");
    assert.equal(await app.run(`__pill.onboarding.defaultVia({})`), "local");
    const ws = () => rows(app.hub, "workspace")[0];
    if (ws()?.connection?.relay?.available) {
      await app.run(`document.querySelector('.onb .onb-relay [role=switch]').click()`);
      for (let i = 0; i < 100 && ws()?.connection?.relay?.on !== true; i++) await sleep(100);
      assert.equal(ws()?.connection?.relay?.on, true, "workspace.set_connection reached the hub");
      await app.until(`(document.querySelector('.onb .onb-pairw .pplk code')?.textContent ?? '').includes('/pair/')`, 20_000);
      await app.run(`document.querySelector('.onb .onb-relay [role=switch]').click()`);
      for (let i = 0; i < 100 && ws()?.connection?.relay?.on !== false; i++) await sleep(100);
    }
    // Local always works: its link and code, made by the hub.
    await app.run(clickText(".onb .onb-lk", "Other ways to connect"));
    await app.run(`[...document.querySelectorAll('.onb .onb-opts [data-slot=segmented-control-item]')].find((b) => b.textContent.includes('Local')).click()`);
    await app.until(`!!document.querySelector('.onb .onb-pairw .pqr svg') && /^https?:\\/\\//.test(document.querySelector('.onb .onb-pairw .pplk code')?.textContent ?? '')`, 20_000);
    assert.equal(await app.run(`document.querySelector('.onb .onb-dev')?.textContent.includes('This computer')`), true);
    // The link is never said to the console.
    await app.listen();

    step("devices: a way that cannot be made ready offers pill.link back, or Local while pill.link has no key; a device waiting on approval is answered with no link on screen");
    await app.run(`[...document.querySelectorAll('.onb .onb-opts [data-slot=segmented-control-item]')].find((b) => b.textContent.includes('Address')).click()`);
    await app.until(`!document.querySelector('.onb .onb-pairw .pqr')`);
    if (!ws()?.connection?.custom) {
      const relay = ws()?.connection?.relay ?? {};
      const keyed = (relay.available === true && !!relay.hub_id && !!relay.hub_key) || relay.on === true;
      const back = await app.run(`document.querySelector('.onb .onb-acts .onb-btn.pri').textContent.trim()`);
      assert.equal(back, keyed ? "Use pill.link" : "Use Local", "never a pill.link that cannot be turned on");
      // The phone's preview says the same move, never pill.link's while the button says Local.
      const caption = await app.run(`document.querySelector('.onb .onb-phone .onb-pstate:has(.onb-finder) p')?.textContent.trim() ?? null`);
      assert.notEqual(caption, null, "the phone's preview is shown, waiting for a phone");
      assert.equal(caption, `${back} to add it.`);
      if (!keyed) {
        // Local is ready as it is: its link, made by the hub, at once; focus follows to Continue, never to the page.
        await app.run(`(() => { const b = document.querySelector('.onb .onb-acts .onb-btn.pri'); b.focus(); b.click(); })()`);
        await app.until(`!!document.querySelector('.onb .onb-pairw .pqr svg')`, 20_000);
        await app.until(`document.activeElement?.matches('.onb .onb-acts .onb-btn.pri') && document.activeElement.textContent.trim() === 'Continue'`, 5_000);
        await app.run(`[...document.querySelectorAll('.onb .onb-opts [data-slot=segmented-control-item]')].find((b) => b.textContent.includes('Address')).click()`);
        await app.until(`!document.querySelector('.onb .onb-pairw .pqr')`);
      }
    }
    // A link made elsewhere (an agent's `pill-hub cmd device.pair_link`), opened on a second screen: it waits on us.
    const minted = cmd(app.hub, "device.pair_link", { via: "local" });
    const url = (JSON.stringify(minted).match(/https?:[^"\\]*#k=[^"\\]+/) ?? [""])[0];
    assert.ok(url, `a pairing link: ${J(minted)}`);
    const second = await app.page(`http://127.0.0.1:${app.port}/${url.slice(url.indexOf("#"))}`);
    try {
      await app.until(`!!document.querySelector('.onb .ppa')`, 30_000);
      assert.deepEqual(await app.run(`[...document.querySelectorAll('.onb .ppa button')].map((b) => b.textContent.trim())`), ["Deny", "Approve"]);
      assert.equal(await app.run(`document.querySelectorAll('.onb .ppa').length`), 1, "listed once");
      await app.run(`[...document.querySelectorAll('.onb .ppa button')].find((b) => b.textContent.trim() === 'Deny').click()`);
      await app.until(`!document.querySelector('.onb .ppa')`, 15_000);
    } finally {
      await second.close();
    }

    step("the agent mode: real pill-hub commands, Copy prompt, and a checklist that ticks as they land");
    await app.run(`__pill.onboarding.open('agent')`);
    await app.until(`document.querySelector('#onb-h')?.textContent.trim() === 'Hand it to your agent'`);
    // The harness waiting on its way in: the choice, then its panel under it, never side by side in one squeezed line.
    const real = `document.querySelector('.onb .onb-ck [data-check=harness] .sub.onb-hx > .onb-real')`;
    await app.until(`!!${real}?.querySelector(':scope > .onb-seg')`, 15_000);
    const stack = await app.run(`(() => { const r = ${real}; const seg = r.querySelector(':scope > .onb-seg'); const s = seg.getBoundingClientRect(); const p = [...r.children].find((e) => e !== seg && e.getBoundingClientRect().height > 0)?.getBoundingClientRect(); const cs = getComputedStyle(r); return { seg: { top: s.top, bottom: s.bottom }, panel: p ? { top: p.top, left: p.left, width: p.width } : null, real: r.getBoundingClientRect().width, display: cs.display, white: cs.whiteSpace }; })()`);
    assert.ok(stack.panel, `a panel under the choice: ${J(stack)}`);
    assert.ok(stack.panel.top >= stack.seg.bottom - 1, `the panel stands under the choice: ${J(stack)}`);
    assert.equal(stack.white, "normal", J(stack));
    await app.run(`(() => { const i = document.querySelector('#onb-aname'); i.value = 'Fern'; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await app.until(`document.querySelector('.onb .onb-prompt pre')?.textContent.includes('{"name":"Fern"}')`);
    // Once the hub has said where it is, every command names its CLI and folder.
    await app.until(`document.querySelector('.onb .onb-prompt pre')?.textContent.includes('--data')`, 15_000);
    const prompt = await app.run(`document.querySelector('.onb .onb-prompt pre').textContent`);
    assert.match(prompt, / read hub\.status/);
    assert.match(prompt, / read memory\.detect/);
    assert.match(prompt, / cmd workspace\.name_assistant '\{"name":"Fern"\}'/);
    assert.doesNotMatch(prompt, /device\.|set_connection/, "nothing the hub takes from a signed-in device alone");
    assert.doesNotMatch(prompt, /pill setup|get status/);
    await app.run(`(() => { window.__copied = null; Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: (t) => { window.__copied = t; return Promise.resolve(); } } }); return true; })()`);
    await app.run(`document.querySelector('.onb .onb-copy').click()`);
    await app.until(`document.querySelector('.onb .onb-copy')?.textContent.trim() === 'Copied'`);
    assert.equal(await app.run(`window.__copied`), prompt);
    // A clipboard that refuses: the prompt is selected to copy by hand, and said so.
    await app.run(`(() => { Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: () => Promise.reject(new Error('no')) } }); document.execCommand = () => false; return true; })()`);
    await sleep(1_900);
    await app.run(`document.querySelector('.onb .onb-copy').click()`);
    await app.until(`/not allowed/.test(document.querySelector('.onb .onb-prompt .onb-status')?.textContent ?? '')`);
    assert.equal(await app.run(`getSelection().toString().includes('read hub.status')`), true);
    // The agent runs the prompt's commands as written, in a shell never told where the hub keeps its data: each runs,
    // and the name line ticks on its own as its command lands.
    assert.equal(await app.run(`document.querySelector('.onb [data-check=name]').hasAttribute('data-done')`), false);
    const lines = [...prompt.matchAll(/`([^`]*--data[^`]*)`/g)].map((m) => m[1]).filter((l) => !/<[^>]+>/.test(l));
    assert.equal(lines.length, 3, `the prompt's commands with nothing to fill in: ${J(lines)}`);
    const env = { ...process.env };
    delete env.PILL_HUB_DATA;
    for (const line of lines) {
      let out = "";
      try {
        out = execFileSync("sh", ["-c", line], { env, stdio: ["ignore", "pipe", "pipe"], timeout: 30_000 }).toString();
      } catch (e) {
        out = `${e.stdout ?? ""}${e.stderr ?? ""}`;
      }
      assert.doesNotMatch(out, /PILL_HUB_DATA is not set|No such file|not found/, `ran: ${line}\n${out}`);
      const answer = JSON.parse(out.slice(out.indexOf("{")));
      assert.equal(answer.ok, true, `${line}: ${out}`);
    }
    await app.until(`document.querySelector('.onb [data-check=name]')?.hasAttribute('data-done')`, 15_000);
    assert.equal(await app.run(`document.querySelector('.onb [data-check=name] small').textContent`), "Fern");
    assert.equal(await app.run(`document.querySelector('.onb [data-check=pair]').hasAttribute('data-done')`), false);
    assert.deepEqual(app.said.filter((x) => /#k=|pd_[A-Za-z0-9]/.test(x.text)), [], "no pairing link or token said to the console");

    step("Escape closes it into Home, seen; opened again by its address, Settings and Home's card");
    await app.run(`document.activeElement?.blur?.(); document.querySelector('.onb').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); true`);
    await app.until(`!document.querySelector('.onb')`, 10_000);
    assert.equal(await app.run(`localStorage.getItem('pill.welcome-seen')`), "1");
    assert.doesNotMatch(await app.run(`location.hash`), /onboarding/);
    // Named Juniper here, then Fern by the agent: closing never sends Juniper back over it (P1-2). Checked before the
    // guide's state is reset, so the visit's Juniper is still there to be sent if closing ever did.
    await sleep(1_500);
    assert.equal(rows(app.hub, "workspace")[0]?.assistant_name, "Fern", "the agent's rename stays");

    step("Ready after the agent: the assistant named by the agent is done, on this device or any other");
    await app.run(`__pill.onboarding.reset(); true`);
    await app.run(`__pill.onboarding.open('ready')`);
    await app.until(`document.querySelector('#onb-h')?.textContent.trim().length > 0 && document.querySelector('.onb-stage')?.dataset.step === 'ready'`);
    assert.equal(await app.run(`[...document.querySelectorAll('.onb .onb-kv dd')][0]?.textContent`), "Fern");
    assert.ok(await app.run(`[...document.querySelectorAll('.onb .onb-st')].find((a) => a.textContent.includes('Assistant'))?.textContent.includes('done')`), "Assistant done from the workspace's name");
    await app.run(`__pill.onboarding.close()`);
    await app.until(`!document.querySelector('.onb')`, 10_000);
    assert.equal(rows(app.hub, "workspace")[0]?.assistant_name, "Fern", "still the agent's name");
    await app.send("Page.reload", {});
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    await sleep(1_500);
    assert.equal(await app.run(`document.querySelectorAll('.onb').length`), 0, "closed once, never by itself again");
    await app.run(`location.hash = '#/onboarding/devices'; true`);
    await app.until(`document.querySelector('.onb #onb-h')?.textContent.trim() === 'Add your phone'`);
    await app.run(`__pill.onboarding.close()`);
    await app.until(`!document.querySelector('.onb')`);
    await app.run(`__pill.openSystem('System', null, true)`);
    await app.until(`!!document.querySelector('.sys-guide')`, 10_000);
    await app.run(`document.querySelector('.sys-guide').click()`);
    await app.until(`!!document.querySelector('.onb #onb-h') && !document.querySelector('.sysw')`, 10_000);
    await app.run(`__pill.onboarding.close()`);
    await app.until(`!document.querySelector('.onb')`);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.gs .gs-guide')`, 15_000);
    await app.run(`document.querySelector('.gs .gs-guide').click()`);
    await app.until(`!!document.querySelector('.onb #onb-h')`);
    assert.match(await app.run(`location.hash`), /^#\/onboarding/);
    // The tour is done and the name saved: Home's card resumes at the first step still to do.
    assert.equal(await app.run(`location.hash`), "#/onboarding/harnesses");
  } finally {
    await app.close();
  }
});

/** A stand-in pill-router on this machine: `/v1/capabilities` as pill-router 0.2 answers it, any other path 404. */
async function routerStandIn() {
  const { createServer } = await import("node:http");
  const capabilities = {
    service: "pill-router",
    version: "0.2.0",
    auth: { data_plane_protected: false },
    grant_brokers: { antigravity: { available: false } },
    models: [
      { id: "gpt-6-sol", wires: ["openai_responses", "openai_chat"], recommended_harnesses: ["codex", "opencode"] },
      { id: "claude-opus-5-5", wires: ["anthropic"], recommended_harnesses: ["claude-code"] },
    ],
  };
  const server = createServer((req, res) => {
    res.writeHead(req.url === "/v1/capabilities" ? 200 : 404, { "content-type": "application/json" });
    res.end(req.url === "/v1/capabilities" ? J(capabilities) : "{}");
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  return { url: `http://127.0.0.1:${server.address().port}`, close: () => server.close() };
}

test("no harness on any machine: Claude Code and Codex suggested, each staying put as one is added, none listed twice", async (t) => {
  const app = await openApp({ bare: true, signal: t.signal });
  const groups = `[...document.querySelectorAll('.onb .onb-body > .onb-grp:not([data-slot=collapsible], .onb-adv)')].map((g) => ({ label: g.querySelector(':scope > .onb-lab')?.textContent.trim(), rows: [...g.querySelectorAll('.onb-hr[data-harness]')].map((r) => r.dataset.harness) })).filter((g) => g.label)`;
  const suggested = async () => (await app.run(groups)).find((g) => g.label === "Suggested")?.rows;
  const all = `[...document.querySelectorAll('.onb .onb-hr[data-harness]')].map((r) => r.dataset.harness)`;
  const heads = `[...document.querySelectorAll('.onb .onb-body .onb-grp > .onb-lab')].map((l) => l.textContent.trim())`;
  /** The guide opened anew over what a machine's look for harnesses answers (the demo's node answers none). */
  const openOver = async (harnesses) => {
    await app.run(`(() => { __pill.onboarding.close(); const p = __pill.the(); window.__read ??= p.read.bind(p); p.read = (name, args) => name === 'memory.detect' ? Promise.resolve({ machines: [{ node: 'n', name: 'This Mac', connected: true, harnesses: ${J(harnesses)} }] }) : window.__read(name, args); return true; })()`);
    await app.until(`!document.querySelector('.onb')`, 10_000);
    await app.run(`__pill.onboarding.open('harnesses')`);
    await app.until(`document.querySelector('#onb-h')?.textContent.trim() === 'Connect your harnesses'`, 20_000);
  };
  try {
    await unready(app);
    for (const h of rows(app.hub, "harness").filter((x) => x.state !== "available")) assert.ok(cmd(app.hub, "harness.remove", { harness: h.name }).ok, h.name);
    // Gone from the page too before the guide opens: a row once in the list stays in it.
    await app.until(`(() => { const p = __pill.the(), ids = p.list({ kind: 'harness', order: [{ field: 'name' }] }); return !!ids && ids.every((id) => (p.row('harness', id)?.state ?? 'available') === 'available'); })()`, 15_000);

    step("none installed: the two in the first list, and only there");
    await openOver([]);
    await app.until(`${heads}.includes('Suggested')`, 20_000);
    assert.deepEqual(await suggested(), ["claude-code", "codex"]);
    assert.deepEqual(await app.run(heads), ["Suggested"], "no empty group beside it");
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.onb .onb-hr[data-harness] .st2')].slice(0, 2).map((x) => x.textContent)`), ["Installs on first use", "Installs on first use"]);
    await app.run(clickText(".onb .onb-lk", "More harnesses"));
    await app.until(`${all}.length === 6`, 10_000);
    assert.equal(new Set(await app.run(all)).size, 6, "each harness once");
    assert.deepEqual((await app.run(all)).slice(2), ["antigravity", "opencode", "pi", "muse"]);
    assert.equal(await app.run(`document.querySelector('.onb .onb-hr[data-harness=pi] .st2').textContent`), "Installs on first use");

    step("one found that is too old for Pill: on this machine still, said to update, and the two still suggested beside it");
    await openOver([{ harness: "opencode", installed: true, version: "1.4.0", error: "OpenCode 2.3.1 or later is required", signed_in: null }]);
    await app.until(`${heads}.includes('On this machine')`, 20_000);
    assert.deepEqual(await suggested(), ["claude-code", "codex"]);
    assert.equal(await app.run(`document.querySelector('.onb .onb-hr[data-harness=opencode] .st2').textContent`), "Updates on first use");
    const listed = await app.run(all);
    assert.equal(new Set(listed).size, listed.length, J(listed));
    await openOver([]);
    await app.until(`${heads}.includes('Suggested')`, 20_000);

    step("Codex added: open on its way in, Claude Code still beside it");
    await app.run(`document.querySelector('.onb [aria-label="Add ChatGPT"]').click()`);
    await app.until(`!!document.querySelector('.onb .onb-hr[data-harness=codex].open .onb-seg')`, 20_000);
    assert.deepEqual(await suggested(), ["claude-code", "codex"], "neither moved");
    const now = await app.run(all);
    assert.equal(new Set(now).size, now.length, J(now));
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.onb .onb-hr[data-harness=codex] .onb-seg [data-slot=segmented-control-item]')].map((b) => b.textContent.trim())`), ["Account", "API provider"]);

    step("one installed: On this machine, and nothing suggested, before and after it is added");
    await openOver([{ harness: "antigravity", installed: true, signed_in: false }]);
    await app.until(`!!document.querySelector('.onb .onb-hr[data-harness=antigravity]')`, 20_000);
    assert.ok(!(await app.run(heads)).includes("Suggested"), J(await app.run(heads)));
    await app.run(`document.querySelector('.onb [aria-label="Add Antigravity"]').click()`);
    await app.until(`!!document.querySelector('.onb .onb-hr[data-harness=antigravity] .onb-seg')`, 20_000);
    assert.ok(!(await app.run(heads)).includes("Suggested"), "adding the one installed suggests nothing");
  } finally {
    await app.close();
  }
});

test("pill-router only: connected in the guide, every harness put on it in one tap, no sign-in, and Continue", async (t) => {
  const router = await routerStandIn();
  const app = await openApp({ bare: true, signal: t.signal });
  const onb = `document.querySelector('.onb')`;
  const prRow = `document.querySelector('.onb .onb-pr')`;
  const form = `${prRow}?.querySelector('form[aria-label="Connect pill-router"]')`;
  const typeIn = (input, words) => `(() => { const e = ${input}; if (!e) return false; e.focus(); e.value = ${J(words)}; e.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
  const button = (within, words) => `[...(${within})?.querySelectorAll('button') ?? []].find((b) => b.textContent.trim() === ${J(words)})`;
  try {
    await unready(app);
    // A harness added and nothing to run it on: the guide's harnesses step, with no account anywhere.
    if (!rows(app.hub, "harness").some((h) => h.name === "claude-code" && h.state !== "available")) assert.ok(cmd(app.hub, "harness.add", { name: "claude-code", version: "latest" }).ok);
    await app.run(`(() => { const p = __pill.the(); window.__sent = []; const send = p.send.bind(p); p.send = (name, args, opts) => (window.__sent.push({ name, args }), send(name, args, opts)); return true; })()`);
    await app.run(`__pill.onboarding.open('harnesses')`);
    await app.until(`document.querySelector('#onb-h')?.textContent.trim() === 'Connect your harnesses'`, 20_000);

    step("pill-router folded under Advanced, last, calm and not connected; no row pushes a sign-in");
    const advanced = `document.querySelector('.onb .onb-adv button')`;
    assert.equal(await app.run(`${advanced}.getAttribute('aria-expanded')`), "false", "folded to start");
    assert.equal(await app.run(`${advanced}.textContent.trim()`), "Advanced", "nothing to say while it is not connected");
    assert.equal(await app.run(`[...document.querySelectorAll('.onb .onb-body > *')].at(-1).classList.contains('onb-adv')`), true, "the last of the step");
    assert.doesNotMatch(await app.run(`document.querySelector('.onb .onb-pane').innerText`), /pill-router/i);
    await app.run(`${advanced}.click()`);
    await app.until(`${prRow}?.checkVisibility()`);
    assert.equal(await app.run(`${prRow}.querySelector('.nm').textContent`), "pill-router");
    assert.equal(await app.run(`${prRow}.querySelector('.st2').textContent`), "Not connected");
    assert.equal(await app.run(`${prRow}.querySelectorAll('.dot, [class*=dot]').length`), 0, "no status dot");
    assert.doesNotMatch(await app.run(`document.querySelector('.onb-lede').textContent`), /subscription|pill-router/);
    assert.match(await app.run(`document.querySelector('.onb-lede').textContent`), /Sign in with an account or an API provider/);
    const rowWords = await app.run(`[...document.querySelectorAll('.onb .onb-hr[data-harness] .st2')].map((s) => s.textContent)`);
    assert.ok(!rowWords.some((w) => /Not signed in|Signs in with|Choose an API provider/.test(w)), J(rowWords));
    assert.ok(!(await app.run(`[...document.querySelectorAll('.onb .onb-hr[data-harness] button')].some((b) => b.textContent.trim() === 'Sign in')`)), "no Sign in button");
    assert.equal(await app.run(`document.querySelector('.onb .onb-hr[data-harness=claude-code] .st2')?.textContent`), "Not set up");
    assert.doesNotMatch(await app.run(`${onb}.textContent`), PUSHED, "the preview pushes no sign-in");

    step("its connect form in place: the address checked as typed, a look, then Connect");
    await app.run(`${prRow}.querySelector('[aria-label="Connect pill-router"]').click()`);
    await app.until(`!!${form}`);
    assert.equal(await app.run(`${form}.querySelector('input[inputmode=url]').value`), "http://127.0.0.1:8317");
    assert.equal(await app.run(`${form}.querySelector('input[type=password]').placeholder`), "Leave blank if none");
    assert.equal(await app.run(`${form}.querySelector('input[inputmode=url]').getAttribute('spellcheck')`), "false");
    assert.ok(await app.run(typeIn(`${form}.querySelector('input[inputmode=url]')`, "http://my-server:8317")));
    await app.until(`!!${form}.querySelector('.onb-prw')?.textContent`);
    assert.equal(await app.run(`${button(form, "Connect")}.disabled && ${button(form, "Test connection")}.disabled`), true);
    assert.ok(await app.run(typeIn(`${form}.querySelector('input[inputmode=url]')`, router.url)));
    await app.until(`!${form}.querySelector('.onb-prw')`);
    await app.run(`${button(form, "Test connection")}.click()`);
    const said = await app.until(`(() => { const t = ${form}?.querySelector('.onb-prs')?.textContent; return t && t !== 'Testing' ? t : ''; })()`, 20_000);
    assert.equal(said, "Reachable, version 0.2.0, 2 models, Open");
    await app.run(`${button(form, "Connect")}.click()`);
    for (let i = 0; i < 200 && !rows(app.hub, "workspace")[0]?.pill_router; i++) await sleep(100);
    assert.equal(rows(app.hub, "workspace")[0]?.pill_router?.url, router.url);
    assert.deepEqual(await app.run(`window.__sent.filter((c) => c.name === 'pill_router.connect').map((c) => c.args)`), [{ url: router.url }]);

    step("connected: how it stands, and one tap puts every compatible harness on it");
    const useFor = `[...(${prRow})?.querySelectorAll('button') ?? []].find((b) => /^Use for /.test(b.textContent.trim()))`;
    await app.until(`!!${useFor}`, 20_000);
    assert.equal(await app.run(`!!${form}`), false, "the form goes once connected");
    assert.equal(await app.run(`${advanced}.querySelector('.onb-tag')?.textContent`), "pill-router connected", "said on the fold");
    assert.equal(await app.run(`${useFor}.classList.contains('pri')`), true);
    assert.doesNotMatch(await app.run(`${onb}.textContent`), PUSHED, "connected: the preview pushes no sign-in");
    // Its name starts with what it says (WCAG 2.5.3): the words on it, then the harnesses it moves.
    const useName = await app.run(`(() => { const b = ${useFor}; return { text: b.textContent.trim(), label: b.getAttribute('aria-label') }; })()`);
    assert.ok(useName.label === null || useName.label.startsWith(`${useName.text}:`), J(useName));
    // A harness not set up, opened now: pill-router is its way in to start, one tap away, no sign-in offered.
    const ccRow = `document.querySelector('.onb .onb-hr[data-harness=claude-code]')`;
    await app.run(`${ccRow}.querySelector('.onb-hb').click()`);
    await app.until(`!!${ccRow}.querySelector('.onb-seg [aria-checked=true]')`, 10_000);
    assert.equal(await app.run(`${ccRow}.querySelector('.onb-seg [aria-checked=true]').textContent.trim()`), "pill-router");
    assert.ok(await app.run(`[...${ccRow}.querySelectorAll('.onb-pra button')].some((b) => b.textContent.trim() === 'Use pill-router')`), "Use pill-router offered");
    assert.ok(!(await app.run(`[...${ccRow}.querySelectorAll('button')].some((b) => b.textContent.trim() === 'Sign in')`)), "no Sign in offered");
    await app.run(`${ccRow}.querySelector('.onb-hb').click()`);
    await app.until(`!${ccRow}.querySelector('.onb-seg')`, 10_000);
    await app.run(`${useFor}.click()`);
    const added = () => rows(app.hub, "harness").filter((h) => h.state !== "available" && ["claude-code", "codex", "opencode", "pi", "antigravity", "muse", "codex-security"].includes(h.name)).map((h) => h.name);
    const onRouter = () => Object.entries(rows(app.hub, "workspace")[0]?.routing?.harnesses ?? {}).filter(([, r]) => r.mode === "pill_router").map(([h]) => h);
    for (let i = 0; i < 300 && !(added().length && added().every((h) => onRouter().includes(h))); i++) await sleep(100);
    assert.ok(added().includes("claude-code"), J(added()));
    assert.deepEqual(added().filter((h) => !onRouter().includes(h)), [], `every compatible harness on pill-router: ${J(onRouter())}`);
    assert.ok((await app.run(`window.__sent.filter((c) => c.name === 'harness.set_auth').map((c) => c.args)`)).every((a) => a.mode === "pill_router"));
    // No sign-in anywhere: not one account in the workspace.
    assert.equal(rows(app.hub, "account").length, 0, "no account signed in");

    step("each harness ready on pill-router, its way in a third choice, and Continue");
    await app.until(`!${useFor} && document.querySelector('.onb .onb-hr[data-harness=claude-code] .st2')?.textContent === 'On pill-router'`, 20_000);
    await app.until(`document.querySelector('.onb .onb-acts .onb-btn.pri')?.getAttribute('aria-disabled') === null`, 10_000);
    assert.match(await app.run(`${prRow}.querySelector('.st2').textContent`), /harness(es)? on it$/);
    await app.run(`document.querySelector('.onb .onb-hr[data-harness=claude-code] .onb-hb').click()`);
    const seg = `[...document.querySelectorAll('.onb .onb-hr[data-harness=claude-code] .onb-seg [data-slot=segmented-control-item]')]`;
    await app.until(`${seg}.length === 3`);
    assert.deepEqual(await app.run(`${seg}.map((b) => b.textContent.trim())`), ["Account", "pill-router", "API provider"]);
    assert.equal(await app.run(`${seg}.find((b) => b.getAttribute('aria-checked') === 'true')?.textContent.trim()`), "pill-router");
    assert.match(await app.run(`document.querySelector('.onb .onb-hr[data-harness=claude-code] .onb-prst')?.textContent ?? ''`), /^On pill-router/);
    assert.doesNotMatch(await app.run(`${onb}.textContent`), /Change how it gets in from Settings/);
    assert.ok(!BAD_COPY.test(await app.run(`${onb}.textContent`)));
    assert.doesNotMatch(await app.run(`${onb}.textContent`), PUSHED);
    await app.run(clickText(".onb .onb-acts button", "Continue"));
    await app.until(`location.hash === '#/onboarding/devices'`, 10_000);

    step("the agent mode: its sign-in line offers pill-router too, and its prompt names it");
    const prompt = await app.run(`(__pill.onboarding.open('agent'), new Promise((r) => setTimeout(() => r(document.querySelector('.onb .onb-prompt pre')?.textContent ?? ''), 800)))`);
    assert.match(prompt, /pill_router\.connect/);
    assert.match(prompt, /harness\.set_auth/);

    step("no API provider anywhere: Pi stays on pill-router, its switch held, saying why, and nothing the hub would refuse is sent");
    assert.equal(rows(app.hub, "account").filter((a) => a.kind === "key").length, 0, "a bare hub: no API provider");
    if (!rows(app.hub, "harness").some((h) => h.name === "pi" && h.state !== "available")) assert.ok(cmd(app.hub, "harness.add", { name: "pi", version: "latest" }).ok);
    if (rows(app.hub, "workspace")[0]?.routing?.harnesses?.pi?.mode !== "pill_router") assert.ok(cmd(app.hub, "harness.set_auth", { harness: "pi", mode: "pill_router" }).ok);
    await app.run(`(__pill.onboarding.close(), true)`);
    // By Models' own row, as a person goes (a deep link races the workspace's first read).
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/settings/models` });
    await app.until(`typeof __pill !== 'undefined'`, 30_000);
    await app.run(`(() => { const p = __pill.the(); window.__sent = []; const send = p.send.bind(p); p.send = (name, args, opts) => (window.__sent.push({ name, args }), send(name, args, opts)); return true; })()`);
    const modelsPr = `document.querySelector('.us-page ul[aria-label=Providers] > li:first-child .u-row')`;
    await app.until(`!!${modelsPr} && ${modelsPr}.querySelector('.u-set-v')?.textContent !== 'Not connected'`, 30_000);
    await app.run(`${modelsPr}.click()`);
    const piSwitch = `document.querySelector('.pr-harnesses li[data-harness=pi] [role=switch]')`;
    await app.until(`!!${piSwitch}`, 30_000);
    await app.until(`${piSwitch}.getAttribute('aria-checked') === 'true' && ${piSwitch}.disabled === true`, 15_000);
    const hint = await app.run(`${piSwitch}.getAttribute('aria-describedby')`);
    assert.ok(hint, "the held switch is described by its hint");
    assert.equal(await app.run(`document.getElementById(${J(hint)})?.textContent`), "Add an API provider to switch off pill-router");
    await app.run(`${piSwitch}.click()`);
    await sleep(500);
    assert.deepEqual(await app.run(`window.__sent.filter((c) => c.name === 'harness.set_auth')`), [], "no harness.set_auth sent");
    assert.equal(await app.run(`${piSwitch}.getAttribute('aria-checked')`), "true");
    assert.equal(rows(app.hub, "workspace")[0]?.routing?.harnesses?.pi?.mode, "pill_router");
  } finally {
    await app.close();
    router.close();
  }
});

test("the agent mode with the default name: copying the prompt that keeps Pill-E names it, and Ready says so", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    // A fresh workspace's own name (`store.rs`): Pill-E, already carried, so the prompt never renames it.
    const named = cmd(app.hub, "workspace.name_assistant", { name: "Pill-E" });
    assert.ok(named.ok, J(named));
    await app.run(`__pill.onboarding.reset(); true`);
    await app.run(`__pill.onboarding.open('agent')`);
    await app.until(`document.querySelector('#onb-h')?.textContent.trim() === 'Hand it to your agent'`);
    await app.until(`document.querySelector('.onb .onb-prompt pre')?.textContent.includes('{"name":"Pill-E"}')`, 15_000);
    assert.equal(await app.run(`document.querySelector('#onb-aname').value`), "Pill-E", "pre-filled with the default");
    assert.equal(await app.run(`document.querySelector('.onb [data-check=name]').hasAttribute('data-done')`), false, "not before the prompt is handed over");
    await app.run(`(() => { Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: () => Promise.resolve() } }); return true; })()`);
    await app.run(`document.querySelector('.onb .onb-copy').click()`);
    await app.until(`document.querySelector('.onb .onb-copy')?.textContent.trim() === 'Copied'`);
    await app.until(`document.querySelector('.onb [data-check=name]')?.hasAttribute('data-done')`, 10_000);
    assert.equal(await app.run(`document.querySelector('.onb [data-check=name] small').textContent`), "Pill-E");
    // Ready counts the assistant done, rather than sending the person back to the agent mode for a rename that never comes.
    await app.run(`__pill.onboarding.open('ready')`);
    await app.until(`document.querySelector('.onb-stage')?.dataset.step === 'ready'`);
    assert.ok(await app.run(`[...document.querySelectorAll('.onb .onb-st')].find((a) => a.textContent.includes('Assistant'))?.textContent.includes('done')`), "Assistant done with Pill-E kept");
    assert.equal(rows(app.hub, "workspace")[0]?.assistant_name, "Pill-E");
    await app.run(`__pill.onboarding.close()`);
    await app.until(`!document.querySelector('.onb')`, 10_000);
  } finally {
    await app.close();
  }
});

test("a workspace with work in it: the guide never opens by itself, even on a device that never closed it", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.run(`(() => { localStorage.removeItem('pill.welcome-seen'); return true; })()`);
    await app.send("Page.reload", {});
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    await sleep(2_000);
    assert.equal(await app.run(`document.querySelectorAll('.onb').length`), 0);
    assert.equal(await app.run(`localStorage.getItem('pill.welcome-seen')`), null);
    // Opened by hand, it is there all the same, at any step.
    await app.run(`__pill.go({ project: null, screen: { kind: "onboarding", step: "how", beat: 4 } })`);
    await app.until(`document.querySelector('.onb #onb-h')?.textContent.trim() === 'Roles for strengths, not job titles'`);
    assert.equal(await app.run(`location.hash`), "#/onboarding/how/4");
    // `#/assistant` is the Assistant's screen, never the guide's assistant step.
    assert.deepEqual(await app.run(`__pillRoute.parseHash('#/assistant').screen`), { kind: "assistant" });
    assert.deepEqual(await app.run(`__pillRoute.parseHash('#/onboarding/assistant').screen`), { kind: "onboarding", step: "assistant" });
    assert.equal(await app.run(`__pillRoute.hashOf({ project: null, screen: { kind: 'onboarding', step: 'how', beat: 2 } })`), "#/onboarding/how/2");
  } finally {
    await app.close();
  }
});

test("a phone: the guide's steps as lanes, its menu, and its actions under the step", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.run(`__pill.onboarding.open('assistant')`);
    await app.until(`!!document.querySelector('.onb #onb-h')`);
    assert.equal(await app.run(`getComputedStyle(document.querySelector('.onb .onb-steps')).display`), "none");
    assert.equal(await app.run(`getComputedStyle(document.querySelector('.onb .onb-prog')).display`), "flex");
    // The actions follow the step's words, before the miniature, in the flow: never over a control of the step.
    assert.equal(await app.run(`getComputedStyle(document.querySelector('.onb .onb-acts')).position`), "static");
    assert.ok(await app.run(`document.querySelector('.onb .onb-acts').getBoundingClientRect().bottom <= document.querySelector('.onb .onb-side').getBoundingClientRect().top + 1`), "the actions come before Pill's miniature");
    // Nothing wider than the screen.
    assert.ok(await app.run(`document.querySelector('.onbw').scrollWidth <= document.querySelector('.onbw').clientWidth`));
    await app.run(`document.querySelector('.onb .onb-menu-b').click()`);
    await app.until(`!!document.querySelector('.onb .onb-sheet [role=dialog]')`);
    await app.run(clickText(".onb .onb-sheet .onb-st", "Devices"));
    await app.until(`document.querySelector('.onb #onb-h')?.textContent.trim() === 'Add your phone' && !document.querySelector('.onb .onb-sheet')`);
  } finally {
    await app.close();
  }
});

test("between a phone and a desktop (640px): the Menu opens a modal sheet, Escape closes the sheet alone", async (t) => {
  const app = await openApp({ width: 640, height: 900, signal: t.signal });
  try {
    await app.run(`__pill.onboarding.open('assistant')`);
    await app.until(`!!document.querySelector('.onb #onb-h')`);
    // One narrow width for the whole guide: the step bar folds, its Menu works, the lanes are drawn once.
    assert.equal(await app.run(`getComputedStyle(document.querySelector('.onb .onb-steps')).display`), "none");
    assert.equal(await app.run(`getComputedStyle(document.querySelector('.onb .onb-menu-b')).display`), "grid");
    await app.run(`document.querySelector('.onb .onb-menu-b').click()`);
    await app.until(`!!document.querySelector('.onb .onb-sheet [role=dialog]') && !!document.activeElement?.closest('.onb-sheet-in')`, 5_000);
    // Tab from the last control comes back to the first: it never leaves the sheet.
    await app.run(`(() => { const all = [...document.querySelectorAll('.onb-sheet-in a[href], .onb-sheet-in button')]; all[all.length - 1].focus(); window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true })); return true; })()`);
    assert.equal(await app.run(`!!document.activeElement?.closest('.onb-sheet-in')`), true);
    // Every focus move from Escape on (what took it, from where in the code), and the focus at +16, +50 and +300 ms:
    // a miss names whatever took the keyboard from Menu.
    await app.run(`(() => { window.__fin = []; const name = (e) => e ? ((e.className && String(e.className)) || e.tagName || '') : null; window.__finL = (e) => __fin.push({ to: name(e.target), t: Math.round(performance.now() - __fin0), stack: String(new Error().stack).split('\\n').slice(2, 7).join(' | ') }); window.addEventListener('focusin', __finL, true); window.__fin0 = performance.now(); window.__finAt = []; for (const ms of [16, 50, 300]) setTimeout(() => __finAt.push([ms, name(document.activeElement)]), ms); return true; })()`);
    await app.run(`document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); true`);
    await app.until(`!document.querySelector('.onb .onb-sheet')`, 5_000);
    await sleep(300);
    assert.ok(await app.run(`!!document.querySelector('.onb #onb-h')`), "the guide stays open");
    const back = await app.run(`document.activeElement?.classList.contains('onb-menu-b')`);
    if (!back) {
      const seen = await app.run(`({ active: document.activeElement?.outerHTML.slice(0, 160) ?? null, at: window.__finAt, moves: (window.__fin ?? []).slice(0, 12) })`);
      assert.fail(`the keyboard back on Menu: ${JSON.stringify(seen)}`);
    }
    await app.run(`(window.removeEventListener('focusin', window.__finL, true), true)`);
  } finally {
    await app.close();
  }
});
