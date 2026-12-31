// The native action rows and drawers (thread/actionUi) on the real app and a real hub (demo/nativeActions.mjs), in a
// headless Chrome: where the hub offers the part, a folded line's chip is its entry's own hint and not one detail is
// asked of the hub to draw a turn of them; a line opened asks for its own once. A script's calls and a subagent's steps
// are drawn the same; a failed command opens to its console with one fault mark; a file read keeps the bar that opens it;
// Find opens a step to its words, in Raw where only Raw has them. Where the hub offers nothing, none of it is there.
//
//   CHROME=… node --test test/action-ui-live.test.mjs   (needs pill/target/release/pill-hub, stand_in_node, a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { NATIVE_ACTIONS_ASK, NATIVE_ACTIONS_END, NATIVE_ACTIONS_RUN } from "../demo/nativeActions.mjs";
import { openAppWithRoom as openApp, rows } from "./browser.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
/** Every detail asked of the hub from here on, by its piece's seq. */
const COUNTED = `(() => { const p = __pill.the(); const detail = p.detail.bind(p); window.__details = []; p.detail = (t, seq) => { window.__details.push(seq); return detail(t, seq); }; return true; })()`;
/** A line by its words: one of the run's own where a run is on the screen. */
const LINE = (words) => `[...document.querySelectorAll(document.querySelector('#run-steps') ? '#run-steps .al' : '.th .al')].find((l) => l.querySelector('.alh')?.textContent.includes(${J(words)}))`;

/** The showcase turn told in a thread of its own, its runs of work opened; `run`: its subagent's screen instead. */
async function opened(t, features, at = {}) {
  const app = await withHubEnv({ PILL_HUB_FEATURES: features }, () => openApp({ width: 1440, height: 900, quiet: false, listen: true, signal: t.signal, ...at }));
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
  const project = rows(app.hub, "project").find((r) => r.state !== "archived")?.id ?? null;
  const made = await app.run(`__pill.the().send("thread.create", { project: ${J(project)}, title: "Settlement release", harness: "claude-code" }).answer`);
  assert.equal(made.ok, true, J(made));
  const thread = made.output.row.id;
  await app.until(`!!__pill.the().row('thread', ${J(thread)})`);
  const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(thread)}, text: ${J(`Get trading-core ${NATIVE_ACTIONS_ASK}.`)} }).answer`);
  assert.equal(sent.ok, true, J(sent));
  await app.run(COUNTED);
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
  await app.until(`(__pill.the().thread(${J(thread)})?.pieces ?? []).some((p) => p.entry?.text === ${J(NATIVE_ACTIONS_END)})`, 60_000);
  await app.until(`document.querySelectorAll('.th article.ag .btw .wkh .fold').length >= 4`, 20_000);
  await app.run(`(() => { for (const b of document.querySelectorAll('.th article.ag .btw .wkh .fold[aria-expanded=false]')) b.click(); return true; })()`);
  await app.until(`!!${LINE("Listed pods on Kubernetes")}`, 10_000);
  return { app, project, thread };
}
const press = (app, words) => app.run(`(() => { const l = ${LINE(words)}; (l.querySelector('.alh-t') ?? l.querySelector('button.alh')).click(); return true; })()`);
const drawer = async (app, words) => {
  await press(app, words);
  await app.until(`!!${LINE(words)}?.querySelector('.na')`, 8_000);
};
const chipOf = (app, words) => app.run(`${LINE(words)}?.querySelector('.na-chip')?.textContent ?? null`);

test("a turn of folded lines asks the hub for no detail; each opens to its own view, its steps' and its script's too", async (t) => {
  const { app, project, thread } = await opened(t, "native_action_ui");
  try {
    step("folded: every chip is there, and nothing was read for it");
    await new Promise((r) => setTimeout(r, 1200));
    assert.deepEqual(await app.run("window.__details"), [], "zero detail reads");
    for (const [words, chip] of [
      ["Checked pull requests", /^trading-core14 PRs$/], ["Searched for settle(", /^6 matches$/], ["Listed Cloudflare DNS records", /^northwind\.example6 records$/], ["Sent an email", /^Maya Lindqvist$/],
      ["Posted to releases", /^#4182$/], ["Started the settlement load test", /^large sandbox$/], ["Checked the ledger", /^Exit 1$/], ["Purged the Cloudflare cache", /^northwind\.exampleExit 1$/], ["Listed issues on Linear", /^3 issues$/], ["Listed pods on Kubernetes", /^payments4 pods$/],
    ]) assert.match((await chipOf(app, words)) ?? "none", chip, words);
    for (const words of ["Sent an iMessage", "Ran the settlement tests", "Checked the balance on Stripe", "Ran the ledger tests"]) assert.equal(await chipOf(app, words), null, `${words}: nothing to say, or it failed`);
    assert.equal(await app.run(`document.querySelectorAll('.th .al.sa[data-na], .th .al.sa .na-chip').length`), 0);

    step("opened: one read, and the view in its answer's shape");
    await drawer(app, "Listed pods on Kubernetes");
    assert.equal((await app.run("window.__details")).length, 1);
    assert.deepEqual(await app.run(`[...${LINE("Listed pods on Kubernetes")}.querySelectorAll('.na-table tbody tr')].map((r) => r.cells[0].textContent)`).then((r) => r.length), 4, "a script's step is drawn as a direct call is");
    await press(app, "Listed pods on Kubernetes");
    await app.until(`!${LINE("Listed pods on Kubernetes")}.querySelector('.na')`);
    assert.match(await chipOf(app, "Listed pods on Kubernetes"), /payments4 pods/, "folded again, its hint's chip");

    step("a failed command: why, its exit, its command and the end of what it printed, one fault mark");
    await drawer(app, "Ran the ledger tests");
    const broke = await app.run(`(() => { const l = ${LINE("Ran the ledger tests")}; return { faults: l.querySelectorAll('.alc .flt, .na-err .na-g').length, reason: l.querySelector('.na-err .na-t')?.textContent ?? '', strip: l.querySelector('.na-strip').textContent, console: l.querySelector('.na-con')?.innerText ?? '' }; })()`);
    assert.equal(broke.faults, 1, "on the reason, no more on the line");
    assert.ok(broke.reason.length > 0);
    assert.match(broke.strip, /Exit 101/);
    assert.match(broke.console, /cargo test -p ledger[\s\S]*13 passed; 1 failed/);
    step("a program that ended badly, its call well: its exit and what it said, with no fault mark; in Raw as it printed it");
    await drawer(app, "Purged the Cloudflare cache");
    const purged = `(() => { const l = ${LINE("Purged the Cloudflare cache")}; return [l.querySelectorAll('.flt, .na-err').length, l.querySelector('.na-strip').textContent.includes('Exit 1'), [...l.querySelectorAll('.na-sec .na-pre')].map((e) => e.textContent.trim())]; })()`;
    assert.deepEqual(await app.run(purged), [0, true, ["Error 10000: Authentication error. The token has no Cache Purge permission on this zone."]]);
    await app.run(`${LINE("Purged the Cloudflare cache")}.querySelector('.na-raw').click()`);
    await app.until(`!!${LINE("Purged the Cloudflare cache")}.querySelector('.na[data-raw]')`, 5_000);
    const [, , raw] = await app.run(purged);
    assert.deepEqual([raw.length, raw[0], raw[1]], [3, "cf cache purge --zone northwind.example --everything", "Error 10000: Authentication error. The token has no Cache Purge permission on this zone."]);
    assert.match(raw[2], /"exit_code": 1/);
    step("a failed call of an integration's: why, and nothing else");
    await drawer(app, "Checked the balance on Stripe");
    assert.deepEqual(await app.run(`(() => { const l = ${LINE("Checked the balance on Stripe")}; return [l.querySelectorAll('.alc .flt, .na-err .na-g').length, l.querySelectorAll('.na-sec').length, !!l.querySelector('.na-raw')]; })()`), [1, 0, true]);

    step("a file read keeps the bar that opens it");
    await app.run(`(() => { const l = [...document.querySelectorAll('.th .al')].find((l) => l.querySelector('.alh')?.textContent.startsWith('Read')); l.querySelector('.alh-t').click(); return true; })()`);
    await app.until(`[...document.querySelectorAll('.th .na .ald-file .ald-fp')].some((e) => e.textContent.endsWith('crates/settlement/src/rounding.rs'))`, 8_000);

    step("the subagent's run: the same lines and drawers, from the one read its screen makes");
    await app.run(`(() => { window.__details = []; __pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)}, run: ${J(NATIVE_ACTIONS_RUN)} } }); return true; })()`);
    await app.until(`!!document.querySelector('#th-run-title') && [...document.querySelectorAll('button.fold.wk')].some((b) => !b.closest('[data-work]'))`, 10_000);
    await app.run(`(() => { [...document.querySelectorAll('button.fold.wk[aria-expanded=false]')].find((b) => !b.closest('[data-work]'))?.click(); return true; })()`);
    await app.until(`document.querySelectorAll('#run-steps .al[data-na]').length === 5`, 10_000).catch(async (e) => {
      throw new Error(`${e.message}: ${J(await app.run(`({ steps: document.querySelector('#run-steps')?.innerText ?? null, folds: [...document.querySelectorAll('button.fold.wk')].map((b) => [b.textContent, b.getAttribute('aria-expanded'), !!b.closest('[data-work]')]) })`))}`);
    });
    assert.deepEqual(await app.run(`[...document.querySelectorAll('#run-steps .al[data-na]')].map((l) => l.querySelector('.na-chip')?.firstElementChild && l.querySelector('.na-chip').innerText.replace(/\\s+/g, ' ').trim())`), ["2 matches", "payments 4 pods", null, "+2 −1 2 added, 1 removed", null], "a change's lines in words too, for who hears them");
    await drawer(app, "Listed pods on Kubernetes");
    await drawer(app, "Ran ledger tests");
    assert.equal(await app.run(`${LINE("Ran ledger tests")}.querySelectorAll('.alc .flt, .na-err .na-g').length`), 1);
    assert.match(await app.run(`${LINE("Ran ledger tests")}.querySelector('.na-con').innerText`), /13 passed; 1 failed/);
    assert.equal(await app.run("window.__details.length"), 1);

    step("Find: a step folded again opens for words in it, to Raw where only Raw has them, and folds as they go");
    await press(app, "Listed pods on Kubernetes");
    await press(app, "Ran ledger tests");
    await app.run(`(() => { const b = document.querySelector('.tf-open'); if (b) b.click(); else for (const k of ['ctrlKey', 'metaKey']) if (!document.querySelector('.tf-bar')) document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'f', code: 'KeyF', [k]: true, bubbles: true, cancelable: true })); return true; })()`);
    await app.until(`!!document.querySelector('.tf-bar input')`, 5_000);
    const find = (q) => app.run(`(() => { const i = document.querySelector('.tf-bar input'); i.focus(); i.value = ${J(q)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await find("reconcile-28911840");
    await app.until(`!!${LINE("Listed pods on Kubernetes")}.querySelector('.na-table') && !${LINE("Listed pods on Kubernetes")}.querySelector('.na[data-raw]')`, 5_000);
    await find("--namespace");
    await app.until(`!!${LINE("Listed pods on Kubernetes")}.querySelector('.na[data-raw] .na-pre')?.textContent.includes('--namespace')`, 5_000);
    await find("nowhere at all");
    await app.until(`!${LINE("Listed pods on Kubernetes")}.querySelector('.na')`, 5_000);
  } finally {
    await app.close();
  }
});

test("a hub that does not offer it: the lines and drawers there were, no chip, and nothing read", async (t) => {
  const { app } = await opened(t, "-native_action_ui");
  try {
    await new Promise((r) => setTimeout(r, 800));
    assert.equal(await app.run(`document.querySelectorAll('[data-na], .na-chip, .na').length`), 0);
    assert.deepEqual(await app.run("window.__details"), []);
    await press(app, "Checked pull requests");
    await app.until(`!!${LINE("Checked pull requests")}.querySelector('.ald .ald-o')`, 8_000);
    assert.equal(await app.run(`document.querySelectorAll('.na').length`), 0);
  } finally {
    await app.close();
  }
});
