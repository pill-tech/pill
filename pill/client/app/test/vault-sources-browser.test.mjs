// Password manager sources in a real headless Chrome (VS-3 Step 4B): the vault lab (test/vault-lab.mjs: the real
// Settings > Vault under the app's stylesheets, the hub stood in, every command it is sent kept) pressed and typed in as
// a member would. Pinned here, what neither the source guards nor the contact sheet can see:
// - Connect a password manager: a manager pressed goes on and the focus goes with it, never lost to the page; it goes no
//   further without its token; a website typed and never Added is kept as the field is left; a token and two presses are
//   enough; no Mac paired leads to pairing one; Keeper takes a folder's UID, not its name;
//   another manager starts with an empty credential;
// - Reset to source default sends `clear: true` (VS-1R2) and shows the source's default at once; a change made right
//   after it never carries `clear`; a project is allowed from the menu and asks again in one press;
// - a conflict's press sends the version it stands under; an Apple login, pull only, offers no Edit; an edit changes the
//   password and sends the rest as it was, its code never named;
// - a page opened before its line is up fills by itself once it is; only a refusal is said;
// - the ledger's columns run straight, under the page's title, from tab to tab; a phone's tabs stand on one line;
// - with the hub's answer late, as a real one's is (`delay=`): a sheet that saved is gone; one closed meanwhile stays
//   closed, and its answer touches nothing in the next; two changes made at once both stand; with the line down nothing
//   typed is sent, then or later;
// - a change goes out in its turn though its page is left, and never carries one the hub refused; a Disconnect, Delete or
//   Connect answered after its dialog or its page is gone is said, and takes the person nowhere;
// - a mass removal the hub holds is said, and syncs only once the owner has read what goes;
// - a card a project may always use stands on that project's Cards with "Available to projects" off, is set back and put right
//   there with its limit, and goes, the heading with the last of them, once the page is left; never on another project's;
//   a change of it the hub refuses is taken back on its row, with why;
// - a card's limit is one pill on its choice's two edges at every width, under a finger and a mouse, its amount never cut;
// - with password manager sync off on the hub, none of its commands can be reached, and the vault is as it was;
// - Apple Passwords is offered nowhere, though a machine still says it is ready; a source of it kept from before opens and
//   is disconnected as any other, and its logins still read;
// - several deleted at once: Cancel, the page left and the line down each stop it where it is, and say how far it got; what is
//   folded away, on another tab or synced since is never among them; the bar says whose grant and of how many at every width;
// - an item is called not found only by a read that was one; one replaced keeps its name, its label, a code its issuer;
// - a kept value that no longer reads says what to do about it where it was to be changed; Add over a name kept already says
//   what goes and what stays of it;
// - an ask lets go of an item picked and no longer offered, and says the vault is locked as the hub says it;
// - a login whose sync the hub could not read says so, offers no Edit, and Delete only where no source of it is known;
//   deleted with others, the question says which of them may come back; its source counts it and lists it, by one rule;
// - Dashlane is offered, and found by a search of Settings, only where the hub says it syncs it.
//
//   CHROME=/path/to/chrome node --test test/vault-sources-browser.test.mjs

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { HOVER_FLAGS, freePort, evalInSession, throwDescribed, exceptionSaid } from "./browser.mjs";
import { vaultLabServer } from "./vault-lab.mjs";

const chrome = process.env.CHROME;
if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let server;
let base;
let proc;
let profile;
let send;
/** What the page being drawn threw, or asked for and did not get. */
const wrong = [];
const thrown = new Map();

// `send` is the page's session's own.
const run = (expression) => evalInSession(send, undefined, expression).catch(throwDescribed);
/** What `expression` says once it is true-ish, or as it stands after 5 s. */
const until = async (expression, ms = 5000) => {
  const t0 = Date.now();
  for (;;) {
    const v = await run(expression).catch(() => null);
    if (v || Date.now() - t0 > ms) return v;
    await sleep(40);
  }
};
async function open(query, width = 1440, height = 900) {
  await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
  // The page is hundreds of modules as Vite serves them, and the browser may refuse some while the last page's are still
  // let go of (ERR_INSUFFICIENT_RESOURCES): that page never draws, so it is asked for again. Any other failure stands.
  for (let again = 0; ; again++) {
    wrong.length = 0;
    await send("Page.navigate", { url: `${base}?${new URLSearchParams({ surface: "vault", mode: "ink", ...query })}` });
    const refused = () => wrong.some((w) => w.text.includes("ERR_INSUFFICIENT_RESOURCES"));
    const t0 = Date.now();
    while (Date.now() - t0 < 45_000 && !refused()) if (await until("!!window.__vaultLab", 250)) return;
    if (!refused() || again === 3) break;
    await send("Page.navigate", { url: "about:blank" });
    await sleep(500 * (again + 1));
  }
  // Why it did not: what the page got to, and whether it still answers at all (a page stuck in a loop does not).
  const why = await Promise.race([run(`JSON.stringify({ ready: document.readyState, asked: performance.getEntriesByType("resource").length, last: performance.getEntriesByType("resource").slice(-3).map((r) => r.name.split("/").slice(-2).join("/") + " " + Math.round(r.startTime)), now: Math.round(performance.now()), root: document.querySelector("#root")?.childElementCount, text: document.body?.innerText.slice(0, 160) })`).catch((e) => String(e)), sleep(5000).then(() => "the page does not answer")]);
  assert.fail(`the lab did not draw ${J(query)} at ${width}: ${why}; ${wrong.slice(0, 6).map((w) => w.text.replace(/\s*\n\s*/g, " ").slice(0, 1500)).join(" | ") || "no error said"}`);
}
/** A press where the mouse would make it: the field left first, then the press. */
async function click(sel) {
  const [x, y] = await run(`(() => { const e = document.querySelector(${J(sel)}); e.scrollIntoView({ block: "center" }); const b = e.getBoundingClientRect(); return [b.x + b.width / 2, b.y + b.height / 2]; })()`);
  for (const type of ["mousePressed", "mouseReleased"]) await send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
  await sleep(80);
}
const type = async (text) => {
  await send("Input.insertText", { text });
  await sleep(60);
};
const enter = async () => {
  for (const type of ["keyDown", "keyUp"]) await send("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, ...(type === "keyDown" ? { text: "\r" } : {}) });
  await sleep(80);
};
const key = async (k, more = {}) => {
  for (const type of ["keyDown", "keyUp"]) await send("Input.dispatchKeyEvent", { type, key: k, code: k, windowsVirtualKeyCode: { Backspace: 8, Escape: 27, ArrowLeft: 37, ArrowRight: 39 }[k], ...(type === "keyDown" ? more : {}) });
  await sleep(60);
};
const has = (sel) => run(`!!document.querySelector(${J(sel)})`);
const gone = (sel) => until(`!document.querySelector(${J(sel)})`);
const toastSays = (words) => until(`[...document.querySelectorAll(".u-toast, [class*=toast]")].some((t) => t.textContent.includes(${J(words)}))`);
const toastSaysNow = (words) => run(`[...document.querySelectorAll(".u-toast, [class*=toast]")].some((t) => t.textContent.includes(${J(words)}))`);
const world = (change) => run(`void globalThis.__vaultSet(${J(change)})`);
const middlesDown = (sel) => run(`[...new Set([...document.querySelectorAll(${J(sel)})].filter((e) => e.getClientRects().length).map((e) => { const r = e.getBoundingClientRect(); return Math.round((r.top + r.height / 2) * 2) / 2; }))]`);
const pressWords = (within, words) => run(`(() => { const b = [...document.querySelectorAll(${J(`${within} button`)})].find((x) => x.textContent.trim() === ${J(words)}); b?.click(); return !!b; })()`);
const sent = async (name) => JSON.parse(await run(`JSON.stringify(globalThis.__vault.sent.filter(([c]) => c === ${J(name)}).map(([, a]) => a))`));
const step = (n) => until(`document.querySelector(".vt-wz-b")?.dataset.step === ${J(String(n))}`);
const words = (sel) => run(`document.querySelector(${J(sel)})?.textContent.trim() ?? ""`);

before(async () => {
  const port = await freePort();
  server = await vaultLabServer({ port });
  await server.listen();
  base = `http://127.0.0.1:${port}/test/fixtures/vault-lab/index.html`;
  profile = await mkdtemp(join(tmpdir(), "pill-vault-sources-"));
  proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--disable-dev-shm-usage", ...HOVER_FLAGS, ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const url = await new Promise((resolve, reject) => {
    let text = "";
    proc.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) resolve(m[1]);
    });
    proc.on("exit", (c) => reject(new Error(`the browser stopped (${c})`)));
  });
  const ws = new WebSocket(url);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    exceptionSaid(wrong, thrown, m);
    if (m.method === "Log.entryAdded" && m.params.entry.level === "error") wrong.push({ level: "error", text: `${m.params.entry.text} ${m.params.entry.url ?? ""}`.slice(0, 300) });
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
  };
  const raw = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      const id = ++n;
      waiting.set(id, { resolve, reject });
      ws.send(J({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  const { targetId } = await raw("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await raw("Target.attachToTarget", { targetId, flatten: true });
  send = (method, params) => raw(method, params, sessionId);
  await send("Page.enable");
  await send("Runtime.enable");
  await send("Log.enable");
  // A server just started finds its packages as the first page asks for them, so that page may hold two copies of one and
  // stop ("Cannot read properties of undefined"). It is drawn once for nobody.
  await send("Page.navigate", { url: `${base}?surface=vault&mode=ink` });
  await until("!!window.__vaultLab", 60_000);
  await sleep(1000);
});
after(async () => {
  proc?.kill();
  await server?.close();
  if (profile) await rm(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }).catch(() => {});
});

test("Connect from the keyboard: a manager goes on, its focus with it; nothing goes on without its token", async () => {
  await open({ wizard: "1" });
  assert.ok(await until(`document.activeElement?.matches('.vt-pv-b[data-provider="onepassword"]')`), "the picker opens on its first manager");
  await enter();
  assert.ok(await step(2), "Enter goes on");
  assert.ok(await until(`document.activeElement?.matches(".vt-wz-b")`), "the focus is in the new step");
  await click(".vt-wz-next");
  assert.equal(await words("#vt-wz-token-h"), "Required");
  assert.ok(await step(2), "and it stays");
  await click(".vt-wz-sealed textarea");
  await type(["ops", "sample"].join("_"));
  await click(".vt-wz-next");
  assert.ok(await step(3));
  await run(`document.querySelector('.vt-fold[data-fold="limit"]').open = true, true`);
  await click("#vt-wz-d-in");
  await type("https://www.GitHub.com/login");
  await click(".vt-wz-go");
  assert.ok(await until(`globalThis.__vault.went.length > 0`));
  const [add] = await sent("vault.source_add");
  assert.deepEqual(add.scope, { allow_domains: ["www.github.com"] }, "what was typed is kept as the field is left");
  assert.equal(add.direction, "pull_only");
  assert.equal(add.default_policy, "ask_each_time");
  assert.match(await run("JSON.stringify(globalThis.__vault.went)"), /"sources","vs_new01"/);
});

test("a pasted token and two presses connect a manager: every preference is chosen already", async () => {
  await open({ wizard: "1", provider: "onepassword", step: "2", fill: "1" });
  await click(".vt-wz-next");
  assert.ok(await step(3));
  await click(".vt-wz-go");
  assert.ok(await until(`globalThis.__vault.went.length > 0`));
  const [add] = await sent("vault.source_add");
  assert.deepEqual([add.label, add.direction, add.schedule.every, add.mode, add.default_policy], ["1Password", "pull_only", "daily", "mirror", "ask_each_time"]);
});

test("with no Mac paired, a way that needs one says so and leads to where one is paired", async () => {
  await open({ wizard: "1", provider: "dashlane", way: "dashlane_touch", step: "2", nomac: "1" });
  assert.match(await words('[data-vault="no-machine"]'), /No Mac paired yet/);
  assert.ok(await pressWords('[data-vault="no-machine"]', "Pair a Mac"));
  assert.match(await run("JSON.stringify(globalThis.__vault.went)"), /"places"/);
});

test("Keeper takes a folder's UID, never its name; another manager starts with nothing of the last one's", async () => {
  await open({ wizard: "1", provider: "keeper", step: "3", fill: "1", limit: "1" });
  assert.ok(await step(3));
  await click("#vt-wz-v-in");
  await type("Work stuff");
  await enter();
  assert.equal(await words("#vt-wz-v-h"), "Use the folder's UID, not its name");
  await click(".vt-wz-back");
  assert.ok(await step(2));
  await click(".vt-wz-back");
  assert.ok(await step(1));
  await click('.vt-pv-b[data-provider="onepassword"]');
  assert.ok(await step(2));
  assert.equal(await run(`document.querySelector(".vt-wz-sealed textarea").value`), "", "its credential field is empty");
});

const ACCESS = 'section[data-vault="access"]';
const GRANT = `${ACCESS} [data-grant="assistant"] [aria-checked="true"]`;
test("Reset to source default lets the login's own policy go, and the change after it is only that change", async () => {
  await open({ path: "apw/stripe-0", own: "1", unset: "1" });
  assert.ok(await pressWords(".u-confirm", "Reset"));
  assert.ok(await until(`document.querySelector('${GRANT}')?.textContent.trim() === "Always allow"`), "the source's own grant stands at once");
  const [cleared] = await sent("secret.set_policy");
  assert.equal(cleared.clear, true);
  assert.equal(cleared.secret, "apw/stripe-0");
  assert.ok(await pressWords(`${ACCESS} [data-grant="assistant"]`, "Ask each time"));
  await until(`globalThis.__vault.sent.filter(([c]) => c === "secret.set_policy").length === 2`);
  const next = (await sent("secret.set_policy"))[1];
  assert.ok(!("clear" in next), "never sent to let go again");
  assert.equal(next.assistant.mode, "ask_each_time");
});

test("a project is allowed from the menu, listed, asks again in one press, and stays to be allowed again", async () => {
  await open({ path: "GITHUB_LOGIN" });
  assert.equal(await run(`document.querySelectorAll('${ACCESS} [data-project]').length`), 0, "none is listed while all ask");
  await click(".vt-allow");
  await until(`document.querySelector(".u-menu-i")`);
  await click(".u-menu-i");
  await until(`document.querySelector('${ACCESS} [data-project]')`);
  const [first] = await sent("secret.set_policy");
  assert.deepEqual(Object.values(first.projects).map((g) => g.mode), ["blanket"]);
  assert.ok(await pressWords(`${ACCESS} [data-project]`, "Ask each time"));
  await until(`globalThis.__vault.sent.filter(([c]) => c === "secret.set_policy").length === 2`);
  assert.deepEqual(Object.values((await sent("secret.set_policy"))[1].projects).map((g) => g.mode), ["ask_each_time"]);
  await sleep(100);
  assert.equal(await run(`document.querySelectorAll('${ACCESS} [data-project]').length`), 1, "its row stands till the page is left");
});

test("each version's press keeps that version; a pull-only Apple login offers no Edit", async () => {
  await open({ src: "vs_kpx01", resolve: "1" });
  assert.ok(await pressWords(".vt-cf-side", "Push Pill version"));
  assert.deepEqual(await sent("vault.conflict_resolve"), [{ name: "kpx/bank-portal", resolution: "push_local" }]);
  await open({ src: "vs_kpx01", resolve: "1", gone: "1" });
  assert.ok(await pressWords(".vt-cf-side", "Remove from Pill"));
  assert.deepEqual(await sent("vault.conflict_resolve"), [{ name: "kpx/bank-portal", resolution: "keep_upstream" }]);
  await open({ path: "1p/github", resolve: "1" });
  assert.ok(!(await pressWords(".vt-cf-side", "Push Pill version")), "1Password takes no edit: none is offered");

  await open({ path: "apw/stripe-0", edit: "1" });
  assert.ok(await until(`!!document.querySelector('[data-vault="facts"]')`), "its page is drawn");
  assert.ok(!(await has(".vt-edit-b")) && !(await has(".vt-edit")), "a change made here would go nowhere");
});

test("a page opened before its line is up says nothing wrong, and fills the moment the line opens", async () => {
  await open({ offline: "1" });
  assert.equal(await run(`document.querySelector('[data-vault="fault"]')`), null, "never `Couldn't read`");
  assert.equal(await run(`document.querySelectorAll(".vt-r").length`), 0);
  await run("void globalThis.__vaultLine()");
  assert.ok(await until(`document.querySelectorAll(".vt-r").length === 60`), "as much of it as is looked at, with no press");
  // A refusal is another matter: said, with a way to try again.
  await open({ fault: "1" });
  assert.match(await words('[data-vault="fault"]'), /Couldn't read your vault/);
});

test("the strip leads to the fix: one source its own, several to Sources; one source's entries let go in a press", async () => {
  await open({ need: "one" });
  assert.match(await words('[data-vault="attention"]'), /Family Vaultwarden/);
  await click(".vt-strip-b");
  assert.ok(await until(`document.querySelector(".vt-cred [data-way]")`), "a sign-in refused opens its credential, where it stands");
  await open({});
  assert.match(await words('[data-vault="attention"]'), /3 sources/);
  await click(".vt-strip-b");
  assert.ok(await until(`document.querySelector('.vt-tab[data-tab="sources"]').getAttribute("aria-selected") === "true"`));
  await open({ source: "vs_pp01" });
  assert.equal(await run(`document.querySelectorAll(".vt-r").length`), 6);
  await click(".vt-filter-d");
  await until(`document.querySelector(".u-menu-i")`);
  await click(".u-menu-i");
  await sleep(200);
  assert.equal(await run(`document.querySelectorAll(".vt-r").length >= 60`), true);
});

const lefts = (sel) => run(`[...new Set([...document.querySelectorAll(${J(sel)})].filter((e) => e.getClientRects().length).map((e) => Math.round(e.getBoundingClientRect().left)))]`);
const middles = (sel) => run(`[...new Set([...document.querySelectorAll(${J(sel)})].filter((e) => e.getClientRects().length).map((e) => { const r = e.getBoundingClientRect(); return Math.round(r.left + r.width / 2); }))]`);
const right = (sel) => run(`(() => { const r = [...document.querySelectorAll(${J(sel)})].filter((e) => e.getClientRects().length).at(-1)?.getBoundingClientRect(); return r ? Math.round(r.right) : null; })()`);
test("two edges run down the table, group to group and tab to tab; the tools keep one line and end where it does", async () => {
  // A desktop, an iPad on its side, one held upright: with nothing open, then with an entry beside it.
  for (const width of [1440, 1194, 834]) for (const path of ["", "TRAVEL_CARD"]) {
    if (path && width === 834) continue;
    await open(path ? { path } : {}, width, 900);
    const at = `${width}${path ? ", one open" : ""}`;
    const edges = async () => {
      const col = {};
      for (const c of ["acc", "key", "alw", "src"]) col[c] = await lefts(`.vt-table .vt-c-${c}`);
      for (const [c, xs] of Object.entries(col)) assert.ok(xs.length <= 1, `${at}: ${c} is one line down the page: ${xs}`);
      const outer = await lefts("#us-t, .vt-search, .vt-tabs, .vt-table, .vt-r");
      assert.equal(outer.length, 1, `${at}: the title, the search, the tabs and the rows start on one edge: ${outer}`);
      const inner = await lefts(".vt-h .vt-c-name, .vt-g-n, .vt-r-b > .vt-mk");
      assert.equal(inner.length, 1, `${at}: Name, a group's name and every mark start on one edge: ${inner}`);
      const checks = await middles(".vt-ck-b, .vt-g-b > .u-ic");
      assert.equal(checks.length, 1, `${at}: Select all, every check and every chevron stand on one middle: ${checks}`);
      const ends = [await right(".vt-add-b"), await right(".vt-tools > *, .vt-view"), await right(".vt-r")];
      assert.equal(new Set(ends).size, 1, `${at}: Add, the tools and the rows end on one edge: ${ends}`);
      // Access and Source say one of a few things: their columns are as wide as the longest of them.
      const cut = await run(`[...document.querySelectorAll(".vt-c-alw, .vt-who-t, .vt-src-t")].filter((e) => e.getClientRects().length && e.scrollWidth > e.clientWidth + 1).map((e) => e.textContent)`);
      assert.deepEqual(cut, [], `${at}: who may use one, and where it came from, are never cut short`);
      const lines = await run(`new Set([...document.querySelectorAll(".vt-tab, .vt-tool")].filter((e) => e.getClientRects().length).map((e) => { const r = e.getBoundingClientRect(); return Math.round(r.top + r.height / 2); })).size`);
      assert.equal(lines, 1, `${at}: one line of tools`);
      return [inner, col];
    };
    const all = await edges();
    await click('.vt-tab[data-tab="passwords"]');
    assert.deepEqual(await edges(), all, `${at}: nothing shifts from one tab to the next`);
  }
});

test("an entry opens beside the table, the next is a press away, and Close leaves the list where it was", async () => {
  await open({});
  const names = await run(`[...document.querySelectorAll(".vt-r")].slice(0, 3).map((r) => r.dataset.secret)`);
  await click(`[data-secret=${J(names[0])}] .vt-r-b`);
  assert.deepEqual((await wentTo()).at(-1).slice(0, 2), ["vault", [names[0]]]);
  await open({ path: names[1] });
  assert.ok(await has(".vt-ins .vt-detail") && (await has(".vt-table")), "both are there");
  assert.equal(await run(`document.querySelector('.vt-r[aria-current="true"]')?.dataset.secret`), names[1]);
  // Its name, what it is and every press of its head stand on one middle, its mark first.
  const mids = await middlesDown(".vt-head > *");
  assert.equal(mids.length, 1, `the head is one line: ${mids}`);
  await click('.vt-ins [aria-label="Next item"]');
  assert.deepEqual((await wentTo()).at(-1)[1], [names[2]]);
  await open({ path: "TRAVEL_CARD" });
  for (const [sel, what] of [[".vt-head > .vt-mk, .vt-facts dt, .vt-ins .us-sec-h > h2, .vt-set-r .vt-set-n", "names"], [".vt-fact-v", "values"], [".vt-fact-e > .u-btn", "presses"], [".vt-seg, .vt-cap-in", "a grant's controls"], [".vt-cap-n", "what is under a grant"]]) {
    const xs = await lefts(`.vt-ins :is(${sel})`);
    assert.equal(xs.length, 1, `the panel's ${what} start on one edge: ${xs}`);
  }
  const heights = await run(`[...new Set([...document.querySelectorAll(".vt-ins .vt-seg, .vt-ins .vt-cap-in > *")].map((e) => Math.round(e.getBoundingClientRect().height)))]`);
  assert.equal(heights.length, 1, `a limit's amount and currency are as tall as the choice over them: ${heights}`);
  await click(".vt-ins .vt-shut");
  assert.deepEqual((await wentTo()).at(-1)[1], []);
});

test("several at once: a check takes one, the one over them all of them; their grant is changed in one press", async () => {
  await open({ q: "" });
  await click(".vt-h .vt-ck");
  const all = Number(await run(`document.querySelector(".vt-tab-n").textContent`));
  assert.equal(await words(".vt-bulk-n"), `${all} selected`, "all of them, drawn or not");
  await click(".vt-h .vt-ck");
  assert.ok(await gone(".vt-bulk"));
  // The cards stand last: looked at to the end, the list draws itself on, 60 rows at a time to over 500 (2.5 s on a fast
  // machine, over 5 on a slow one).
  assert.ok(await until(`(() => { const p = document.querySelector(".vt-root"); p.scrollTop = p.scrollHeight; return !!document.querySelector('[data-secret="TRAVEL_CARD"]'); })()`, 30_000), `drawn to its end: ${await run(`document.querySelectorAll(".vt-r").length`)} rows`);
  await click('[data-secret="TRAVEL_CARD"] .vt-ck');
  await click('[data-secret="GITHUB_LOGIN"] .vt-ck');
  assert.equal(await words(".vt-bulk-n"), "2 selected");
  assert.equal(await run(`getComputedStyle(document.querySelector(".vt-r:not([data-on]) .vt-ck-b")).opacity`), "1", "while any is taken, every row shows it can be");
  assert.equal(await run(`document.querySelector(".vt-h .vt-ck input").indeterminate`), true, "part of them");
  assert.ok(await pressWords(".vt-bulk", "Ask each time"));
  await until(`globalThis.__vault.sent.filter(([c]) => c === "secret.set_policy").length === 2`);
  const grants = await sent("secret.set_policy");
  assert.deepEqual(grants.map((g) => [g.secret, g.assistant.mode]).sort(), [["GITHUB_LOGIN", "ask_each_time"], ["TRAVEL_CARD", "ask_each_time"]]);
  assert.ok(Object.keys(grants.find((g) => g.secret === "TRAVEL_CARD").projects).length, "its projects' grants stand as they were");
  assert.ok(await gone(".vt-bulk"), "done, let go of");
});

const says = (sel, text) => until(`(document.querySelector(${J(sel)})?.textContent ?? "").replace(/\\s+/g, " ").trim() === ${J(text)}`);
/** The items picked now, as their rows say it. */
const pickedNow = async () => (await run(`[...document.querySelectorAll(".vt-r[data-on]")].map((r) => r.dataset.secret)`)).sort();
const pickRows = async (...names) => {
  for (const n of names) assert.ok(await run(`(() => { const c = document.querySelector('[data-secret=${J(n)}] .vt-ck input'); c?.click(); return !!c; })()`), n);
  await until(`document.querySelectorAll(".vt-r[data-on]").length >= ${names.length}`);
};
const fold = (name) => run(`(() => { const b = [...document.querySelectorAll(".vt-g-b")].find((x) => x.querySelector(".vt-g-n").textContent === ${J(name)}); b?.click(); return !!b; })()`);
const deleted = async () => (await sent("secret.delete")).map((a) => a.name);
/** Delete pressed on the bar, and again in its question. */
const deletePicked = async (title) => {
  assert.ok(await pressWords(".vt-bulk", "Delete"));
  assert.ok(await says(".u-confirm h2", title), `${title}: ${await words(".u-confirm h2")}`);
  assert.ok(await pressWords(".u-confirm", "Delete"));
};
// Six of the owner's own: one login, three keys, two cards.
const OWN = { nosources: "1" };

test("several deleted at once: each goes out once, in turn, and they are let go of", async () => {
  await open({ ...OWN, delay: "60" });
  await pickRows("GITHUB_LOGIN", "TRAVEL_CARD");
  await deletePicked("Delete 2 items?");
  assert.ok(await toastSays("2 deleted"));
  assert.deepEqual(await deleted(), ["GITHUB_LOGIN", "TRAVEL_CARD"]);
  assert.ok((await gone(".u-confirm")) && (await gone(".vt-bulk")));
  assert.ok(!(await has('[data-secret="GITHUB_LOGIN"]')) && !(await has('[data-secret="TRAVEL_CARD"]')), "and out of the list");
  // Pressed twice in one moment, it still goes out once.
  await open({ ...OWN, delay: "200" });
  await pickRows("GITHUB_LOGIN");
  assert.ok(await pressWords(".vt-bulk", "Delete"));
  await until(`document.querySelector(".u-confirm .u-btn.danger")`);
  await run(`(() => { const b = document.querySelector(".u-confirm .u-btn.danger"); b.click(); b.click(); return true; })()`);
  assert.ok(await toastSays("1 deleted"));
  assert.deepEqual(await deleted(), ["GITHUB_LOGIN"]);
});

test("several at once, one refused: those done are let go of, the one that was not stays picked", async () => {
  await open(OWN);
  await run(`(globalThis.__vault.refuse["secret.delete"] = (a) => (a.name === "TRAVEL_CARD" ? "Not now" : ""), true)`);
  await pickRows("GITHUB_LOGIN", "STRIPE_SECRET_KEY", "TRAVEL_CARD");
  await deletePicked("Delete 3 items?");
  assert.ok(await toastSays("2 of 3 deleted"));
  assert.ok(await says(".vt-bulk-n", "1 selected"));
  assert.deepEqual(await pickedNow(), ["TRAVEL_CARD"]);
  // Their grants the same way.
  await open(OWN);
  await run(`(globalThis.__vault.refuse["secret.set_policy"] = (a) => (a.secret === "OPS_AMEX" ? "Not now" : ""), true)`);
  await pickRows("GITHUB_LOGIN", "OPS_AMEX", "TRAVEL_CARD");
  assert.ok(await pressWords(".vt-bulk", "Always allow"));
  assert.ok(await toastSays("2 of 3 set to Always allow"));
  assert.ok(await says(".vt-bulk-n", "1 selected"));
  assert.deepEqual(await pickedNow(), ["OPS_AMEX"]);
});

test("Cancel stops a delete of several: no other goes out, and it says how many did", async () => {
  await open({ ...OWN, delay: "500" });
  await click(".vt-h .vt-ck");
  assert.ok(await says(".vt-bulk-n", "6 selected"));
  await deletePicked("Delete 6 items?");
  assert.ok(await until(`globalThis.__vault.sent.filter(([c]) => c === "secret.delete").length === 2`));
  assert.equal(await words(".u-confirm h2"), "Delete 6 items?", "it says what was asked for till it is done");
  assert.ok(await pressWords(".u-confirm", "Cancel"));
  assert.ok(await gone(".u-confirm"), "closed at once");
  assert.ok(await toastSays("2 of 6 deleted, cancelled"));
  await sleep(1300);
  assert.equal((await deleted()).length, 2, "not one after it");
  assert.equal((await pickedNow()).length, 4, "the rest stay picked");
});

test("a delete of several stops as its page is left, and as the line drops, and is not taken up again", async () => {
  await open({ delay: "500" });
  await run(`(() => { document.querySelector('.vt-tab[data-tab="cards"]').click(); return true; })()`);
  await until(`document.querySelectorAll(".vt-r").length === 2`);
  await click(".vt-h .vt-ck");
  await deletePicked("Delete 2 items?");
  await until(`globalThis.__vault.sent.some(([c]) => c === "secret.delete")`);
  await leave("sources", "vs_1p01");
  assert.ok(await toastSays("1 of 2 deleted, stopped"), "said where the person is");
  await sleep(800);
  assert.equal((await deleted()).length, 1);
  assert.deepEqual(await wentTo(), [], "and it takes them nowhere");

  await open({ ...OWN, delay: "500" });
  await click(".vt-h .vt-ck");
  await deletePicked("Delete 6 items?");
  await until(`globalThis.__vault.sent.some(([c]) => c === "secret.delete")`);
  await world({ line: "offline" });
  await sleep(100);
  await world({ line: "open" });
  assert.ok(await toastSays("1 of 6 deleted, connection lost"));
  await sleep(800);
  assert.equal((await deleted()).length, 1, "back up, it does not go on by itself");
});

test("what is out of sight is never picked with the rest: a folded group, another tab, a search", async () => {
  await open(OWN);
  assert.ok(await fold("Cards"));
  await click(".vt-h .vt-ck");
  assert.ok(await says(".vt-bulk-n", "4 selected"), "the two cards are folded away");
  await deletePicked("Delete 4 items?");
  assert.ok(await toastSays("4 deleted"));
  assert.deepEqual((await deleted()).filter((n) => /CARD|AMEX/.test(n)), []);
  assert.equal(await run(`document.querySelector(".vt-h .vt-ck input").checked`), false, "all there is folded: nothing is all of it");
  assert.ok(await fold("Cards"));
  assert.deepEqual([await until(`document.querySelectorAll(".vt-r").length`), await pickedNow()], [2, []], "both are there, neither picked");
  // Folded with one picked in it: let go of, for good.
  await pickRows("TRAVEL_CARD");
  assert.ok(await fold("Cards"));
  assert.ok(await gone(".vt-bulk"));
  assert.ok(await fold("Cards"));
  assert.deepEqual(await pickedNow(), []);

  await open(OWN);
  await pickRows("GITHUB_LOGIN", "TRAVEL_CARD");
  await click('.vt-tab[data-tab="cards"]');
  assert.ok(await says(".vt-bulk-n", "1 selected"));
  await click('.vt-tab[data-tab="all"]');
  assert.deepEqual(await pickedNow(), ["TRAVEL_CARD"], "back on All, the login does not come back picked");
  await click("#vt-q");
  await type("github");
  assert.ok(await gone(".vt-bulk"));
  await run(`document.querySelector("#vt-q").select()`);
  await key("Backspace");
  await until(`document.querySelectorAll(".vt-r").length === 6`);
  assert.deepEqual(await pickedNow(), []);

  // Sources has no list at all: what was picked is let go of there too.
  await pickRows("GITHUB_LOGIN", "TRAVEL_CARD");
  await click('.vt-tab[data-tab="sources"]');
  assert.ok(await until(`document.querySelector('.vt-tab[data-tab="sources"]').getAttribute("aria-selected") === "true"`));
  await click('.vt-tab[data-tab="all"]');
  assert.equal(await until(`document.querySelectorAll(".vt-r").length === 6`), true);
  assert.deepEqual([await pickedNow(), await has(".vt-bulk")], [[], false], "back from Sources, none comes back picked");
});

test("the open item deleted with others closes its panel and lets its address go", async () => {
  await open({ ...OWN, path: "TRAVEL_CARD", delay: "60" });
  assert.ok(await has(".vt-ins .vt-detail"));
  await pickRows("OPS_AMEX", "TRAVEL_CARD");
  await deletePicked("Delete 2 items?");
  assert.ok(await toastSays("2 deleted"));
  assert.deepEqual((await wentTo()).at(-1).slice(0, 2), ["vault", []]);
  assert.ok(await gone(".vt-ins"));
  assert.ok(!(await toastSaysNow("not found")));
  // One that is not among them stays open.
  await open({ ...OWN, path: "TRAVEL_CARD" });
  await pickRows("OPS_AMEX");
  await deletePicked("Delete 1 item?");
  assert.ok(await toastSays("1 deleted"));
  assert.deepEqual(await wentTo(), []);
  assert.ok(await has(".vt-ins .vt-detail"));
});

test("a login whose sync the hub could not read says so, never Synced nor typed here; no Edit, and Delete only where no source is known", async () => {
  /** `name` as the hub lists it with its provenance unread: `known`, whose source it still told. */
  const unread = (name, known) => run(`(() => { const r = globalThis.__vault.reads, was = r["secrets.list"]; r["secrets.list"] = (a) => { const out = was(a); return out.secrets ? { ...out, secrets: out.secrets.map((e) => { if (e.name !== ${J(name)}) return e; const { sync_state, synced_at, source_id, ...rest } = e; return { ...rest, provider: rest.provider ?? "onepassword", provenance_unread: true, read_only: true, ...(${J(!!known)} ? { source_id } : {}) }; }) } : out; }; return globalThis.__vaultAgain().then(() => true); })()`);
  const FACTS = '.vt-facts[data-vault="provenance"]';
  const facts = () => run(`[...document.querySelectorAll(${J(`${FACTS} dd`)})].map((d) => [...d.children].filter((c) => c.getClientRects().length).map((c) => c.textContent.trim()).join("|") || d.textContent.trim())`);
  const menu = async () => {
    if (!(await has(".vt-more-b"))) return [];
    await click(".vt-more-b");
    await until(`document.querySelector(".u-menu-i")`);
    const said = await run(`[...document.querySelectorAll(".u-menu-i")].map((x) => x.textContent.trim())`);
    await key("Escape");
    return said;
  };
  for (const [name, known] of [["kpx/print-server", true], ["kpx/print-server", false], ["GITHUB_LOGIN", false]]) for (const width of [1440, 390]) {
    const at = `${name}, its source ${known ? "known" : "not known"}, ${width}`;
    await open({ kept: "1", path: name }, width);
    assert.ok(await until(`document.querySelector(".vt-edit-b")`), `${at}: the premise, read it has Edit`);
    await unread(name, known);
    assert.ok(await until(`document.querySelector(${J(`${FACTS} .fault`)})?.textContent === "Can't be read"`), at);
    assert.ok(!(await has(".vt-edit-b")), `${at}: no Edit`);
    const [source, sync] = await facts();
    assert.equal(sync, "Can't be read|Agents can't use it", `${at}: what it comes to, and no time or direction, which would be guesses`);
    assert.equal(source, name === "GITHUB_LOGIN" ? "1Password" : known ? "Archive.kdbx" : "KeePassXC", `${at}: its source by its own name, or its manager's`);
    assert.ok(await has(`${FACTS} dd .vt-gl > svg`), `${at}: under its manager's mark`);
    assert.equal((await menu()).includes("Delete login"), !known, `${at}: Delete`);
    // The name agents ask for, a letter short of its room: on after its slash, "print-server" whole, not broken at its hyphen.
    // Where a part alone is too long it is broken, never cut or run over; and in a page read from the right it still reads from the left.
    const parts = (css, dir = "ltr") => run(`(() => { const d = document.createElement("div"), c = document.querySelector(".vt-nm").cloneNode(true); d.dir = ${J(dir)}; d.style.cssText = "overflow-wrap:anywhere;" + ${J(css)}; d.append(c); document.querySelector(".vt-facts dd").append(d); const at = [...c.children].map((p) => p.getBoundingClientRect()); const one = parseFloat(getComputedStyle(c).lineHeight); const said = { text: c.textContent, lines: at.map((b) => Math.round(b.height / one)), tops: new Set(at.map((b) => Math.round(b.top))).size, forward: at.every((b, i) => !i || b.top > at[i - 1].top || b.left >= at[i - 1].left), inside: d.scrollWidth <= d.clientWidth + 1 }; d.remove(); return said; })()`);
    if (name.includes("/")) {
      assert.deepEqual(await parts("width:15ch;font:var(--u-t-code)"), { text: name, lines: [1, 1], tops: 2, forward: true, inside: true }, `${at}: its name goes on after the slash`);
      assert.deepEqual(await parts("width:40ch;font:var(--u-t-code)", "rtl"), { text: name, lines: [1, 1], tops: 1, forward: true, inside: true }, `${at}: from the right, its parts are in order`);
      const tight = await parts("width:8ch;font:var(--u-t-code)");
      assert.ok(tight.inside && tight.lines[1] > 1, `${at}: a part too long alone is broken, never run over: ${J(tight)}`);
    }
  }
  // Deleted, it says what the hub does: its manager still has it.
  await run(`document.querySelector(".vt-more-b").click()`);
  await until(`document.querySelector(".u-menu-i")`);
  await run(`[...document.querySelectorAll(".u-menu-i")].find((x) => x.textContent.trim() === "Delete login").click()`);
  assert.ok(await until(`document.querySelector(".u-confirm")?.textContent.includes("Nothing changes in 1Password, and the next sync may add it back.")`), "its delete says its manager keeps it, and that it may come back");
  assert.ok(!(await run(`document.querySelector(".u-confirm").textContent.includes("Nothing can bring it back")`)), "and never that nothing can bring it back");
  // In the table: the same words beside its name, and its manager's in place of Manual. Among
  // the owner's own alone: a long list is drawn only as far as it is looked at, and this row would not be there yet.
  await open(OWN);
  await unread("GITHUB_LOGIN", false);
  const row = `.vt-r[data-secret="GITHUB_LOGIN"]`;
  assert.ok(await until(`document.querySelector(${J(`${row} .vt-r-st.fault`)})?.textContent === "Can't be read"`), `in the table: ${await run(`document.querySelector(${J(row)})?.textContent ?? "no such row"`)}`);
  assert.equal(await words(`${row} .vt-src-t`), "1Password", "its manager's name in the table");
  // Beside the open item: with room the words stand beside the name; in a narrow table, as the app's own at 1440 with its
  // sidebars, under it. Neither is ever cut.
  for (const [width, under] of [[1440, false], [1080, true]]) {
    await open({ kept: "1", path: "GITHUB_LOGIN" }, width);
    await unread("GITHUB_LOGIN", false);
    assert.ok(await until(`document.querySelector(${J(`${row} .vt-r-st`)})?.textContent === "Can't be read"`), `${width}: in the table beside the open item`);
    const seen = await run(`(() => { const r = document.querySelector(${J(row)}), n = r.querySelector(".vt-name-n"), s = r.querySelector(".vt-r-st"); const cut = (e) => e.scrollWidth > e.clientWidth + 1; return { narrow: document.querySelector(".vt-root").clientWidth < 640, cut: [cut(n), cut(s)], under: s.getBoundingClientRect().top >= n.getBoundingClientRect().bottom - 1, inside: s.getBoundingClientRect().bottom <= r.getBoundingClientRect().bottom, height: r.offsetHeight }; })()`);
    assert.deepEqual(seen, { narrow: under, cut: [false, false], under, inside: true, height: 44 }, `${width}`);
  }
  // With sync off it is changed by no one still, and nothing of a source is said.
  await open({ gate: "off", path: "GITHUB_LOGIN" });
  await unread("GITHUB_LOGIN", false);
  assert.ok(await gone(".vt-edit-b"), "sync off: no Edit still");
  assert.ok(!(await has(FACTS)), "sync off: nothing of a source");
});

test("Access of a login whose sync the hub could not read: Unknown with no source and no policy of its own, never a guess", async () => {
  /** `names` as the hub lists them with their provenance unread; `known`, with the source it still told. */
  const unread = (names, known) => run(`(() => { const r = globalThis.__vault.reads, was = r["secrets.list"], names = ${J(names)}; r["secrets.list"] = (a) => { const out = was(a); return out.secrets ? { ...out, secrets: out.secrets.map((e) => { if (!names.includes(e.name)) return e; const { sync_state, synced_at, source_id, ...rest } = e; return { ...rest, provenance_unread: true, read_only: true, ...(${J(!!known)} ? { source_id } : {}) }; }) } : out; }; return globalThis.__vaultAgain().then(() => true); })()`);
  /** The Assistant always allowed `secret`, by a policy of its own. */
  const allow = (secret) => run(`void globalThis.__vaultSet({ workspace: { ...globalThis.__vault.workspace, vault_policies: [...globalThis.__vault.workspace.vault_policies, { secret: ${J(secret)}, assistant: { mode: "blanket" }, channels_may_approve: false, projects: {}, allow_projects_list: true }] } })`);
  const UNKNOWN = '.vt-facts[data-vault="access-unknown"]';
  const LOGIN = "apw/stripe-0";
  for (const width of [1440, 390]) {
    // Its source gives the Assistant its use: said while that is known, and never put in doubt by a source still told.
    await open({ path: LOGIN }, width);
    assert.ok(await until(`document.querySelector('${GRANT}')?.textContent.trim() === "Always allow"`), `${width}: the premise, its source's own grant`);
    await unread([LOGIN], true);
    assert.ok(await until(`document.querySelector('[data-vault="provenance"] .fault')`), `${width}: marked`);
    assert.equal(await words(GRANT), "Always allow", `${width}: its source known, what is set stands`);
    assert.ok(!(await has(UNKNOWN)), `${width}: its source known`);
    // Its source not told: that grant is not known, so none is drawn, and none can be written over it.
    await open({ path: LOGIN }, width);
    await unread([LOGIN], false);
    assert.ok(await until(`!!document.querySelector('${UNKNOWN}')`), `${width}: said`);
    assert.equal(await run(`[...document.querySelectorAll('${UNKNOWN} :is(dt, dd)')].map((x) => x.textContent.trim()).join("|")`), "Access|Unknown", `${width}`);
    assert.ok(!(await has(ACCESS)), `${width}: no choice drawn`);
    assert.ok(!(await words(".vt-detail")).includes("Ask each time"), `${width}: never "Ask each time"`);
    // On the edges the facts over it stand on, a step below them.
    const edges = await run(`(() => { const at = (s) => [...document.querySelectorAll(s)].map((e) => Math.round(e.getBoundingClientRect().left)); const last = [...document.querySelectorAll('[data-vault="provenance"] > div')].at(-1).getBoundingClientRect(), it = document.querySelector('${UNKNOWN} > div').getBoundingClientRect(); return { dt: new Set(at(".vt-facts > div > dt")).size, dd: new Set(at(".vt-facts .vt-fact-v")).size, gap: Math.round(it.top - last.bottom) }; })()`);
    assert.deepEqual(edges, { dt: 1, dd: 1, gap: 0 }, `${width}: one list`);
    // A policy of its own is known whatever its source: drawn, and there to be changed.
    await allow(LOGIN);
    assert.ok(await until(`document.querySelector('${GRANT}')?.textContent.trim() === "Always allow"`), `${width}: its own policy is drawn`);
    assert.ok(!(await has(UNKNOWN)), `${width}: and nothing is Unknown`);
  }
  // Before the workspace is in, whose policies say whether it has its own: nothing of Access yet, not Unknown either.
  await open({ path: "GITHUB_LOGIN" });
  await world({ wait: true });
  await unread(["GITHUB_LOGIN"], false);
  assert.ok(await until(`!!document.querySelector('[data-vault="provenance"] .fault')`), "the premise: its page, marked");
  assert.ok(!(await has(UNKNOWN)) && !(await has(ACCESS)), "nothing said before it is known");
  await world({ wait: false });
  assert.ok(await until(`!!document.querySelector('${UNKNOWN}')`), "then Unknown");
  // Sync off, where agents keep secrets: no Access of a synced login, neither Unknown nor a choice; the owner's own keeps its.
  await open({ gate: "off", path: "GITHUB_LOGIN" });
  await world({ features: ["feat:agent_vault_writes"] });
  assert.ok(await until(`!!document.querySelector('${ACCESS}')`), "the premise: the owner's own");
  await unread(["GITHUB_LOGIN"], false);
  assert.ok(await gone(ACCESS), "sync off: no choice drawn");
  assert.ok(!(await has(UNKNOWN)), "sync off: nor Unknown");
  // In the table: no one may use it, whatever is set, so its cell is empty as a key's is, and the grant over several passes it by.
  await open(OWN);
  const cell = `.vt-r[data-secret="GITHUB_LOGIN"] .vt-c-alw`;
  assert.equal(await words(cell), "Ask each time", "the premise");
  await allow("GITHUB_LOGIN");
  assert.ok(await until(`document.querySelector(${J(cell)}).textContent.includes("Assistant")`), "always allowed, while it can be read");
  await unread(["GITHUB_LOGIN"], false);
  assert.ok(await until(`document.querySelector(${J(cell)})?.textContent.trim() === ""`), `its cell: ${await words(cell)}`);
  await pickRows("GITHUB_LOGIN");
  assert.ok(!(await has(".vt-bulk-g")), "alone, no grant is offered");
  await pickRows("TRAVEL_CARD");
  assert.ok(await pressWords(".vt-bulk", "Ask each time"));
  assert.ok(await gone(".vt-bulk"));
  assert.deepEqual((await sent("secret.set_policy")).map((p) => p.secret), ["TRAVEL_CARD"], "and with another, that one's alone is changed");
  // Grouped by access, under its own words; on a phone, never "Always" beside them.
  await open(OWN, 390);
  await allow("GITHUB_LOGIN");
  assert.ok(await until(`document.querySelector('.vt-r[data-secret="GITHUB_LOGIN"] .vt-r-a')?.textContent === "Always"`), "the premise, on a phone");
  await unread(["GITHUB_LOGIN"], false);
  assert.ok(await gone(`.vt-r[data-secret="GITHUB_LOGIN"] .vt-r-a`), "on a phone");
  await click(".vt-view");
  await until(`document.querySelector(".u-menu-i")`);
  await run(`[...document.querySelectorAll(".u-menu-i")].find((x) => x.textContent.trim() === "Group by access").click()`);
  assert.ok(await until(`[...document.querySelectorAll(".vt-g-n")].at(-1)?.textContent.trim() === "Can't be read"`), `its group, the last: ${await run(`JSON.stringify([...document.querySelectorAll(".vt-g-n")].map((g) => g.textContent))`)}`);
  await world({ features: ["feat:agent_vault_writes"] });
  assert.ok(await until(`document.querySelector(".vt-g-n") && ![...document.querySelectorAll(".vt-g-n")].some((g) => g.textContent.trim() === "Can't be read")`), "sync off: no such group, as no row says it");
});

test("several deleted at once: those whose sync could not be read may come back, and the question says which", async () => {
  /** `names` as the hub lists them with their provenance unread, their source and their manager not told. */
  const unread = (...names) => run(`(() => { const r = globalThis.__vault.reads, was = r["secrets.list"], names = ${J(names)}; r["secrets.list"] = (a) => { const out = was(a); return out.secrets ? { ...out, secrets: out.secrets.map((e) => (names.includes(e.name) ? { ...e, provenance_unread: true, read_only: true } : e)) } : out; }; return globalThis.__vaultAgain().then(() => true); })()`);
  const NEVER = "Nothing can bring them back.", ALL = "Nothing changes in their password manager, and the next sync may add them back.", ONE = "Nothing changes in its source, and the next sync may add it back.";
  const SOME = "The next sync may add back those that can't be read. Nothing can bring back the others.";
  const marked = (name) => until(`document.querySelector('.vt-r[data-secret=${J(name)}] .vt-r-st')?.textContent === "Can't be read"`);
  for (const [picked, lost, says] of [
    [["GITHUB_LOGIN", "STRIPE_SECRET_KEY"], [], NEVER],
    [["GITHUB_LOGIN", "STRIPE_SECRET_KEY"], ["GITHUB_LOGIN"], SOME],
    [["GITHUB_LOGIN", "STRIPE_SECRET_KEY"], ["GITHUB_LOGIN", "STRIPE_SECRET_KEY"], ALL],
    [["GITHUB_LOGIN"], ["GITHUB_LOGIN"], ONE],
  ]) {
    const at = `${picked.length} picked, ${lost.length} unread`;
    await open({ ...OWN, delay: "60" });
    if (lost.length) await unread(...lost);
    for (const n of lost) assert.ok(await marked(n), `${at}: the premise, ${n} is marked`);
    // Neither its source nor its manager told, where it came from is Unknown, never a blank.
    if (lost.length) assert.equal(await words(`.vt-r[data-secret="GITHUB_LOGIN"] .vt-src-t`), "Unknown", `${at}: its source`);
    await pickRows(...picked);
    assert.ok(await pressWords(".vt-bulk", "Delete"));
    assert.ok(await until(`document.querySelector(".u-confirm")?.textContent.includes(${J(says)})`), `${at}: ${await words(".u-confirm")}`);
    for (const other of [NEVER, ALL, ONE, SOME]) if (other !== says) assert.ok(!(await words(".u-confirm")).includes(other), `${at}: never also "${other}"`);
    // Its words stand as they go, until it is shut.
    await run(`(() => { const seen = (globalThis.__leads = new Set()); const look = () => { const c = document.querySelector(".u-confirm"); if (c) seen.add(c.textContent.includes(${J(says)})); }; new MutationObserver(look).observe(document.body, { subtree: true, childList: true, characterData: true }); look(); return true; })()`);
    assert.ok(await pressWords(".u-confirm", "Delete"));
    assert.ok(await toastSays(`${picked.length} deleted`), at);
    assert.ok(await gone(".u-confirm"));
    assert.deepEqual(await run("[...globalThis.__leads]"), [true], `${at}: its words changed as they went`);
    assert.deepEqual((await deleted()).sort(), [...picked].sort(), at);
  }
  // Grouped by where each came from, theirs has a name too.
  await open(OWN, 390);
  await unread("GITHUB_LOGIN");
  assert.ok(await marked("GITHUB_LOGIN"));
  await click(".vt-view");
  await until(`document.querySelector(".u-menu-i")`);
  await run(`[...document.querySelectorAll(".u-menu-i")].find((x) => x.textContent.trim() === "Group by source").click()`);
  assert.ok(await until(`[...document.querySelectorAll(".vt-g-n")].some((g) => g.textContent.trim() === "Unknown")`), `its group: ${await run(`JSON.stringify([...document.querySelectorAll(".vt-g-n")].map((g) => g.textContent))`)}`);
});

test("an item that came to be synced is never deleted with the rest", async () => {
  const synced = (name) => run(`(() => { const r = globalThis.__vault.reads, was = r["secrets.list"]; r["secrets.list"] = (a) => { const out = was(a); return out.secrets ? { ...out, secrets: out.secrets.map((e) => (e.name === ${J(name)} ? { ...e, source_id: "vs_1p01", provider: "onepassword", sync_state: "synced" } : e)) } : out; }; return globalThis.__vaultAgain().then(() => true); })()`);
  // While it is asked: nothing is left to delete, so nothing is asked.
  await open(OWN);
  await pickRows("GITHUB_LOGIN");
  assert.ok(await pressWords(".vt-bulk", "Delete"));
  assert.ok(await until(`document.querySelector(".u-confirm .u-btn.danger")`));
  await synced("GITHUB_LOGIN");
  assert.ok(await gone(".u-confirm"));
  assert.deepEqual(await deleted(), []);
  // While the one before it is on its way.
  await open({ ...OWN, delay: "500" });
  await pickRows("GITHUB_LOGIN", "TRAVEL_CARD");
  await deletePicked("Delete 2 items?");
  await until(`globalThis.__vault.sent.some(([c]) => c === "secret.delete")`);
  await synced("TRAVEL_CARD");
  assert.ok(await toastSays("1 of 2 deleted, Travel card is synced now"));
  assert.deepEqual(await deleted(), ["GITHUB_LOGIN"]);
});

test("the bar says whose grant it changes, and of how many, at every width, with nothing cut", async () => {
  for (const [width, height, path] of [[1440, 900, ""], [1440, 900, "TRAVEL_CARD"], [1194, 834, ""], [1194, 834, "TRAVEL_CARD"], [834, 1194, ""], [610, 1194, ""], [390, 844, ""]]) for (const dir of ["ltr", "rtl"]) {
    const at = `${width}${path && " beside an item"} ${dir}`;
    await open({ ...OWN, dir, ...(path ? { path } : {}) }, width, height);
    await world({ lock: true });
    await run("globalThis.__vaultUnlock().then(() => true)");
    assert.ok(await until(`document.querySelector(".vt-r")`), at);
    if (width < 600) {
      await click(".vt-view");
      await until(`document.querySelector(".u-menu-i")`);
      await run(`[...document.querySelectorAll(".u-menu-i")].find((x) => x.textContent.trim() === "Select items").click()`);
      await until(`document.querySelector(".vt-r .vt-ck")`);
    }
    await pickRows("GITHUB_LOGIN", "STRIPE_SECRET_KEY", "TRAVEL_CARD");
    const seen = await run(`(() => {
      const bar = document.querySelector(".vt-bulk"), b = bar.getBoundingClientRect(), box = (e) => e.getBoundingClientRect();
      const parts = [...bar.querySelectorAll(".vt-bulk-n, .vt-bulk-k > span, .u-btn, .u-ib")];
      const boxes = parts.map(box);
      return {
        says: [...bar.querySelectorAll(".vt-bulk-k > span")].filter((e) => box(e).width > 0 && getComputedStyle(e).visibility === "visible").map((e) => e.textContent),
        cut: parts.filter((e) => e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).display !== "inline").map((e) => e.textContent),
        out: parts.filter((e) => box(e).left < b.left - 0.5 || box(e).right > b.right + 0.5 || box(e).top < b.top || box(e).bottom > b.bottom).map((e) => e.textContent || e.ariaLabel),
        over: boxes.some((x, i) => boxes.some((y, j) => i < j && x.left < y.right - 0.5 && y.left < x.right - 0.5 && x.top < y.bottom - 0.5 && y.top < x.bottom - 0.5)),
        whole: b.left >= 0 && b.right <= innerWidth && b.bottom <= innerHeight,
        presses: [...bar.querySelectorAll(".u-btn")].map((e) => e.textContent.trim()).filter((t) => !/^Select/.test(t)),
        paused: [bar.querySelector(".vt-bulk-free use")?.getAttribute("href"), bar.querySelector(".vt-bulk-free").getAttribute("aria-label")],
      };
    })()`);
    assert.deepEqual(seen, { says: ["Personal Assistant", "2 of 3"], cut: [], out: [], over: false, whole: true, presses: ["Ask each time", "Always allow", "Delete"], paused: ["#i-pause", "Always allow, paused"] }, at);
  }
  // No room for both: the open item stands over the table, and the bar is as gone as the table is, for a keyboard too.
  await open({ ...OWN, path: "TRAVEL_CARD" }, 610, 1194);
  await run(`document.querySelector('[data-secret="GITHUB_LOGIN"] .vt-ck input').click()`);
  assert.ok(await until(`document.querySelector(".vt-bulk")`));
  assert.equal(await run(`(document.querySelector(".vt-bulk .u-btn").focus(), !!document.activeElement.closest(".vt-bulk"))`), false);
  // With no Vault password on nothing waits, and nothing says so.
  await open(OWN);
  await pickRows("TRAVEL_CARD");
  assert.ok(!(await has(".vt-bulk .u-ic use[href='#i-pause']")));
});

test("not found is said only by a read that was one: locked, or refused, the address stays", async () => {
  await open({ path: "NOT_THERE" });
  assert.ok(await toastSays("NOT_THERE not found"));
  assert.deepEqual((await wentTo()).at(-1).slice(0, 2), ["vault", []]);
  // The hub ended this screen's unlock (it was restarted): the open item's read is the first to hear of it.
  await open({});
  await world({ lock: true });
  await run("globalThis.__vaultUnlock().then(() => true)");
  assert.ok(await until(`document.querySelector(".vt-r")`));
  await run(`(globalThis.__vault.reads["secrets.list"] = () => ({ vault_locked: true, secrets: [], items: [], total: 0 }), true)`);
  await leave("GITHUB_LOGIN");
  assert.ok(await until(`document.querySelector(".vt-gate")`), "the gate");
  await sleep(300);
  assert.ok(!(await toastSaysNow("not found")));
  assert.deepEqual(await wentTo(), [], "unlocked, it opens where it was");
  // The very first read refused.
  await open({ path: "GITHUB_LOGIN", fault: "1" });
  assert.ok(await until(`document.querySelector('[data-vault="fault"]')`), "said as what it is");
  await sleep(300);
  assert.ok(!(await toastSaysNow("not found")));
  assert.deepEqual(await wentTo(), []);
});

test("an item opened is read once, on a hub whose agents keep secrets too", async () => {
  await open({});
  await world({ features: ["feat:vault_sync_ui", "feat:agent_vault_writes"] });
  await run(`(() => { const r = globalThis.__vault.reads, was = r["secrets.list"]; globalThis.__reads = 0; r["secrets.list"] = (a) => (globalThis.__reads++, was(a)); return true; })()`);
  await leave("GITHUB_LOGIN");
  assert.ok(await until(`document.querySelector(".vt-ins .vt-detail")`));
  await sleep(300);
  assert.equal(await run("globalThis.__reads"), 1);
});

test("whatever Pill keeps is replaced here, of any kind, its name and label with it", async () => {
  const card = ["4242", "4242", "4242", "4242"].join("");
  const seed = ["JBSWY3DP", "EHPK3PXP"].join("");
  for (const [name, kind, label, fields, holds] of [
    ["LINEAR_API_KEY", "api_key", "Linear", { value: SECRET }, SECRET],
    ["TRAVEL_CARD", "card", "Travel card", { cardholder: "Alex Member", number: card, expiry: "1231", cvv: "123" }, { number: card }],
    // Its issuer and account go with it though only the key was typed: the hub keeps them as they are sent.
    ["AWS_ROOT_TOTP", "totp", "AWS root", { secret: seed }, { secret: seed, issuer: "AWS", account: "root" }],
    ["BANK_PORTAL", "custom", "Bank portal", { customer_id: "88120931", pin: "0000", memo: "None" }, null],
  ]) {
    await open({ gate: "off", kept: "1", path: name });
    assert.equal(await words(".vt-edit-b"), "Replace");
    await click(".vt-edit-b");
    assert.ok(await until(`document.querySelector(".vt-replace .vf-in")`), name);
    assert.ok(await pressWords(".vt-replace", "Replace"));
    assert.deepEqual(await sent("secret.save"), [], `${name}: nothing goes out with nothing typed`);
    for (const [k, v] of Object.entries(fields)) {
      await click(`.vt-replace .vf-f[data-key="${k}"] .vf-in`);
      await type(v);
    }
    assert.ok(await pressWords(".vt-replace", "Replace"));
    assert.ok(await toastSays(`${label} replaced`), name);
    const all = await sent("secret.save");
    assert.equal(all.length, 1, name);
    const { value, ...rest } = all[0];
    assert.deepEqual(rest, { name, kind, label, replace: true });
    if (typeof holds === "string") assert.equal(value, holds, name);
    else {
      const got = JSON.parse(value);
      for (const [k, v] of Object.entries(holds ?? {})) assert.equal(got[k], v, `${name}: ${k}`);
      if (!holds) for (const v of Object.values(fields)) assert.ok(value.includes(v), `${name}: ${v}`);
    }
    assert.ok(await gone(".vt-replace"));
  }
  // A link for another account brings its own; a refusal empties the key alone.
  await open({ gate: "off", path: "AWS_ROOT_TOTP" });
  await click(".vt-edit-b");
  await until(`document.querySelector(".vt-replace .vf-in")`);
  const at = (k) => run(`document.querySelector('.vt-replace .vf-f[data-key="${k}"] .vf-in').value`);
  assert.deepEqual([await at("secret"), await at("issuer"), await at("account")], ["", "AWS", "root"]);
  await click(`.vt-replace .vf-f[data-key="secret"] .vf-in`);
  await type(`otpauth://totp/Example:ops?secret=${seed}&issuer=Example`);
  assert.deepEqual([await at("issuer"), await at("account")], ["Example", "ops"]);
  await run(`(globalThis.__vault.refuse["secret.save"] = "Not now", true)`);
  assert.ok(await pressWords(".vt-replace", "Replace"));
  assert.ok(await until(`document.querySelector(".vt-replace .u-note.fault:not([hidden])")`));
  assert.deepEqual([await at("secret"), await at("issuer"), await at("account")], ["", "AWS", "root"]);
});

const UNREAD = "the kept secret could not be read";
const refuseSave = (why) => run(`(globalThis.__vault.refuse["secret.save"] = ${J(why)}, true)`);

test("one whose kept value no longer reads says so and what to do: delete and add it again, or change it in its manager", async () => {
  const OWN = "Pill can't read what is saved here, so nothing was changed. Delete it, then add it again.";
  const SYNCED = "Pill can't read what is saved here, so nothing was changed. Change it in KeePassXC, then sync.";
  const fault = (sheet) => until(`document.querySelector(${J(`${sheet} .u-note.fault:not([hidden])`)})?.textContent.trim()`);
  for (const [query, pw, sheet, button, says] of [
    [{ gate: "off", path: "GITHUB_LOGIN", edit: "1" }, '.vt-edit [data-key="password"] textarea', ".vt-edit", "Save", OWN],
    [{ kept: "1", path: "kpx/print-server", edit: "1" }, '.vt-edit [data-key="password"] textarea', ".vt-edit", "Save", SYNCED],
  ]) {
    await open(query);
    await refuseSave(UNREAD);
    await click(pw);
    await type(SECRET);
    assert.ok(await pressWords(sheet, button));
    assert.equal(await fault(sheet), says, query.path);
    assert.ok(await has(sheet), `${query.path}: its sheet stays`);
  }
  // A card's Replace; then another refusal of it, which is not to be deleted for.
  const card = ["4242", "4242", "4242", "4242"].join("");
  await open({ gate: "off", path: "TRAVEL_CARD" });
  await click(".vt-edit-b");
  assert.ok(await until(`document.querySelector(".vt-replace .vf-in")`));
  for (const [why, says] of [[UNREAD, OWN], ["keys.db: not read just now", null]]) {
    await refuseSave(why);
    for (const [k, v] of Object.entries({ cardholder: "Alex Member", number: card, expiry: "1231", cvv: "123" })) {
      await click(`.vt-replace .vf-f[data-key="${k}"] .vf-in`);
      await type(v);
    }
    const before = (await sent("secret.save")).length;
    assert.ok(await pressWords(".vt-replace", "Replace"));
    await until(`globalThis.__vault.sent.filter(([c]) => c === "secret.save").length > ${before}`);
    const said = await fault(".vt-replace");
    if (says) assert.equal(said, says);
    else assert.ok(said && !said.includes("Delete it"), said);
  }
});

test("Add over a name already kept says what goes and what stays, by its kind; one that no longer reads says what to do", async () => {
  const lead = () => until(`document.querySelector(".u-confirm")?.textContent`);
  const named = async (label) => {
    await run(`(() => { const l = document.querySelector("#vt-label"); l.focus(); l.select(); return true; })()`);
    await type(label);
  };
  await open({ gate: "off", add: "card", fill: "1", save: "1" });
  assert.ok((await lead()).includes("The card kept under this name goes for good. Any billing details and notes stay."), await lead());
  await refuseSave(UNREAD);
  assert.ok(await pressWords(".u-confirm", "Replace"));
  assert.equal(await until(`document.querySelector(".vt-add .u-note.fault:not([hidden])")?.textContent.trim()`), "Pill can't read what is saved here, so nothing was changed. Delete it, then add it again.");

  for (const [label, words] of [
    ["GitHub login", "The login kept under this name goes for good. Any notes and one-time code stay."],
    // A login over a card keeps nothing of it.
    ["Travel card", "The value kept under this name goes. Nothing can bring it back."],
  ]) {
    await open({ gate: "off", add: "password", fill: "1" });
    await named(label);
    assert.ok(await pressWords(".vt-add", "Save"));
    assert.ok((await lead()).includes(words), `${label}: ${await lead()}`);
    assert.deepEqual(await sent("secret.save"), [], `${label}: asked before anything is sent`);
  }

  // One an agent made keeps its earlier versions, where the hub says whose it is; a synced one's keeps none, whoever made
  // it, and one that no longer reads is changed in its manager, told by name or not.
  const MOVES = "The value kept under this name moves to Version history.";
  const GOES = "The login kept under this name goes for good. Any notes and one-time code stay.";
  const AGENTS = "feat:agent_vault_writes", SYNC = "feat:vault_sync_ui";
  for (const [what, features, more, says, unread] of [
    ["an agent's", [AGENTS], { origin: "agent" }, MOVES, "Delete it, then add it again."],
    ["an agent's, on a hub that does not say so", [SYNC], { origin: "agent" }, GOES, null],
    ["a synced one", [AGENTS, SYNC], { source_id: "vs_kpx01", provider: "keepassxc", sync_state: "synced" }, GOES, "Change it in KeePassXC, then sync."],
    ["an agent's, synced, its manager not told", [AGENTS, SYNC], { origin: "agent", source_id: "vs_kpx01" }, GOES, "Change it in your password manager, then sync."],
  ]) {
    await open({ gate: "off", add: "password", fill: "1" });
    await world({ features });
    await run(`(() => { const r = globalThis.__vault.reads, was = r["secrets.list"]; r["secrets.list"] = (a) => { const out = was(a); return out.secrets ? { ...out, secrets: out.secrets.map((e) => (e.name === "GITHUB_LOGIN" ? { ...e, ...${J(more)} } : e)) } : out; }; return globalThis.__vaultAgain().then(() => true); })()`);
    await named("GitHub login");
    assert.ok(await pressWords(".vt-add", "Save"));
    assert.ok((await lead()).includes(says), `${what}: ${await lead()}`);
    if (!unread) continue;
    await refuseSave(UNREAD);
    assert.ok(await pressWords(".u-confirm", "Replace"));
    assert.equal(await until(`document.querySelector(".vt-add .u-note.fault:not([hidden])")?.textContent.trim()`), `Pill can't read what is saved here, so nothing was changed. ${unread}`, what);
  }
});

// ---- The ask that picks from it ----

const askSays = (said) => run(`(globalThis.__vault.askSaid = ${J(said)}, globalThis.__vaultAskAgain().then(() => true))`);
const login = (name, label, more = {}) => ({ name, label, kind: "password", version: 1, reachable: true, meta: { username: "ops@example.com" }, ...more });
const PRIMARY = ".um-secret-acts .u-btn.pri";

test("an ask: one picked and no longer offered is let go; locked is said as the hub says it", async () => {
  await open({ surface: "ask", kind: "password" });
  await world({ features: ["feat:vault_sync_ui", "feat:agent_vault_writes"] });
  await askSays({ secrets: [login("OPS_LOGIN", "Operations"), login("FORUM", "Forum", { origin: "agent" })] });
  await pressWords(".um-secret-seg", "From vault");
  assert.ok(await until(`document.querySelector('.vfd-r[data-name="OPS_LOGIN"]')`));
  assert.equal(await run(`document.querySelectorAll(".vi-made").length`), 1, "one an agent made says so");
  assert.equal(await words('.vfd-r[data-name="FORUM"] .vi-made'), "Agent-created");
  await click('.vfd-r[data-name="OPS_LOGIN"]');
  assert.ok(await says(PRIMARY, "Use Operations"));
  await askSays({ secrets: [login("FORUM", "Forum", { origin: "agent" })] });
  assert.ok(await until(`document.querySelector(${J(PRIMARY)}).getAttribute("aria-disabled") === "true"`), "nothing is left to send");
  await click(PRIMARY);
  assert.deepEqual(await sent("ask.answer"), []);
  // Enter that ends a word being composed picks nothing (Safari says it by the key's code alone).
  await click(".vfd-f input");
  await type("forum");
  await run(`document.querySelector(".vfd-f input").dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", keyCode: 229, bubbles: true, cancelable: true }))`);
  await sleep(100);
  assert.ok(!(await has('.vfd-r[aria-selected="true"]')));
  await enter();
  assert.ok(await until(`document.querySelector('.vfd-r[data-name="FORUM"][aria-selected="true"]')`));
  // None left at all: the way on is a new value.
  await askSays({ secrets: [] });
  assert.ok(await until(`document.querySelector(".um-secret").dataset.mode === "paste"`));
  assert.ok(!(await has(".um-secret-shut")));

  // Locked: names alone say so; nothing told at all says so over the field, not that there is nothing.
  await askSays({ vault_locked: true, secrets: [{ name: "OPS_LOGIN", kind: "password", label: "Operations", version: 1, reachable: true }] });
  await pressWords(".um-secret-seg", "From vault");
  assert.ok(await until(`/Vault locked/.test(document.querySelector(".vfd-w")?.textContent ?? "")`));
  await askSays({ vault_locked: true, secrets: [], items: [], total: 0 });
  assert.ok(await until(`/Vault locked/.test(document.querySelector(".um-secret-shut")?.textContent ?? "")`));
  await askSays({ secrets: [login("OPS_LOGIN", "Operations")] });
  assert.ok(await gone(".um-secret-shut"));
  await pressWords(".um-secret-seg", "From vault");
  assert.ok(await until(`document.querySelector('.vfd-r[data-name="OPS_LOGIN"]')`));
  assert.ok(!(await has(".vfd-w")));
});

test("an ask says the vault is locked only once told of nothing in it: not while it waits, nor where none is of its kind", async () => {
  await open({ surface: "ask", kind: "password", lock: "1", asked: "wait" });
  assert.ok(await until(`document.querySelector(".um-secret")?.dataset.mode === "paste"`));
  await sleep(200);
  assert.ok(!(await has(".um-secret-shut")), "nothing has been said yet");
  await run(`(globalThis.__vault.askSaid = { vault_locked: true, secrets: [], items: [], total: 0 }, globalThis.__vaultAskIn(), true)`);
  assert.ok(await until(`/Vault locked/.test(document.querySelector(".um-secret-shut")?.textContent ?? "")`));
  await askSays({ vault_locked: true, secrets: [{ name: "TRAVEL_CARD", kind: "card", version: 1, reachable: true }] });
  assert.ok(await gone(".um-secret-shut"), "it holds some, and no login: a new one is what is asked for");
  assert.ok(!(await has(".um-secret-seg")));
});

test("an ask reads its list again as a Vault password goes on or off, and draws no more than is said since", async () => {
  await open({ surface: "ask", kind: "password" });
  await askSays({ secrets: [login("OPS_LOGIN", "Operations")] });
  await pressWords(".um-secret-seg", "From vault");
  assert.ok(await until(`/ops@example.com/.test(document.querySelector(".vfd-l")?.textContent ?? "")`));
  await run(`(globalThis.__vault.askSaid = { vault_locked: true, secrets: [{ name: "OPS_LOGIN", kind: "password", label: "Operations", version: 1, reachable: true }] }, true)`);
  await world({ lock: true });
  assert.ok(await until(`/Vault locked/.test(document.querySelector(".vfd-w")?.textContent ?? "")`));
  assert.ok(!/ops@example.com/.test(await words(".vfd-l")));
  await run(`(globalThis.__vault.askSaid = ${J({ secrets: [login("OPS_LOGIN", "Operations")] })}, true)`);
  await world({ lock: false });
  assert.ok(await until(`/ops@example.com/.test(document.querySelector(".vfd-l")?.textContent ?? "")`), "read again");
  assert.ok(!(await has(".vfd-w")));
});

test("a phone's five tabs stand on one line, all in sight, and its first entry above the fold", async () => {
  for (const dir of ["ltr", "rtl"]) {
    await open({ dir }, 390, 844);
    const at = await run(`(() => { const s = document.querySelector(".vt-tabs"); const t = [...s.children].map((x) => x.getBoundingClientRect()); return { rows: new Set(t.map((b) => Math.round(b.top))).size, cut: t.some((b) => b.left < 0 || b.right > innerWidth), page: document.documentElement.scrollWidth - document.documentElement.clientWidth, first: Math.round(document.querySelector(".vt-r").getBoundingClientRect().top) }; })()`);
    assert.deepEqual([at.rows, at.cut, at.page], [1, false, 0], dir);
    assert.ok(at.first < 422, `the first entry is in the upper half of the screen: ${at.first}`);
  }
});

test("at a tablet's width no name is cut: a source gives up where it syncs from and when", async () => {
  for (const [query, sel] of [[{ tab: "sources" }, ".vt-table-src .vt-name-n"], [OWN, ".vt-table .vt-name-n"], [{ path: "apw/stripe-0" }, ".vt-stat-t"], [{ path: "1p/github" }, ".vt-stat-t"]]) {
    // Settings beside its list on an iPad held upright: a pane 500 wide.
    await open(query, 610, 900);
    const cut = await run(`[...document.querySelectorAll(${J(sel)})].filter((n) => n.scrollWidth > n.clientWidth + 1).map((n) => n.textContent.trim() + " " + n.clientWidth)`);
    assert.ok(await run(`document.querySelectorAll(${J(sel)}).length`), sel);
    assert.deepEqual(cut, [], JSON.stringify(query));
  }
});

// ---- VS-3R r2 (Review 1 #54993): the hub answers late, as a real one does ----

const LATE = "150";
const SECRET = ["new", "pass", "1"].join("-");

test("P1-1: a login saved closes its sheet, and so does a credential, however late the hub answers", async () => {
  await open({ path: "GITHUB_LOGIN", edit: "1", delay: LATE });
  await click(".vt-edit textarea");
  await type(SECRET);
  assert.ok(await pressWords(".vt-edit", "Save"));
  assert.ok(await until(`document.querySelector(".vt-edit .u-btn.pri")?.textContent.trim() === "Saving"`), "it waits for the answer");
  assert.ok(await gone(".vt-edit"), "and is gone once it comes");
  assert.equal((await sent("secret.save")).length, 1);
  assert.ok(await toastSays("GitHub saved"), "a login kept by hand says so too");

  await open({ src: "vs_bw01", cred: "1", delay: LATE });
  await run(`(() => { const c = document.querySelector("#vt-cred-client_id"); c.focus(); return true; })()`);
  await type("user.lab");
  for (const k of ["client_secret", "master_password"]) {
    await click(`.vt-cred [data-key="${k}"] textarea`);
    await type(SECRET);
  }
  assert.ok(await pressWords(".vt-cred", "Save"));
  assert.ok(await gone(".vt-cred"), "the credential's sheet too");
  assert.deepEqual(Object.keys((await sent("vault.source_update"))[0]).sort(), ["credential", "id"]);
});

test("a source whose sign-in was refused never says Synced for an edit: a rename leaves it to its credential, a new one to a sync", async () => {
  const head = () => run(`[document.querySelector(".vt-health").dataset.health, document.querySelector(".vt-health").textContent.trim(), document.querySelector(".vt-health").classList.contains("fault"), document.querySelector(".vt-head-a .u-btn.pri").textContent.trim()].join("|")`);
  await open({ src: "vs_bw01" });
  assert.equal(await head(), "halted|Sign-in refused|true|Update credential");
  await run(`[...document.querySelectorAll('[data-vault="source-connection"] button')].find((b) => b.textContent.includes("Family Vaultwarden")).click()`);
  assert.ok(await until(`document.querySelector(".u-sheet input")?.value === "Family Vaultwarden"`));
  await run(`document.querySelector(".u-sheet input").select()`);
  await type("Home vault");
  assert.ok(await pressWords(".u-sheet", "Save"));
  assert.ok(await until(`globalThis.__vault.workspace.vault_sources.find((s) => s.id === "vs_bw01").label === "Home vault"`), "its row is in");
  assert.equal(await head(), "halted|Sign-in refused|true|Update credential", "as refused as it was");

  await open({ src: "vs_bw01", cred: "1" });
  await run(`(() => { const c = document.querySelector("#vt-cred-client_id"); c.focus(); return true; })()`);
  await type("user.lab");
  for (const k of ["client_secret", "master_password"]) {
    await click(`.vt-cred [data-key="${k}"] textarea`);
    await type(SECRET);
  }
  assert.ok(await pressWords(".vt-cred", "Save"));
  assert.ok(await until(`globalThis.__vault.workspace.vault_sources.find((s) => s.id === "vs_bw01").status.halted === false`), "its hold is lifted");
  assert.ok(await until(`document.querySelector(".vt-health").dataset.health === "failing"`));
  assert.equal(await head(), "failing|Sign-in refused|true|Sync now", "not Synced before a sync says so");
});

test("P1-2: a mass removal held is said, and no sync goes out before the owner has read what goes", async () => {
  // As the hub leaves it: pulled well, not halted, no failure, its code alone.
  await open({ tab: "sources", held: "1" });
  assert.match(await words('[data-source="vs_1p01"] .vt-c-st'), /Mass removal held/, "never Synced");
  await open({ need: "none", held: "1" });
  await open({ src: "vs_1p01", held: "1", delay: LATE });
  assert.match(await words(".vt-health"), /Mass removal held/);
  assert.match(await words('[data-vault="held"]'), /Most logins missing from its last sync.*None removed from Pill/);
  await click(".vt-sync-b");
  assert.ok(await until(`!!document.querySelector(".u-confirm")`), "asked first");
  assert.match(await words(".u-confirm"), /318 logins.*stop working now and are deleted after 7\s+days/);
  assert.ok(await pressWords(".u-confirm", "Keep them"));
  assert.ok(await gone(".u-confirm"));
  assert.deepEqual(await sent("vault.source_sync"), [], "kept: nothing was sent");
  await click('[data-vault="held"] .vt-strip-b');
  assert.ok(await until(`!!document.querySelector(".u-confirm")`), "Review asks the same");
  assert.ok(await pressWords(".u-confirm", "Sync and remove"));
  await until(`globalThis.__vault.sent.some(([c]) => c === "vault.source_sync")`);
  assert.deepEqual(await sent("vault.source_sync"), [{ id: "vs_1p01", mode: "both", allow_mass: true }]);
  assert.ok(await toastSays("6 pulled, 312 removed"), "what left the vault is said");
  // A source with nothing held syncs at a press, and never says a removal may go through.
  await open({ src: "vs_1p01" });
  await click(".vt-sync-b");
  await until(`globalThis.__vault.sent.some(([c]) => c === "vault.source_sync")`);
  assert.deepEqual(await sent("vault.source_sync"), [{ id: "vs_1p01", mode: "both" }]);
});

test("a vault its manager opens no more is settled on its source's page: its logins let go by name, or its name taken out of the filter", async () => {
  const LOST = 'section[data-vault="source-lost"]';
  const buttons = () => run(`[...document.querySelectorAll('${LOST} [data-lost] button')].map((b) => [b.textContent.trim(), b.getAttribute("aria-label")])`);
  await open({ src: "vs_1p01" });
  assert.ok(!(await has(LOST)), "none lost: no such section");
  for (const width of [1440, 390]) {
    await open({ src: "vs_pp01", lost: "1" }, width);
    assert.match(await words(".vt-health.fault"), /Vault access changed/, `${width}`);
    assert.deepEqual(await run(`[...document.querySelectorAll('${LOST} [data-lost]')].map((r) => [r.querySelector(".us-row-n").textContent.trim(), /\\d+ logins?/.exec(r.textContent)?.[0]])`), [["Home", "2 logins"], ["Unnamed vault", "1 login"]], `${width}`);
    assert.deepEqual(await buttons(), [["Remove logins", "Remove logins from Home"], ["Remove login", "Remove login from Unnamed vault"]], `${width}`);
    // Syncing again would only find them lost again: the page's own button, and no louder than the rest.
    assert.ok(!(await has(".vt-sync-b.pri")) && (await has(".vt-sync-b")), `${width}`);
    assert.ok(await run("document.documentElement.scrollWidth <= innerWidth + 1"), `${width}: never sideways`);
    await click(`${LOST} [data-lost="Home"] button`);
    assert.ok(await until(`!!document.querySelector(".u-confirm")`), `${width}: asked first`);
    assert.match(await words(".u-confirm"), /Remove logins from Home\?.*Its 2 logins stop working now and are deleted after 7\s+days/, `${width}`);
    assert.ok(await pressWords(".u-confirm", "Keep them"));
    assert.ok(await gone(".u-confirm"));
    assert.deepEqual(await sent("vault.source_sync"), [], `${width}: kept, nothing sent`);
    await click(`${LOST} [data-lost="Home"] button`);
    await until(`!!document.querySelector(".u-confirm")`);
    assert.ok(await pressWords(".u-confirm", "Remove logins"));
    await until(`globalThis.__vault.sent.some(([c]) => c === "vault.source_sync")`);
    assert.deepEqual(await sent("vault.source_sync"), [{ id: "vs_pp01", mode: "both", gone_vaults: ["vHome"] }], `${width}: that vault alone, never every login missing`);
    assert.ok(await toastSays("2 removed"), `${width}: what went is said, not that another is lost still`);
  }
  // One login is spoken of as one, and a vault with no name is not called by that.
  await open({ src: "vs_pp01", lost: "1" });
  await click(`${LOST} [data-lost=""] button`);
  assert.ok(await until(`!!document.querySelector(".u-confirm")`));
  assert.match(await words(".u-confirm"), /Remove login from this vault\?.*Its login stops working now and is deleted after 7\s+days/);
  assert.deepEqual(await run(`[...document.querySelectorAll(".u-confirm button")].map((b) => b.textContent.trim()).filter(Boolean).sort()`), ["Keep it", "Remove login"]);
  assert.ok(await pressWords(".u-confirm", "Keep it"));
  // Update credential stands in the section, and not in the menu as well.
  await click(".vt-more-b");
  assert.ok(await until(`[...document.querySelectorAll("[role=menuitem]")].some((i) => i.textContent.trim() === "Pause")`));
  assert.deepEqual(await run(`[...document.querySelectorAll("[role=menuitem]")].map((i) => i.textContent.trim())`), ["Pause"]);
  // Sync now says nothing is gone.
  await open({ src: "vs_pp01", lost: "1" });
  await click(".vt-sync-b");
  await until(`globalThis.__vault.sent.some(([c]) => c === "vault.source_sync")`);
  assert.deepEqual(await sent("vault.source_sync"), [{ id: "vs_pp01", mode: "both" }]);
  assert.ok(await toastSays("Vault access changed"));
  // A new token is as near as the removal.
  await run(`[...document.querySelectorAll('${LOST} button')].find((b) => b.textContent.trim() === "Update credential" && b.offsetWidth).click()`);
  assert.ok(await until(`!!document.querySelector(".vt-cred")`), "Update credential opens its sheet");
  // Saved, a sync is what says whether it opens them: the head never says Synced meanwhile.
  await run("(globalThis.__heads = new Set(), globalThis.__headsAt = setInterval(() => globalThis.__heads.add(document.querySelector('.vt-health')?.textContent.trim()), 5), true)");
  await click(".vt-cred textarea");
  await type(SECRET);
  assert.ok(await pressWords(".vt-cred", "Save"));
  assert.ok(await until(`globalThis.__vault.sent.filter(([c]) => c === "vault.source_sync").length === 2`), "it is tried at once");
  assert.deepEqual((await sent("vault.source_sync"))[1], { id: "vs_pp01", mode: "both" }, "and says nothing is gone");
  assert.ok(await until(`document.querySelector(".vt-sync-b")?.getAttribute("aria-busy") !== "true"`));
  assert.deepEqual(await run("(clearInterval(globalThis.__headsAt), [...globalThis.__heads])"), ["Vault access changed"]);

  // Named by the filter: its name goes, the others stay, and then the sync.
  await open({ src: "vs_pp01", lost: "scope", delay: LATE });
  assert.deepEqual(await buttons(), [["Stop syncing", "Stop syncing Home"]]);
  await click(`${LOST} [data-lost="Home"] button`);
  assert.ok(await until(`!!document.querySelector(".u-confirm")`));
  assert.match(await words(".u-confirm"), /Stop syncing Home\?.*Its 2 logins stop working now and are deleted after 7\s+days/);
  assert.ok(await pressWords(".u-confirm", "Stop syncing"));
  assert.ok(await until(`globalThis.__vault.sent.some(([c]) => c === "vault.source_sync")`));
  assert.deepEqual(await run(`globalThis.__vault.sent.filter(([c]) => c.startsWith("vault.source_")).map(([c, a]) => [c, a])`), [
    ["vault.source_update", { id: "vs_pp01", scope: { vaults: ["Work"], allow_domains: [], deny_domains: [] } }],
    ["vault.source_sync", { id: "vs_pp01", mode: "both", gone_vaults: ["vHome"] }],
  ]);
  // The one name there is: without it every vault would sync, so it is only shown where to change it.
  await open({ src: "vs_pp01", lost: "only" });
  assert.deepEqual(await buttons(), [["Change vaults", "Change vaults for Home"]]);
  await click(`${LOST} [data-lost="Home"] button`);
  assert.equal(await run("document.activeElement?.id"), "vt-sc-v-in");
  assert.deepEqual(await run(`globalThis.__vault.sent.filter(([c]) => c.startsWith("vault.source_"))`), []);
  // Another name beside it: still lost, as no sync has said otherwise, and now it can be taken out.
  await type("Work");
  await enter();
  assert.ok(await until(`globalThis.__vault.workspace.vault_sources.find((s) => s.id === "vs_pp01").status.halted === false`), "the premise: the edit lifted the hold");
  assert.deepEqual([await words(".vt-health.fault"), await buttons()], ["Vault access changed", [["Stop syncing", "Stop syncing Home"]]]);
});

test("a lost vault is settled as its filter is by then, beside another lost one, and one only renamed is never let go", async () => {
  const LOST = 'section[data-vault="source-lost"]';
  const buttons = () => run(`[...document.querySelectorAll('${LOST} [data-lost] button')].map((b) => [b.textContent.trim(), b.getAttribute("aria-label")])`);
  const asks = async (name, press) => {
    await click(`${LOST} [data-lost="${name}"] button`);
    assert.ok(await until(`!!document.querySelector(".u-confirm")`), `${name}: asked first`);
    assert.ok(await pressWords(".u-confirm", press));
  };
  const went = () => run(`globalThis.__vault.sent.filter(([c]) => c.startsWith("vault.source_")).map(([c, a]) => [c, a])`);
  // Two of its filter's names lost: one settled is said as what became of it, never as the other's fault.
  await open({ src: "vs_pp01", lost: "two" });
  await asks("Home", "Stop syncing");
  assert.ok(await toastSays("2 removed"));
  assert.ok(!(await toastSaysNow("Vault access changed")) && !(await toastSaysNow("0 pulled")));
  assert.deepEqual((await went()).map(([, a]) => a.scope?.vaults ?? a.gone_vaults), [["Work", "Club"], ["vHome"]]);
  // Every login of it changed here since: none went, each is a conflict to settle, and that is no fault either.
  await open({ src: "vs_pp01", lost: "two" });
  await run(`(globalThis.__vault.outputs["vault.source_sync"] = { kind: "vault_synced", pulled: 0, changed: 0, conflicts: 2, tombstoned: 0, pushed: 0, failed: 0, error: "share_not_found" }, true)`);
  await asks("Home", "Stop syncing");
  assert.ok(await toastSays("2 conflicts"));
  assert.ok(!(await toastSaysNow("Vault access changed")));

  // Asked, and the filter's other name taken out from another screen meanwhile: the last one is never taken out.
  await open({ src: "vs_pp01", lost: "scope" });
  await click(`${LOST} [data-lost="Home"] button`);
  assert.ok(await until(`!!document.querySelector(".u-confirm")`));
  await run(`void globalThis.__vaultSet({ workspace: { ...globalThis.__vault.workspace, vault_sources: globalThis.__vault.workspace.vault_sources.map((s) => (s.id === "vs_pp01" ? { ...s, scope: { vaults: ["home"] } } : s)) } })`);
  assert.ok(await until(`document.querySelector('${LOST} [data-lost="Home"] button')?.textContent.trim() === "Change vaults"`), "the premise: it is the last");
  assert.ok(await pressWords(".u-confirm", "Stop syncing"));
  assert.ok(await gone(".u-confirm"));
  assert.ok(await until(`document.activeElement?.id === "vt-sc-v-in"`), "the filter is what is left to change");
  assert.deepEqual(await went(), [], "no filter emptied, nothing synced");

  // With no login of it here there is nothing to lose, and nothing is asked.
  await open({ src: "vs_pp01", lost: "empty" });
  await click(`${LOST} [data-lost="Old"] button`);
  assert.ok(await until(`globalThis.__vault.sent.some(([c]) => c === "vault.source_sync")`));
  assert.ok(!(await has(".u-confirm")));
  assert.deepEqual(await went(), [
    ["vault.source_update", { id: "vs_pp01", scope: { vaults: ["Work"], allow_domains: [], deny_domains: [] } }],
    ["vault.source_sync", { id: "vs_pp01", mode: "both" }],
  ]);

  // Renamed in its manager: it opens, so only the filter's name for it is to change.
  await open({ src: "vs_pp01", lost: "renamed" });
  assert.match(await words(`${LOST} [data-lost="Home"]`), /Home.*2 logins, Renamed to House/);
  assert.deepEqual(await buttons(), [["Change vaults", "Change vaults for Home"]]);
  assert.match(await words(LOST), /^Needs attention/, "never said to be one that can't be opened");
  assert.ok(!/Update credential/.test(await words(LOST)), "nor mended by a credential");
  await click(`${LOST} [data-lost="Home"] button`);
  assert.equal(await run("document.activeElement?.id"), "vt-sc-v-in");
  // One no id tells from another is not to be let go by itself.
  await open({ src: "vs_pp01", lost: "bare" });
  assert.deepEqual([await buttons(), /Update credential/.test(await words(LOST))], [[], true]);
});

test("a source with logins the hub could not read never says Synced: its page, the Sources tab, the strip and Sync now say how many", async () => {
  const HEAD = ".vt-health.fault", CELL = '[data-source="vs_1p01"] .vt-c-st.fault', STRIP = '[data-vault="attention"]';
  // As the hub leaves it: pulled well, not halted, no failure, its code alone. With none it lists as not read, it may be the vault.
  for (const [n, says] of [["1", "1 login can't be read"], ["3", "3 logins can't be read"], ["0", "Pill Vault can't be read"]]) {
    await open({ tab: "sources", unread: n });
    assert.ok(await until(`document.querySelector(${J(CELL)})?.textContent === ${J(says)}`), `${n}: the Sources tab: ${await words('[data-source="vs_1p01"]')}`);
    await open({ tab: "sources", unread: n }, 390);
    assert.ok(await until(`document.querySelector('[data-source="vs_1p01"]')?.textContent.includes(${J(says)})`), `${n}: on a phone: ${await words('[data-source="vs_1p01"]')}`);
    assert.deepEqual(await run(`[...document.querySelectorAll('[data-source="vs_1p01"] :is(.us-row-n, .us-row-v)')].filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.textContent)`), [], `${n}: on a phone neither its name nor its words are cut`);
    await open({ need: "1p", unread: n });
    assert.ok(await until(`document.querySelector(${J(`${STRIP} .vt-strip-s.fault`)})?.textContent === ${J(says)}`), `${n}: the strip: ${await words(STRIP)}`);
    assert.equal(await words(`${STRIP} .vt-strip-b`), "Review");
    await open({ src: "vs_1p01", unread: n });
    assert.ok(await until(`document.querySelector(${J(HEAD)})?.textContent === ${J(says)}`), `${n}: its page: ${await words(".vt-health")}`);
    assert.ok(await has('[data-vault="source-conflicts"]'), "a login changed on both sides is still there to settle");
    await click(".vt-sync-b");
    assert.ok(await toastSays(says), `${n}: Sync now`);
    assert.ok(!(await toastSaysNow("Sync error")), `${n}: never the general words`);
  }
  // Before the list is in nothing is said, neither the general words nor Synced; then how many. The line down, the general ones.
  for (const [query, at] of [[{ need: "1p" }, `${STRIP} .vt-strip-s.fault`], [{ tab: "sources" }, CELL], [{ src: "vs_1p01" }, HEAD]]) {
    await open({ ...query, unread: "3", offline: "1" });
    assert.equal(await run(`document.querySelector(${J(at)})?.textContent`), "\u00a0", `${at}: nothing said yet`);
    const high = await run(`document.querySelector(${J(at)}).getBoundingClientRect().height`);
    await run("void globalThis.__vaultLine()");
    assert.ok(await until(`document.querySelector(${J(at)})?.textContent === "3 logins can't be read"`), `${at}: ${await words(at)}`);
    assert.equal(await run(`document.querySelector(${J(at)}).getBoundingClientRect().height`), high, `${at}: its line does not move`);
    await open({ ...query, unread: "3", offline: "1", line: "offline" });
    assert.ok(await until(`document.querySelector(${J(at)})?.textContent === "Pill Vault can't be read"`), `${at}, no line: ${await words(at)}`);
  }
  // Once the general words are said they stand till the list is in: never blank between the line coming back and that.
  for (const [query, at] of [[{ need: "1p" }, `${STRIP} .vt-strip-s.fault`], [{ tab: "sources" }, CELL], [{ src: "vs_1p01" }, HEAD]]) {
    await open({ ...query, unread: "3", offline: "1", line: "offline" });
    assert.ok(await until(`document.querySelector(${J(at)})?.textContent === "Pill Vault can't be read"`), `${at}: the premise`);
    await run(`(() => { const r = globalThis.__vault.reads, was = r["secrets.list"]; r["secrets.list"] = (a) => new Promise((ok) => setTimeout(() => ok(was(a)), 400)); const said = (globalThis.__said = []); const look = () => { const x = document.querySelector(${J(at)})?.textContent ?? "gone"; if (said.at(-1) !== x) said.push(x); requestAnimationFrame(look); }; look(); return true; })()`);
    await world({ line: "open" });
    await run("void globalThis.__vaultLine()");
    assert.ok(await until(`document.querySelector(${J(at)})?.textContent === "3 logins can't be read"`), `${at}: ${await words(at)}`);
    // The page says it a frame before the watch above sees it.
    await until("globalThis.__said.length > 1");
    assert.deepEqual(await run("globalThis.__said"), ["Pill Vault can't be read", "3 logins can't be read"], `${at}: nothing between`);
  }
  // The list refused: the general words too.
  await open({ need: "1p", unread: "3", fault: "1" });
  assert.ok(await until(`document.querySelector(${J(`${STRIP} .vt-strip-s.fault`)})?.textContent === "Pill Vault can't be read"`), `refused: ${await words(STRIP)}`);
  // Found by the very sync asked for: counted as that sync leaves the list, not as it was before.
  await open({ src: "vs_1p01", unread: "late", n: "2", delay: "60" });
  assert.ok(!(await words(".vt-health")).includes("read"), "the premise: nothing known yet");
  await click(".vt-sync-b");
  assert.ok(await toastSays("2 logins can't be read"), "the toast counts what this sync found");
});

test("a change its manager refused hides no login not read: the head says the one, a strip under it the other once it is given up on", async () => {
  const HEAD = `JSON.stringify([...document.querySelectorAll(".vt-health.fault")].map((e) => e.textContent.trim()))`;
  const STRIP = '[data-vault="source-beside"]', SAYS = "1 login can't be read", ONE = J([SAYS]);
  const strip = () => run(`((s) => s && [s.querySelector(".vt-strip-n").textContent, s.querySelector(".vt-strip-s.fault").textContent, s.querySelectorAll("button").length])(document.querySelector(${J(STRIP)}))`);
  await open({ need: "1p", unread: "1", beside: "op_edit_unsafe_passkeys" });
  assert.ok(await until(`document.querySelector('[data-vault="attention"] .vt-strip-s.fault')?.textContent === ${J(SAYS)}`), `the strip: ${await words('[data-vault="attention"]')}`);
  await open({ tab: "sources", unread: "1", beside: "op_edit_unsafe_passkeys" });
  assert.ok(await until(`document.querySelector('[data-source="vs_1p01"] .vt-c-st.fault')?.textContent === ${J(SAYS)}`), `the Sources tab: ${await words('[data-source="vs_1p01"]')}`);
  for (const width of [1440, 834, 390]) {
    await open({ src: "vs_1p01", unread: "1", beside: "op_edit_unsafe_passkeys" }, width);
    assert.ok(await until(`${HEAD} === ${J(ONE)}`), `${width}: ${await run(HEAD)}`);
    assert.deepEqual(await strip(), ["1 change not sent", "Edit could remove a passkey", 0], `${width}`);
    const seen = await run(`(() => { const s = document.querySelector(${J(STRIP)}), r = s.getBoundingClientRect(); return { cut: [...s.querySelectorAll("span")].some((e) => e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).display !== "inline"), under: r.top >= document.querySelector(".vt-head").getBoundingClientRect().bottom, over: r.bottom <= document.querySelector(".vt-stats").getBoundingClientRect().top }; })()`);
    assert.deepEqual(seen, { cut: false, under: true, over: true }, `${width}: whole, between the head and the figures`);
    assert.ok((await words(".vt-stats")).includes("Not sent"), `${width}: and how many were not sent`);
    assert.ok(await run("document.documentElement.scrollWidth <= innerWidth + 1"), `${width}: nothing runs off the page`);
    // Still tried again, it is among those that wait.
    await open({ src: "vs_1p01", unread: "1", beside: "needs_permission", tried: "1" }, width);
    assert.ok(await until(`${HEAD} === ${J(ONE)}`), `${width}, tried again: ${await run(HEAD)}`);
    assert.ok(!(await has(STRIP)), `${width}: no strip while it is tried again`);
    assert.ok((await words(".vt-stats")).includes("Pending3"), `${width}: ${await words(".vt-stats")}`);
  }
  // With nothing beside it, once.
  await open({ src: "vs_1p01", unread: "1" });
  assert.ok(await until(`${HEAD} === ${J(ONE)}`), await run(HEAD));
  assert.ok(!(await has(STRIP)));
  // Its machine away is said; one back since is not said to be offline.
  const [BACK, AWAY] = ["nod_01M90GF409V5KE71TTKBFF69GW", "nod_01M9LAB0STUD10L1NUX0000001"];
  const now = (change) => run(`void globalThis.__vaultSet({ workspace: { ...globalThis.__vault.workspace, vault_sources: globalThis.__vault.workspace.vault_sources.map((s) => (s.id === "vs_kpx01" ? { ...s, ...${J(change)}, status: { ...s.status, unread: true, last_error_code: "machine_away" } } : s)) } })`);
  await open({ src: "vs_kpx01" });
  await now({ machine_pool: [AWAY] });
  assert.ok(await until(`!!document.querySelector(${J(STRIP)})`), "its machine is away");
  assert.deepEqual(await strip(), ["Behind", "Machine offline", 0]);
  await now({ machine_pool: [AWAY, BACK] });
  assert.ok(await gone(STRIP), "one of them is back");
  assert.ok(await has(".vt-health.fault"), "and what is not read is told still");
});

test("the vault's list is read again once a source says something of it cannot be read, all else of it as it was", async () => {
  await open({ src: "vs_1p01" });
  await run(`(() => { const r = globalThis.__vault.reads, was = r["secrets.list"]; globalThis.__lists = 0; r["secrets.list"] = (a) => (globalThis.__lists++, was(a)); return true; })()`);
  const set = (unread) => run(`void globalThis.__vaultSet({ workspace: { ...globalThis.__vault.workspace, vault_sources: globalThis.__vault.workspace.vault_sources.map((s) => (s.id === "vs_1p01" ? { ...s, status: { ...s.status, unread: ${unread} } } : s)) } })`);
  await set(false);
  await sleep(300);
  assert.equal(await run("globalThis.__lists"), 0, "the premise: nothing changed, nothing read");
  for (const [n, unread] of [[1, true], [2, false]]) {
    await set(unread);
    assert.ok(await until(`globalThis.__lists === ${n}`), `unread ${unread}: ${await run("globalThis.__lists")} reads`);
  }
});

test("a source's page lists the logins it counts as not read, one of no known source with them, and each opens its own page", async () => {
  const LIST = 'section[data-vault="source-unread"]';
  const names = () => run(`[...document.querySelectorAll('${LIST} [data-unread]')].map((x) => x.dataset.unread)`);
  /** The lab's `names` told with no source, and with their manager's name alone. */
  const lose = (names) => run(`(() => { const r = globalThis.__vault.reads, was = r["secrets.list"], names = ${J(names)}; r["secrets.list"] = (a) => { const out = was(a); return out.secrets ? { ...out, secrets: out.secrets.map((e) => { if (!names.includes(e.name)) return e; const { source_id, sync_state, synced_at, ...rest } = e; return { ...rest, provenance_unread: true, read_only: true }; }) } : out; }; return globalThis.__vaultAgain().then(() => true); })()`);
  await open({ src: "vs_1p01" });
  assert.ok(!(await has(LIST)), "none: no such section");
  for (const width of [1440, 390]) {
    await open({ src: "vs_1p01", kept: "1", unread: "2" }, width);
    assert.ok(await until(`document.querySelectorAll('${LIST} [data-unread]').length === 2`), `${width}: ${J(await names())}`);
    const [first] = await names();
    // Another manager's, its source not known, is never this one's; this one's is, and both places count it.
    await lose(["kpx/print-server", "1p/github"]);
    assert.ok(await until(`document.querySelector(".vt-health.fault")?.textContent === "3 logins can't be read"`), `${width}: the head counts it: ${await words(".vt-health")}`);
    const listed = await names();
    assert.equal(listed.length, 3, `${width}: as many as the head says`);
    assert.ok(listed.includes("1p/github") && listed.every((x) => x.startsWith("1p/")), `${width}: ${J(listed)}`);
    assert.equal(await words(`${LIST} h2, ${LIST} h3`), "Can't be read", `${width}: its title`);
    const row = await run(`(() => { const li = document.querySelector('${LIST} [data-unread="1p/github"]'); return { mark: !!li.querySelector(".us-row-l svg, .us-row-l img, .us-row-l > *"), name: li.querySelector(".us-row-n").textContent.trim(), line: li.textContent.includes("ops-admin@example.com"), key: li.querySelector("button").dataset.detailKey, cut: [...li.querySelectorAll(".us-row-n")].some((e) => e.scrollWidth > e.clientWidth + 1) }; })()`);
    assert.deepEqual(row, { mark: true, name: "GitHub", line: true, key: "vault:1p/github", cut: false }, `${width}`);
    // Where Conflicts stands, or right after it, and before Sync.
    const order = await run(`[...document.querySelectorAll(".vt-col section[data-vault]")].map((s) => s.dataset.vault)`);
    assert.equal(order.indexOf("source-sync"), order.indexOf("source-unread") + 1, `${width}: ${J(order)}`);
    // The vault read again (as opening a login does) keeps the keyboard on its row, what the row says new with it.
    const ROW = `document.querySelector('${LIST} [data-unread="1p/github"] button')`;
    await run(`(globalThis.__row = ${ROW}, globalThis.__row.focus(), true)`);
    await run(`(() => { const r = globalThis.__vault.reads, was = r["secrets.list"]; r["secrets.list"] = (a) => { const out = was(a); return out.secrets ? { ...out, secrets: out.secrets.map((e) => (e.name === "1p/github" ? { ...e, meta: { ...e.meta, username: "new-admin@example.com" } } : { ...e })) } : out; }; return globalThis.__vaultAgain().then(() => true); })()`);
    assert.ok(await until(`${ROW}?.textContent.includes("new-admin@example.com")`), `${width}: read again: ${await words(LIST)}`);
    assert.equal(await run(`document.activeElement === globalThis.__row && globalThis.__row.isConnected`), true, `${width}: its row keeps the keyboard`);
    await run(`document.querySelector('${LIST} [data-unread=${J(first)}] button').click()`);
    assert.deepEqual((await wentTo()).at(-1), ["vault", [first]], `${width}: it opens its page`);
  }
  // Beside a login changed on both sides: conflicts first, with their Resolve.
  await open({ src: "vs_1p01", unread: "1" });
  assert.ok(await until(`!!document.querySelector('${LIST}')`));
  const order = await run(`[...document.querySelectorAll(".vt-col section[data-vault]")].map((s) => s.dataset.vault)`);
  assert.deepEqual(order.slice(0, 3), ["source-conflicts", "source-unread", "source-sync"]);
});

const RETAKE = "vault.item_retake";
const STRIP_UNREAD = '[data-vault="unread"]';
/** What the lab's hub answers the next ones with, in order; the last stands. */
const retakes = (...outs) => run(`(() => { const outs = ${J(outs)}; globalThis.__vault.outputs[${J(RETAKE)}] = ({ name }) => { const out = outs.length > 1 ? outs.shift() : outs[0]; if (out.outcome === "removed") (globalThis.__vault.deleted ??= []).push(name); return { kind: "vault_item_retaken", name, ...out }; }; return true; })()`);
/** The names of Work 1Password's logins the lab cannot read. */
const unreadNames = async () => {
  await open({ src: "vs_1p01", unread: "2", retake: "1" });
  assert.ok(await until(`document.querySelectorAll("[data-unread]").length === 2`));
  return run(`[...document.querySelectorAll("[data-unread]")].map((x) => x.dataset.unread)`);
};

test("a login that can't be read is synced again from its page and its source's, and its access stays", async () => {
  const [first, second] = await unreadNames();
  for (const width of [1440, 834, 390]) {
    // From its source's page: its row's own button, beside the press that opens it, and it alone is taken.
    await open({ src: "vs_1p01", unread: "2", retake: "1", delay: "3000" }, width); // out for longer than the presses below take on a slow machine
    assert.ok(await until(`document.querySelectorAll("[data-unread] .vt-retake").length === 2`), `${width}: a button each`);
    const row = `[data-unread=${J(first)}]`;
    const seen = await run(`(() => { const li = document.querySelector(${J(row)}), [open, again] = li.querySelectorAll("button"), a = open.getBoundingClientRect(), b = again.getBoundingClientRect(); return { key: open.dataset.detailKey, label: /^Sync .+ again$/.test(again.getAttribute("aria-label")), apart: b.left >= a.right - 1, inside: b.right <= li.getBoundingClientRect().right + 1, one: b.height < 48 && again.scrollWidth <= again.clientWidth + 1, chevron: !!open.querySelector(".us-row-e .ic") }; })()`);
    assert.deepEqual(seen, { key: `vault:${first}`, label: true, apart: true, inside: true, one: true, chevron: false }, `${width}`);
    assert.ok(await run("document.documentElement.scrollWidth <= innerWidth + 1"), `${width}: nothing runs off the page`);
    await click(`${row} .vt-retake`);
    assert.equal(await words(`${row} .vt-retake`), "Syncing", `${width}: while it is out`);
    assert.equal(await run(`(() => { const b = document.querySelector('[data-unread=${J(second)}] .vt-retake'); b.click(); return b.getAttribute("aria-disabled"); })()`), "true", `${width}: still out`);
    assert.ok(await toastSays("synced again"), `${width}: said`);
    assert.ok(await gone(row), `${width}: no longer among them`);
    assert.ok(await has(`[data-unread=${J(second)}]`), `${width}: the other still is`);
    assert.deepEqual(await sent(RETAKE), [{ name: first }], `${width}: one at a time, and nothing agreed to unasked`);
    assert.deepEqual(await wentTo(), [], `${width}: the page stays`);
    // From its own page.
    await open({ path: first, unread: "2", retake: "1" }, width);
    assert.ok(await until(`!!document.querySelector(${J(STRIP_UNREAD)})`), `${width}: its strip`);
    assert.deepEqual(await run(`[...document.querySelectorAll(${J(`${STRIP_UNREAD} .vt-strip-t > span, ${STRIP_UNREAD} button`)})].map((x) => x.textContent.trim())`), ["Can't be read", "Sync it again from 1Password", "Sync again"], `${width}`);
    assert.ok(await run("document.documentElement.scrollWidth <= innerWidth + 1"), `${width}: nothing runs off its page`);
    await click(`${STRIP_UNREAD} .vt-retake`);
    assert.ok(await gone(STRIP_UNREAD), `${width}: read again`);
    assert.ok(await toastSays("synced again"), `${width}`);
    assert.deepEqual(await sent("secret.set_policy"), [], `${width}: its access is not touched`);
  }
});

test("a login's strip stands as far from its head as its facts from it, its main button read on its own fill, in Dark and in Light", async () => {
  const [first] = await unreadNames();
  for (const mode of ["ink", "paper"]) for (const width of [1440, 834, 390]) for (const [query, sel] of [[{ path: first, unread: "2", retake: "1" }, `${STRIP_UNREAD} .vt-retake`], [{ path: "1p/github" }, '[data-vault="conflict"] .vt-resolve']]) {
    await open({ ...query, mode }, width);
    assert.ok(await until(`!!document.querySelector(${J(sel)})`), `${mode} ${width}: ${sel}`);
    const ratio = await run(`(() => { const c = getComputedStyle(document.querySelector(${J(sel)})), lum = (v) => { const [r, g, b] = v.match(/[\\d.]+/g).map((n) => ((n /= 255) <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; }, [hi, lo] = [lum(c.color), lum(c.backgroundColor)].sort((a, b) => b - a); return (hi + 0.05) / (lo + 0.05); })()`);
    assert.ok(ratio >= 4.5, `${mode} ${width}: ${sel} at ${ratio.toFixed(2)}:1`);
    const [above, below] = await run(`(() => { const at = (s) => document.querySelector(s).getBoundingClientRect(), strip = document.querySelector(${J(sel)}).closest(".vt-strip").getBoundingClientRect(); return [strip.top - at('[data-vault="entry-head"]').bottom, at('[data-vault="facts"]').top - strip.bottom]; })()`);
    assert.ok(Math.abs(above - below) <= 1, `${mode} ${width}: ${sel}, ${above} above and ${below} below`);
  }
});

test("syncing a login again asks first where a change or the login itself may be lost, and says why where it could not", async () => {
  const [name] = await unreadNames();
  const title = () => words(".u-confirm h2");
  const start = async (...outs) => {
    await open({ path: name, unread: "2", retake: "1", delay: LATE });
    await retakes(...outs);
    await click(`${STRIP_UNREAD} .vt-retake`);
  };
  // A change made here, then no login there: two questions, each agreed to by its own press.
  await start({ outcome: "change_may_be_lost" }, { outcome: "not_found" }, { outcome: "removed" });
  assert.ok(await until(`!!document.querySelector(".u-confirm")`));
  assert.match(await title(), /^Sync .+ again\?$/);
  assert.match(await words(".u-confirm .u-sheet-d"), /^A change made in Pill may not have reached 1Password\. .*may be lost\.$/);
  assert.deepEqual(await sent(RETAKE), [{ name }], "nothing agreed to yet");
  assert.ok(await pressWords(".u-confirm", "Sync again"));
  assert.ok(await until(`document.querySelector(".u-confirm h2")?.textContent.startsWith("Remove ")`), await title());
  assert.match(await words(".u-confirm .u-sheet-d"), /couldn't match it to a login in 1Password\. .*permissions.*Nothing changes in 1Password\.$/);
  assert.ok(await pressWords(".u-confirm", "Remove from Pill"));
  assert.ok(await toastSays("removed from Pill"));
  assert.deepEqual(await sent(RETAKE), [{ name }, { name, agreed: "change" }, { name, agreed: "not_found" }]);
  assert.deepEqual((await wentTo())[0], ["vault", []], "its page is gone with it");
  // Not agreed to: nothing more is sent, and it can be asked for again.
  await start({ outcome: "change_may_be_lost" });
  assert.ok(await until(`!!document.querySelector(".u-confirm")`));
  assert.ok(await pressWords(".u-confirm", "Cancel"));
  assert.ok(await gone(".u-confirm"));
  assert.equal((await sent(RETAKE)).length, 1);
  assert.equal(await run(`document.querySelector(${J(`${STRIP_UNREAD} .vt-retake`)}).getAttribute("aria-disabled")`), null);
  // Cancelled once agreed to, while that is out: its dialog goes, and no second press goes beside the first.
  await start({ outcome: "change_may_be_lost" }, { outcome: "taken" });
  assert.ok(await until(`!!document.querySelector(".u-confirm")`));
  await run("void (globalThis.__vault.delay = 3000)"); // out for longer than the presses below take on a slow machine
  assert.ok(await pressWords(".u-confirm", "Sync again"));
  assert.ok(await pressWords(".u-confirm", "Cancel"));
  assert.equal(await run(`(() => { const b = document.querySelector(${J(`${STRIP_UNREAD} .vt-retake`)}); b.click(); return b.getAttribute("aria-disabled"); })()`), "true", "still out");
  assert.ok(await toastSays("synced again"), "said all the same");
  assert.ok(await gone(".u-confirm"));
  assert.deepEqual(await sent(RETAKE), [{ name }, { name, agreed: "change" }], "one at a time");
  // Its manager not reached: why, in words, and nothing asked. In the dialog where one is open.
  await start({ outcome: "failed", error: "machine_away" });
  assert.ok(await toastSays("Machine offline"));
  assert.ok(!(await has(".u-confirm")) && (await has(STRIP_UNREAD)));
  await start({ outcome: "change_may_be_lost" }, { outcome: "failed", error: "pull_incomplete" });
  assert.ok(await until(`!!document.querySelector(".u-confirm")`));
  assert.ok(await pressWords(".u-confirm", "Sync again"));
  assert.ok(await until(`document.querySelector(".u-confirm [role=alert]")?.textContent.trim() === "Not every login could be read"`), await words(".u-confirm"));
  // The hub's own fault: its words, less what it puts before them for its logs.
  await open({ path: name, unread: "2", retake: "1" });
  await run(`globalThis.__vault.refuse[${J(RETAKE)}] = () => "the store failed: the vault is busy", true`);
  await click(`${STRIP_UNREAD} .vt-retake`);
  assert.ok(await toastSays("The vault is busy"));
  // Left while it is out: said, and the person stays where they went.
  await open({ path: name, unread: "2", retake: "1", delay: "600" });
  await retakes({ outcome: "change_may_be_lost" });
  await click(`${STRIP_UNREAD} .vt-retake`);
  await leave("TRAVEL_CARD");
  assert.ok(await toastSays("not synced"));
  assert.ok(!(await has(".u-confirm")));
  assert.deepEqual(await wentTo(), []);
});

test("Sync again is offered only on a hub that has it, and only where a source is left to ask", async () => {
  const [name] = await unreadNames();
  await open({ path: name, unread: "2" });
  assert.ok(await has('[data-vault="entry-head"]'));
  assert.ok(!(await has(STRIP_UNREAD)), "the hub does not say it has it: its page");
  await open({ src: "vs_1p01", unread: "2" });
  assert.ok(await until(`document.querySelectorAll("[data-unread]").length === 2`));
  assert.ok(!(await has(".vt-retake")), "nor its source's");
  // One that is read has none.
  await open({ path: "1p/github", unread: "0", retake: "1" });
  assert.ok((await has('[data-vault="entry-head"]')) && !(await has(STRIP_UNREAD)), "read well");
  // Its source gone: nowhere to ask. Its source not known, one of its manager's is enough.
  const sources = (keep) => run(`void globalThis.__vaultSet({ workspace: { ...globalThis.__vault.workspace, vault_sources: globalThis.__vault.workspace.vault_sources.filter((s) => ${keep}) } })`);
  await open({ path: name, unread: "2", retake: "1" });
  assert.ok(await until(`!!document.querySelector(${J(STRIP_UNREAD)})`));
  await sources(`s.id !== "vs_1p01"`);
  assert.ok(await gone(STRIP_UNREAD), "its source disconnected");
  await open({ path: name, unread: "2", retake: "1" });
  await run(`(() => { const r = globalThis.__vault.reads, was = r["secrets.list"]; r["secrets.list"] = (a) => { const out = was(a); return out.secrets ? { ...out, secrets: out.secrets.map((e) => { const { source_id, ...rest } = e; return e.name === ${J(name)} ? rest : e; }) } : out; }; return globalThis.__vaultAgain().then(() => true); })()`);
  assert.ok(await until(`!!document.querySelector(${J(STRIP_UNREAD)})`), "its source not known");
  await sources(`s.provider !== "onepassword"`);
  assert.ok(await gone(STRIP_UNREAD), "and none of its manager's connected");
});

test("a Disconnect refused for a login that can't be read says why and what lets it through", async () => {
  const hub = readFileSync(new URL("../../../crates/proto/src/vault.rs", import.meta.url), "utf8").match(/KEEP_LOGINS_UNREAD: &str = "([^"]+)"/)[1];
  await open({ src: "vs_1p01", disconnect: "1" });
  await run(`globalThis.__vault.refuse["vault.source_delete"] = (a) => a.keep_items && ${J(hub)}, true`);
  assert.ok(await pressWords(".u-confirm", "Disconnect"));
  const WHY = ".u-confirm [role=alert]";
  assert.ok(await until(`!!document.querySelector(${J(WHY)})`));
  assert.equal(await words(WHY), "Part of a login can't be read, so Pill can't tell if it was already deleted. Nothing was changed. Turn off “Keep its logins in the vault” to disconnect anyway.");
  assert.ok((await words(".u-confirm .vt-keep")).includes("Keep its logins in the vault"), "the switch by its own name");
  await run(`(document.querySelector('.u-confirm .vt-keep [role="switch"], .u-confirm .vt-keep input').click(), true)`);
  assert.ok(await gone(WHY), "done as it says: no longer said");
  assert.ok(await pressWords(".u-confirm", "Disconnect"));
  assert.ok(await until("globalThis.__vault.went.length > 0"));
  assert.deepEqual(await sent("vault.source_delete"), [{ id: "vs_1p01", keep_items: true }, { id: "vs_1p01", keep_items: false }]);
});

test("a source kept where its manager does not run says where it does, and one press moves it there", async () => {
  // Bitwarden runs on the hub alone: from its page.
  await open({ src: "vs_bw01", mis: "vs_bw01", delay: LATE });
  assert.equal(await words(".vt-health"), "Only syncs in the cloud");
  assert.equal(await words(".vt-head-s > span"), "Set to MacBook Pro", "the Mac is where it is kept, never what only syncs in the cloud");
  assert.ok(!(await has(".vt-sync-b")) && !(await has('[data-vault="source-pool"]')), "no sync, and no order of machines, that could not help");
  await click(".vt-more-b");
  assert.ok(await until(`!!document.querySelector('[role="menu"]')`));
  assert.ok(!/Sync now/.test(await words('[role="menu"]')), "nor one under More");
  await key("Escape");
  await click(".vt-move-b");
  assert.ok(await until(`!!document.querySelector('.vt-move [data-vault="move-hub"]')`));
  assert.equal(await words(".vt-move .vt-whose-s"), "From MacBook Pro");
  assert.ok(await pressWords(".vt-move", "Move"));
  assert.ok(await gone(".vt-move [data-to]"));
  assert.deepEqual(await sent("vault.source_update"), [{ id: "vs_bw01", locality: "hub" }]);
  assert.ok(await toastSays("Moved to cloud"));
  assert.ok(await until(`!!document.querySelector(".vt-sync-b")`), "it can be synced now");
  assert.equal(await words(".vt-health"), "Not synced yet");
  assert.deepEqual(await sent("vault.source_sync"), [], "its hub syncs it by itself");

  // Apple Passwords on a Mac alone: from the list's strip, the Mac picked already, the Linux machine never offered.
  await open({ need: "none", mis: "vs_apw01" });
  assert.match(await words('[data-vault="attention"]'), /Only syncs on a Mac/);
  await click(".vt-strip-b");
  assert.ok(await until(`document.querySelectorAll(".vt-move [data-node]").length === 1`));
  await click(".vt-move .vt-pick");
  assert.ok(await pressWords(".vt-move", "Move"));
  assert.match(await words(".vt-move"), /Pick a Mac/, "never to none");
  assert.deepEqual(await sent("vault.source_update"), []);
  await click(".vt-move .vt-pick");
  assert.ok(await pressWords(".vt-move", "Move"));
  await until(`globalThis.__vault.sent.some(([c]) => c === "vault.source_update")`);
  const [apple] = await sent("vault.source_update");
  assert.deepEqual([apple.locality, apple.machine_pool.length, apple.node_settings], ["machine_pool", 1, {}]);
  assert.ok(await gone('[data-vault="attention"]'), "and nothing waits on its owner");

  // KeePassXC needs its file on each machine; one the hub refuses is said, and stays where it was.
  await open({ src: "vs_kpx01", mis: "vs_kpx01" });
  await click(".vt-move-b");
  assert.ok(await until(`!!document.querySelector(".vt-move .vf-in")`));
  assert.ok(await pressWords(".vt-move", "Move"));
  assert.match(await words(".vt-move"), /Required/);
  await click(".vt-move .vf-in");
  await type("~/Archive.kdbx");
  await run(`void (globalThis.__vault.refuse = { "vault.source_update": "no machine of the owner's" })`);
  assert.ok(await pressWords(".vt-move", "Move"));
  assert.ok(await until(`!!document.querySelector('.vt-move [role="alert"]:not([hidden])')?.textContent.trim()`));
  await run(`void (globalThis.__vault.refuse = {})`);
  assert.ok(await pressWords(".vt-move", "Move"));
  assert.ok(await gone(".vt-move [data-to]"));
  const moves = await sent("vault.source_update");
  assert.deepEqual(moves[1].node_settings, { [moves[1].machine_pool[0]]: { database_path: "~/Archive.kdbx" } });

  // With no Mac to move it to, pairing one is the sheet's main button: no Move that cannot be pressed.
  await open({ src: "vs_apw01", mis: "vs_apw01", nomac: "1" });
  await click(".vt-move-b");
  assert.ok(await until(`!!document.querySelector('.vt-move [data-vault="no-machine"]')`));
  assert.deepEqual(await run(`[...document.querySelectorAll(".vt-move .u-sheet-f button, .vt-move .vt-pick button")].map((b) => b.textContent.trim())`), ["Cancel", "Pair a Mac"]);
  assert.ok(await pressWords(".vt-move", "Pair a Mac"));
  assert.ok(await gone(".vt-move [data-to]"));
  assert.match(await run("JSON.stringify(globalThis.__vault.went)"), /"places"/);
  assert.deepEqual(await sent("vault.source_update"), []);
});

test("where a source syncs from is said once in its row, however wide the list", async () => {
  for (const width of [1440, 1000, 834, 700, 610]) {
    await open({ tab: "sources" }, width, 900);
    const said = await run(`[...document.querySelectorAll(".vt-table-src tbody tr")].map((r) => [...r.querySelectorAll(".vt-name-s, .vt-c-from")].filter((x) => x.getClientRects().length).length)`);
    assert.ok(said.length > 1, `${width}: the sources are listed`);
    assert.deepEqual([...new Set(said)], [1], `at ${width}`);
  }
});

/** Whether an entry's More offers to delete it. */
const deletes = async () => {
  if (!(await has(".vt-more-b"))) return false;
  await click(".vt-more-b");
  await until(`document.querySelector(".u-menu-i")`);
  const offered = await has(".u-menu-i.danger");
  await key("Escape");
  await gone(".u-menu-i");
  return offered;
};

test("P1-3: a login kept after its source went is edited here as one made by hand: the hub keeps its code and notes", async () => {
  for (const path of ["bw/old-forum", "bw/wiki", "GITHUB_LOGIN"]) {
    await open({ kept: "1", path });
    assert.ok(await has('[data-vault="entry-head"]'), path);
    assert.ok(await has(".vt-edit-b"), `${path}: Edit`);
    assert.ok(await deletes(), `${path}: the owner's to delete`);
  }
});

test("P2-1: a search keeps to the source and the tab picked, says so, and looks through everything in one press", async () => {
  await open({ source: "vs_kpx01" });
  assert.match(await words(".vt-on"), /Archive\.kdbx/);
  await click("#vt-q");
  await type("travel");
  assert.ok(await until(`document.querySelector('[data-vault="none"]')`), "a card is no item of that source");
  assert.match(await words(".vt-on"), /Archive\.kdbx/, "what holds it back is still there to see");
  assert.ok(await pressWords('[data-vault="none"]', "Search everything"));
  assert.ok(await until(`document.querySelector('.vt-table [data-secret="TRAVEL_CARD"]')`), "found, with what was typed kept");
  assert.equal(await run(`document.querySelector("#vt-q").value`), "travel");
  // Each tab counts what is typed.
  assert.equal(await run(`document.querySelector('.vt-tab[data-tab="passwords"] .vt-tab-n')?.textContent ?? "0"`), "0");
});

test("P2-2: two changes made at once both stand: each is made to the source as the other leaves it", async () => {
  await open({ src: "vs_1p01", delay: "300", echo: "300" });
  await run(`document.querySelector('.vt-fold[data-fold="websites"]').open = true, true`);
  await click("#vt-sc-a-in");
  await type("github.com");
  // The press beside it: the field is left (the website is written), then a vault goes.
  await click('[data-chips="vt-sc-v"] .vt-tk-x');
  assert.ok(await until(`document.querySelector('[data-chips="vt-sc-a"] .vt-tk')?.textContent.trim() === "github.com" && document.querySelectorAll('[data-chips="vt-sc-v"] .vt-tk').length === 1`, 250), "both are drawn before the hub has said a word");
  assert.ok(await until(`globalThis.__vault.sent.filter(([c]) => c === "vault.source_update").length === 2`));
  assert.deepEqual((await sent("vault.source_update")).map((a) => a.scope), [
    { vaults: ["Engineering", "Shared"], allow_domains: ["github.com"], deny_domains: [] },
    { vaults: ["Shared"], allow_domains: ["github.com"], deny_domains: [] },
  ]);
  await sleep(1200);
  assert.equal(await run(`document.querySelectorAll('[data-chips="vt-sc-v"] .vt-tk, [data-chips="vt-sc-a"] .vt-tk').length`), 2, "and once its row is in, nothing has moved");

  await open({ src: "vs_kpx01", delay: "300", echo: "300" });
  const node = (n) => `[data-vault="source-pool"] li[data-node]:nth-child(${n})`;
  await click(`${node(1)} [aria-label$=" down"]`);
  await click(`${node(2)} .u-switch`);
  assert.ok(await until(`globalThis.__vault.sent.filter(([c]) => c === "vault.source_update").length === 2`));
  const [a, b] = await sent("vault.source_update");
  assert.equal(a.machine_pool.length, 2);
  assert.deepEqual(b.machine_pool, [a.machine_pool[0]], "the second is made to the order the first left");
  assert.deepEqual(Object.keys(b.node_settings), b.machine_pool, "with no settings of a machine let go");
});

test("P2-2: a change the hub refuses goes back, and the one after it stands without it", async () => {
  await open({ src: "vs_1p01", delay: "200" });
  await run(`globalThis.__vault.refuse["vault.source_update"] = "Not the owner", true`);
  await run(`[...document.querySelectorAll('[data-seg="schedule"] button')].find((b) => b.textContent.trim() === "Manual").click()`);
  assert.ok(await until(`document.querySelector('[data-seg="schedule"] [aria-checked="true"]').textContent.trim() === "Manual"`), "drawn at once");
  assert.ok(await until(`document.querySelector('[data-seg="schedule"] [aria-checked="true"]').textContent.trim() === "Every 6h"`), "and back once refused");
  assert.ok(await toastSays("Not the owner"));
  // The one after it, made while it was still on its way, is made to the source as it stands: without it.
  await open({ src: "vs_1p01", delay: "900" });
  await run(`globalThis.__vault.refuse["vault.source_update"] = "Not the owner", true`);
  await click('[data-chips="vt-sc-v"] .vt-tk-x');
  await run(`document.querySelector('.vt-fold[data-fold="websites"]').open = true, true`);
  await click("#vt-sc-a-in");
  await type("github.com");
  await enter();
  assert.equal((await sent("vault.source_update")).length, 1, "the second waits for the first's answer");
  assert.ok(await until(`globalThis.__vault.sent.filter(([c]) => c === "vault.source_update").length === 2`));
  await run(`delete globalThis.__vault.refuse["vault.source_update"], true`);
  assert.deepEqual((await sent("vault.source_update"))[1].scope, { vaults: ["Engineering", "Shared"], allow_domains: ["github.com"], deny_domains: [] });
  await sleep(1200);
  assert.deepEqual(await run(`[...document.querySelectorAll('[data-chips="vt-sc-v"] .vt-tk, [data-chips="vt-sc-a"] .vt-tk')].map((t) => t.textContent.trim())`), ["Engineering", "Shared", "github.com"]);
});

test("P2-3: a sheet closes while its answer has not come; with the line down nothing is sent, then or later", async () => {
  // An answer that never comes: Cancel, Close and Escape all still work.
  const never = "600000";
  for (const [query, sheet, act, how] of [
    [{ path: "GITHUB_LOGIN", edit: "1" }, ".vt-edit", "Save", () => pressWords(".vt-edit", "Cancel")],
    [{ src: "vs_kpx01", resolve: "1" }, ".vt-cf", "Push Pill version", () => run(`document.querySelector(".vt-cf .u-sheet-x").click(), true`)],
    [{ wizard: "1", provider: "onepassword", step: "3", fill: "1" }, ".vt-wz", "Connect & Sync", () => key("Escape")],
  ]) {
    await open({ ...query, delay: never });
    if (sheet === ".vt-edit") (await click(".vt-edit textarea"), await type(SECRET));
    assert.ok(await pressWords(sheet, act), act);
    await until(`document.querySelector(${J(`${sheet} [aria-busy="true"]`)})`);
    await how();
    assert.ok(await gone(sheet), `${sheet} closes`);
  }
  for (const [query, sheet, act, name] of [
    [{ path: "GITHUB_LOGIN", edit: "1" }, ".vt-edit", "Save", "secret.save"],
    [{ add: "password", fill: "1" }, ".vt-add", "Save", "secret.save"],
    [{ src: "vs_kpx01", resolve: "1" }, ".vt-cf", "Push Pill version", "vault.conflict_resolve"],
    [{ wizard: "1", provider: "onepassword", step: "3", fill: "1" }, ".vt-wz", "Connect & Sync", "vault.source_add"],
  ]) {
    await open(query);
    if (sheet === ".vt-edit") (await click(".vt-edit textarea"), await type(SECRET));
    if (sheet === ".vt-add") await run(`(() => { const l = document.querySelector("#vt-label"); l.focus(); l.select(); return true; })()`).then(() => type("New forum"));
    await world({ line: "offline" });
    assert.ok(await pressWords(sheet, act), act);
    assert.ok(await until(`document.querySelector(${J(`${sheet} .u-note.fault:not([hidden])`)})?.textContent.includes("Can't reach your hub")`), `${sheet} says why`);
    await world({ line: "open" });
    await sleep(120);
    assert.deepEqual(await sent(name), [], `${name}: not held back to be sent once the line is up`);
    assert.ok(await has(sheet), "and what was typed is still there");
  }
});

test("P2-4: an answer that comes late touches nothing in the sheet opened since", async () => {
  await open({ add: "password", fill: "1", delay: "900" });
  await run(`(() => { const l = document.querySelector("#vt-label"); l.focus(); l.select(); return true; })()`);
  await type("First");
  assert.ok(await pressWords(".vt-add", "Save"));
  await until(`globalThis.__vault.sent.some(([c]) => c === "secret.save")`);
  assert.ok(await pressWords(".vt-add", "Cancel"));
  assert.ok(await gone(".vt-add"));
  await click(".vt-add-b");
  await until(`document.querySelector(".u-menu-i")`);
  await run(`[...document.querySelectorAll(".u-menu-i")].find((x) => x.textContent.trim() === "Password").click()`);
  await until(`document.querySelector(".vt-add #vt-label")`);
  await click("#vt-label");
  await type("Second");
  assert.ok(await toastSays("First saved"), "the first was kept all the same, and says so");
  assert.equal(await run(`document.querySelector("#vt-label")?.value`), "Second", "the second is open, as typed");

  await open({ wizard: "1", provider: "onepassword", step: "3", fill: "1", delay: "900" });
  assert.ok(await pressWords(".vt-wz", "Connect & Sync"));
  await until(`globalThis.__vault.sent.some(([c]) => c === "vault.source_add")`);
  await key("Escape");
  assert.ok(await gone(".vt-wz"));
  await click(".vt-add-b");
  await until(`document.querySelector(".u-menu-i")`);
  await run(`[...document.querySelectorAll(".u-menu-i")].find((x) => x.textContent.trim() === "Password manager").click()`);
  await until(`document.querySelector(".vt-pv-b")`);
  await click('.vt-pv-b[data-provider="keeper"]');
  await click(".vt-wz-sealed textarea");
  await type(SECRET);
  assert.ok(await toastSays("connected"));
  assert.equal(await run(`document.querySelector(".vt-wz-sealed textarea")?.value`), SECRET, "the next one's credential is not emptied");
  assert.equal((await sent("vault.source_sync")).length, 1, "the first is pulled, though its sheet is gone (M3)");
  assert.ok(!/sources/.test(await run("JSON.stringify(globalThis.__vault.went)")), "and never takes the address over");
});

test("a Connect the hub refuses says so on the last step, and empties nothing", async () => {
  await open({ wizard: "1", provider: "onepassword", step: "3", fill: "1", delay: LATE });
  await run(`globalThis.__vault.refuse["vault.source_add"] = "At most 16 password managers", true`);
  assert.ok(await pressWords(".vt-wz", "Connect & Sync"));
  assert.ok(await until(`document.querySelector(".vt-wz .u-note.fault:not([hidden])")?.textContent.includes("At most 16")`));
  assert.ok(await step(3));
  assert.ok(await run(`document.querySelector(".vt-wz-sealed textarea").value.length > 0`), "its token is where it was typed");
  await run(`delete globalThis.__vault.refuse["vault.source_add"], true`);
  assert.ok(await pressWords(".vt-wz", "Connect & Sync"));
  assert.ok(await gone(".vt-wz"), "and a second press is enough");
});

test("P2-5: two versions that read alike say that what differs is sealed", async () => {
  await open({ src: "vs_kpx01", resolve: "1", upstream: "same" });
  assert.equal(await words(".vt-cf-alike"), "Password, code or notes differ");
  await open({ src: "vs_kpx01", resolve: "1", upstream: "1" });
  assert.ok(!(await has(".vt-cf-alike")), "said only where nothing shown differs");
});

const SITE_ROWS = `[...document.querySelectorAll(".vt-cf-kv > div")].filter((d) => d.querySelector("dt").textContent.trim() === "Websites").map((d) => [d.querySelector("dd").textContent.trim(), d.hasAttribute("data-same"), d.hasAttribute("data-diff")])`;
test("r3 P2-B: the two versions are told apart by their whole addresses, whatever the hub keeps as their domains", async () => {
  await open({ src: "vs_kpx01", resolve: "1", upstream: "sub" });
  assert.deepEqual(await run(SITE_ROWS), [["accounts.google.com", true, false], ["accounts.google.com", true, false]], "one subdomain, the same on both sides");
  assert.equal(await words(".vt-cf-alike"), "Password, code or notes differ");
  await open({ src: "vs_kpx01", resolve: "1", upstream: "path" });
  assert.ok(!(await has(".vt-cf-alike")), "the address differs too: never only what is sealed");
  assert.deepEqual(await run(SITE_ROWS), [
    ["https://app.bank.example/, https://online.bank.example/login", false, true],
    ["https://app.bank.example/, https://online.bank.example/signin", false, true],
  ], "and what differs can be read");
});

test("P2-6: nothing is said missing before the workspace's row is in", async () => {
  await open({ src: "vs_1p01", wait: "1" });
  assert.ok(!/Not found/.test(await words(".vt-area")), "a source's page");
  await world({ wait: false });
  assert.ok(await until(`document.querySelector('[data-vault="source-head"]')`));
  await open({ nosources: "1", wait: "1" });
  assert.ok(!(await has('[data-vault="connect"]')), "the list offers nothing yet");
  await world({ wait: false });
  assert.ok(await until(`document.querySelector('[data-vault="connect"]')`));
  await open({ path: "apw/stripe-0", wait: "1" });
  assert.ok(!(await deletes()) && !(await has('[data-vault="access"]')), "a synced login's source is not taken for gone");
  await open({ src: "vs_none" });
  assert.match(await words(".vt-area"), /Not found/, "known to be none, it is said");
});

test("P2-8: Backspace held to clear a word never goes on into the entries kept", async () => {
  await open({ src: "vs_1p01" });
  await click("#vt-sc-v-in");
  await type("ab");
  await key("Backspace");
  for (let i = 0; i < 6; i++) await key("Backspace", { autoRepeat: true });
  assert.equal(await run(`document.querySelectorAll('[data-chips="vt-sc-v"] .vt-tk').length`), 2);
  assert.deepEqual(await sent("vault.source_update"), []);
  await key("Backspace");
  assert.ok(await until(`document.querySelectorAll('[data-chips="vt-sc-v"] .vt-tk').length === 1`), "a press of its own takes one");
});

test("M1: KeePassXC's Edit saves a login whose address is this machine's own, and clears nothing it cannot see", async () => {
  await open({ kept: "1", path: "kpx/print-server", edit: "1" });
  await click('.vt-edit [data-key="password"] textarea');
  await type(SECRET);
  assert.ok(await pressWords(".vt-edit", "Save"));
  assert.ok(await gone(".vt-edit"));
  const value = JSON.parse((await sent("secret.save"))[0].value);
  assert.equal(value.username, "admin");
  assert.deepEqual(value.urls, ["http://localhost:631/admin", "http://printer/"], "as they were");
  assert.ok(!("totp_uri" in value) && !("notes" in value), "a code key left blank is kept, and notes it does not show");
});

test("one source's Resolve lists its own conflicts; a project asked again keeps its card's limit", async () => {
  await open({ need: "none" });
  await run(`(() => { const w = globalThis.__vault; const mine = { source_id: "vs_apw01", provider: "apple_passwords", kind: "password", sync_state: "conflict" }; const at = w.reads["secrets.list"]; w.reads["secrets.list"] = (a) => Promise.resolve(at(a)).then((x) => ({ secrets: [{ name: "apw/a", label: "Conflict A", ...mine }, { name: "apw/b", label: "Conflict B", ...mine }, ...x.secrets] })); const ws = w.workspace; globalThis.__vaultSet({ workspace: { ...ws, vault_sources: ws.vault_sources.map((s) => (s.id === "vs_apw01" ? { ...s, status: { ...s.status, conflict_count: 2 } } : s)) } }); return true; })()`);
  assert.ok(await until(`document.querySelector('[data-vault="attention"]')?.textContent.includes("2 conflicts")`));
  await until(`document.querySelector('[data-secret="apw/a"]')`);
  await click(".vt-strip-b");
  assert.ok(await until(`document.querySelectorAll(".vt-r").length === 2`), "its two, none of the others'");
  assert.match(await words(".vt-on"), /Apple Passwords conflicts/);

  await open({ path: "TRAVEL_CARD" });
  assert.ok(await pressWords(`${ACCESS} [data-project]`, "Ask each time"));
  await until(`globalThis.__vault.sent.some(([c]) => c === "secret.set_policy")`);
  const [grant] = Object.values((await sent("secret.set_policy"))[0].projects);
  assert.deepEqual([grant.mode, grant.max_amount_minor, grant.currency], ["ask_each_time", 20000, "EUR"]);
});

test("every step of Connect stands on its title's own start edge, on a desktop and a phone, whichever way it reads", async () => {
  // The start edge of each thing `sel` draws, from the sheet title's own: 0, or what stands off the line. Words by where
  // they start; anything drawn (a mark's tile, a field, a bar) by its box. Right to left, from the sheet's body: the
  // kit's own head (every sheet's) pads its two ends by hand, 8 apart, and is not this sheet's to move.
  const off = (sel) => run(`(() => { const rtl = document.documentElement.dir === "rtl"; const at = (e) => { const r = document.createRange(); r.selectNodeContents(e); const b = (e.matches("label, span:not(.vt-mk)") ? r : e).getBoundingClientRect(); return rtl ? b.right : b.left; }; const h = document.querySelector(rtl ? ".vt-wz-b" : ".vt-wz .u-sheet-h :is(h1, h2, h3)").getBoundingClientRect(); const t = rtl ? h.right : h.left; return [...document.querySelectorAll(${J(sel)})].filter((e) => e.getClientRects().length).map((e) => [e.textContent.trim().slice(0, 24), Math.round((at(e) - t) * 10) / 10]).filter(([, d]) => Math.abs(d) > 1.5); })()`);
  for (const [w, h] of [[1440, 900], [390, 844]])
    for (const dir of ["ltr", "rtl"]) {
      const at = `${w} ${dir}`;
      // Every manager's mark that is offered, Dashlane's too.
      await open({ wizard: "1", dashlane: "1", dir }, w, h);
      assert.equal(await run(`document.querySelectorAll(".vt-pv-b > .vt-mk").length`), 6);
      assert.deepEqual(await off(".vt-steps, .vt-pv-b > .vt-mk"), [], `step 1, ${at}`);
      for (const provider of ["onepassword", "keepassxc"]) {
        await open({ wizard: "1", provider, step: "2", fill: "1", dir }, w, h);
        assert.deepEqual(await off(".vt-steps, .vt-ways, .vt-wz-connect > .vt-wz-f .vt-wz-l, .vt-wz-sealed > .vt-wz-l"), [], `step 2, ${provider}, ${at}`);
      }
      await open({ wizard: "1", provider: "onepassword", step: "3", fill: "1", dir }, w, h);
      assert.deepEqual(await off(".vt-steps, .vt-wz-sync label, .vt-wz-sync .vf-box, .vt-wz-sync .vt-set-n"), [], `step 3, ${at}`);
    }
});

test("right to left, the arrow keys go the way they point, in Connect's choices as in the tabs", async () => {
  await open({ wizard: "1", provider: "onepassword", step: "2", dir: "rtl" });
  await run(`document.querySelector('.vt-ways [aria-checked="true"]').focus(), true`);
  await key("ArrowLeft");
  assert.ok(await until(`document.querySelector('.vt-ways [aria-checked="true"]').dataset.way === "op_desktop"`));
  await key("ArrowRight");
  assert.ok(await until(`document.querySelector('.vt-ways [aria-checked="true"]').dataset.way === "op_service"`));
});

test("with the line down from the start, the list says so calmly, and fills once it is back", async () => {
  await open({ offline: "1", line: "offline" });
  assert.ok(await until(`document.querySelector('[data-vault="away"]')`));
  assert.match(await words('[data-vault="away"]'), /Can't reach your hub/);
  assert.ok(!(await has('[data-vault="fault"]')), "nothing is wrong with the vault");
  await world({ line: "open" });
  await run("void globalThis.__vaultLine()");
  assert.ok(await until(`document.querySelectorAll(".vt-r").length === 60`));
  assert.ok(!(await has('[data-vault="away"]')));
});

// ---- VS-3R r3 (Review 2 #56186, Audit #56176) ----

const leave = (...to) => run(`void globalThis.__vaultGo(${J(to)})`);
const wentTo = async () => JSON.parse(await run("JSON.stringify(globalThis.__vault.went)"));

test("r3 P2-A: changes still waiting as a source's page is left all stand", async () => {
  // Long enough that the first is still out once the three are made and the page is left, on a slow machine too.
  await open({ src: "vs_1p01", delay: "4000", echo: "100" });
  await run(`document.querySelector('.vt-fold[data-fold="websites"]').open = true, true`);
  await click("#vt-sc-d-in");
  await type("bank.example");
  await enter();
  await run(`[...document.querySelectorAll('[data-seg="schedule"] button')].find((b) => b.textContent.trim() === "Manual").click()`);
  await click('[data-chips="vt-sc-v"] .vt-tk-x');
  await leave();
  assert.ok(await gone('[data-vault="source-head"]'), "the page is left");
  assert.equal((await sent("vault.source_update")).length, 1, "with two of the three still to go");
  assert.ok(await until(`globalThis.__vault.sent.filter(([c]) => c === "vault.source_update").length === 3`, 15_000));
  assert.deepEqual((await sent("vault.source_update")).map(({ id, ...change }) => change), [
    { scope: { vaults: ["Engineering", "Shared"], allow_domains: [], deny_domains: ["bank.example"] } },
    { schedule: { every: "manual" } },
    { scope: { vaults: ["Shared"], allow_domains: [], deny_domains: ["bank.example"] } },
  ]);
  await sleep(4400);
  await leave("sources", "vs_1p01");
  assert.ok(await until(`document.querySelector('[data-chips="vt-sc-d"] .vt-tk')?.textContent.trim() === "bank.example"`));
  assert.equal(await words('[data-seg="schedule"] [aria-checked="true"]'), "Manual");
  assert.equal(await run(`document.querySelectorAll('[data-chips="vt-sc-v"] .vt-tk').length`), 1);
});

test("r3 P2-C: a Disconnect or a Delete answered late says so, and takes the person nowhere", async () => {
  for (const [query, press, command, said] of [
    [{ src: "vs_1p01" }, "Disconnect", "vault.source_delete", "Work 1Password disconnected"],
    [{ path: "GITHUB_LOGIN" }, "Delete login", "secret.delete", "GitHub deleted"],
  ]) {
    // Stayed with: it goes to the list, and there is nothing more to say.
    await open({ ...query, disconnect: "1", delay: LATE });
    assert.ok(await pressWords(".u-confirm", press), press);
    assert.ok(await until(`globalThis.__vault.went.length > 0`), `${press}: on to the list`);
    assert.equal((await wentTo())[0][0], "vault");
    // Cancelled while it is out, or the page left: said where the person is.
    for (const how of ["cancel", "leave"]) {
      await open({ ...query, disconnect: "1", delay: "700" });
      assert.ok(await pressWords(".u-confirm", press), press);
      assert.ok(await until(`globalThis.__vault.sent.some(([c]) => c === ${J(command)})`));
      if (how === "cancel") assert.ok(await pressWords(".u-confirm", "Cancel"));
      else await leave("TRAVEL_CARD");
      assert.ok(await gone(".u-confirm"), `${press}, ${how}: the dialog goes`);
      assert.ok(await toastSays(said), `${press}, ${how}: said`);
      await sleep(200);
      assert.deepEqual(await wentTo(), [], `${press}, ${how}: the address is the person's own`);
    }
    // Refused after that: said too, as the person may think it done.
    await open({ ...query, disconnect: "1", delay: "500" });
    await run(`globalThis.__vault.refuse[${J(command)}] = "Not the owner", true`);
    assert.ok(await pressWords(".u-confirm", press));
    await leave();
    assert.ok(await toastSays(said.replace(/ (\w+)$/, " not $1")), `${press}: refused late`);
    assert.deepEqual(await wentTo(), []);
  }
});

test("r3 P2-C: a Connect or a Save answered once its page is left takes the address nowhere", async () => {
  await open({ wizard: "1", provider: "onepassword", step: "3", fill: "1", delay: "700" });
  assert.ok(await pressWords(".vt-wz", "Connect & Sync"));
  await until(`globalThis.__vault.sent.some(([c]) => c === "vault.source_add")`);
  await leave("TRAVEL_CARD");
  assert.ok(await toastSays("connected"));
  assert.deepEqual(await wentTo(), []);
});

const policySent = `globalThis.__vault.sent.filter(([c]) => c === "secret.set_policy").length`;
const grantOn = () => words(GRANT);
test("r3 P2-1: a grant the hub refuses is never carried by the change made after it", async () => {
  await open({ path: "GITHUB_LOGIN", delay: "900", echo: "100" });
  await run(`globalThis.__vault.refuse["secret.set_policy"] = "Not the owner", true`);
  assert.ok(await pressWords(`${ACCESS} [data-grant="assistant"]`, "Always allow"));
  await click("#vt-ad-in");
  await type("github.com");
  await enter();
  assert.ok(await until(`document.querySelector('[data-chips="vt-ad"] .vt-tk')?.textContent.trim() === "github.com"`, 300), "drawn at once");
  assert.equal(await grantOn(), "Always allow", "as is the grant");
  assert.equal(await run(policySent), 1, "the second waits for the first's answer");
  assert.ok(await until(`${policySent} === 2`));
  await run(`delete globalThis.__vault.refuse["secret.set_policy"], true`);
  const [first, second] = await sent("secret.set_policy");
  assert.equal(first.assistant.mode, "blanket");
  assert.equal(second.assistant.mode, "ask_each_time", "the refused grant is not in it");
  assert.deepEqual(second.allow_domains, ["github.com"]);
  assert.ok(await until(`document.querySelector('${ACCESS} .u-note.fault:not([hidden])')?.textContent.includes("Not the owner")`), "the first's refusal is said");
  await sleep(1300);
  assert.equal(await grantOn(), "Ask each time");
  assert.equal(await words('[data-chips="vt-ad"] .vt-tk'), "github.com", "and the second stands");
});

test("r3 P2-1: two grants made at once both stand, though the page is left; with the line down none is held to be sent", async () => {
  await open({ path: "GITHUB_LOGIN", delay: "300", echo: "100" });
  assert.ok(await pressWords(`${ACCESS} [data-grant="assistant"]`, "Always allow"));
  await click(`${ACCESS} .u-switch`);
  await leave();
  assert.ok(await until(`${policySent} === 2`));
  const second = (await sent("secret.set_policy"))[1];
  assert.deepEqual([second.assistant.mode, second.allow_projects_list], ["blanket", false]);

  await open({ path: "GITHUB_LOGIN" });
  await world({ line: "offline" });
  assert.ok(await pressWords(`${ACCESS} [data-grant="assistant"]`, "Always allow"));
  assert.ok(await until(`document.querySelector('${ACCESS} .u-note.fault:not([hidden])')?.textContent.includes("Can't reach your hub")`));
  assert.equal(await grantOn(), "Ask each time");
  await world({ line: "open" });
  await sleep(120);
  assert.deepEqual(await sent("secret.set_policy"), []);
});

test("r3 P2-2: a credential typed, then Back and the same manager again: Continue waits for it to be typed once more", async () => {
  await open({ wizard: "1", provider: "onepassword", step: "2", fill: "1" });
  await click(".vt-wz-back");
  assert.ok(await step(1));
  await click('.vt-pv-b[data-provider="onepassword"]');
  assert.ok(await step(2));
  assert.equal(await run(`document.querySelector(".vt-wz-sealed textarea").value`), "", "its field is empty");
  await click(".vt-wz-next");
  assert.ok(await until(`document.querySelector(".vt-wz-sealed")?.dataset.state === "error"`), "and said to be required");
  assert.ok(await step(2));
  await click(".vt-wz-sealed textarea");
  await type(SECRET);
  await click(".vt-wz-next");
  assert.ok(await step(3));
  await click(".vt-wz-go");
  assert.ok(await until(`globalThis.__vault.sent.some(([c]) => c === "vault.source_add")`));
  assert.ok(J((await sent("vault.source_add"))[0]).includes(SECRET), "what is sent is what was typed last");
});

test("r3: a hub that cannot be reached is said so, however often the status says something else", async () => {
  await open({ offline: "1" });
  await run(`globalThis.__beat = setInterval(() => globalThis.__vaultSet({ line: "offline" }), 300), true`);
  assert.ok(await until(`document.querySelector('[data-vault="away"]')`, 4000));
  await run(`clearInterval(globalThis.__beat), true`);
});

// ---- VS-3R r4 (Review 3 #57406): a batch's revision is said before its rows are in ----

/** What `sel` was seen to be, each time it changed, from now on: a flip of a few ms is caught, however short. */
const watchFor = (name, expression) => run(`(() => { const seen = (globalThis.${name} = [${expression}]); new MutationObserver(() => { const v = ${expression}; if (v !== seen[seen.length - 1]) seen.push(v); }).observe(document.querySelector("#root"), { childList: true, subtree: true, attributes: true, characterData: true }); return true; })()`);
/** Typed as a person does, a key at a time, a moment between. */
const typeSlowly = async (text, gap) => {
  for (const c of text) (await send("Input.insertText", { text: c }), await sleep(gap));
};
const focused = (sel) => run(`document.activeElement?.matches(${J(sel)}) === true`);

test("r4 P2: a limit typed while Always allow is on its way keeps its field, its focus, the grant and every digit", async () => {
  await open({ path: "OPS_AMEX", delay: "700", echo: "100" });
  await watchFor("__grant", `document.querySelector('${GRANT}')?.textContent.trim()`);
  assert.ok(await pressWords(`${ACCESS} [data-grant="assistant"]`, "Always allow"));
  assert.ok(await until(`document.querySelector("#vt-as-cap")`), "its limit is asked at once");
  await click("#vt-as-cap");
  await run(`globalThis.__field = document.querySelector("#vt-as-cap"), true`);
  await typeSlowly("50", 60);
  assert.equal(await run(`(globalThis.__vault.rev ?? 0)`), 0, "the first is still out");
  // Its answer, its revision and its row all come between two digits.
  assert.ok(await until(`globalThis.__vault.workspace.rev === 1`));
  await sleep(100);
  await typeSlowly("00", 60);
  assert.ok(await run(`globalThis.__field === document.querySelector("#vt-as-cap")`), "the same field all along");
  assert.ok(await focused("#vt-as-cap"));
  assert.equal(await run(`document.querySelector("#vt-as-cap").value`), "5000");
  assert.equal(await run(policySent), 1, "nothing saved itself half typed");
  await enter();
  assert.ok(await until(`${policySent} === 2`));
  const { assistant } = (await sent("secret.set_policy"))[1];
  assert.deepEqual([assistant.mode, assistant.max_amount_minor], ["blanket", 500000]);
  assert.ok(await until(`globalThis.__vault.workspace.rev === 2`));
  await sleep(100);
  assert.deepEqual(await run("globalThis.__grant"), ["Ask each time", "Always allow"], "the grant changed once, and never back");
  assert.equal(await run(`document.querySelector("#vt-as-cap").value.replace(/\\D/g, "").slice(0, 4)`), "5000");
});

test("r4 P2: so does a project's limit, though the hub keeps the projects in another order", async () => {
  await open({ path: "OPS_AMEX", delay: "700", echo: "100" });
  const allow = async (name) => {
    await click(".vt-allow");
    await until(`document.querySelector(".u-menu-i")`);
    await run(`[...document.querySelectorAll(".u-menu-i")].find((x) => x.textContent.trim() === ${J(name)}).click()`);
    assert.ok(await until(`[...document.querySelectorAll('${ACCESS} [data-project]')].some((r) => r.textContent.includes(${J(name)}))`), name);
  };
  await allow("Accounting");
  assert.ok(await until(`globalThis.__vault.workspace.rev === 1`));
  await allow("pill");
  const cap = await run(`"#" + [...document.querySelectorAll('${ACCESS} [data-project]')].find((r) => r.textContent.includes("pill")).nextElementSibling.querySelector(".vt-amt").id`);
  await click(cap);
  await typeSlowly("50", 60);
  assert.ok(await until(`globalThis.__vault.workspace.rev === 2`));
  await sleep(100);
  await typeSlowly("00", 60);
  assert.ok(await focused(cap));
  assert.equal(await run(`document.querySelector(${J(cap)}).value`), "5000");
  await enter();
  assert.ok(await until(`${policySent} === 3`));
  const id = cap.slice("#vt-p-".length, -"-cap".length);
  const { projects } = (await sent("secret.set_policy"))[2];
  assert.deepEqual([projects[id].mode, projects[id].max_amount_minor, Object.values(projects).map((g) => g.mode)], ["blanket", 500000, ["blanket", "blanket"]]);
});

test("r4 P2: a source's change is never drawn back as its row lands; one just connected is never said not found", async () => {
  await open({ src: "vs_1p01", delay: "200", echo: "100" });
  const every = `document.querySelector('[data-seg="schedule"] [aria-checked="true"]')?.textContent.trim()`;
  await watchFor("__every", every);
  await run(`[...document.querySelectorAll('[data-seg="schedule"] button')].find((b) => b.textContent.trim() === "Manual").click()`);
  assert.ok(await until(`globalThis.__vault.workspace.rev === 1`));
  await sleep(100);
  assert.deepEqual(await run("globalThis.__every"), ["Every 6h", "Manual"]);

  await open({ wizard: "1", provider: "onepassword", step: "3", fill: "1", delay: "200", echo: "300" });
  await watchFor("__lost", `/Not found/.test(document.querySelector(".vt-area")?.textContent ?? "")`);
  assert.ok(await pressWords(".vt-wz", "Connect & Sync"));
  assert.ok(await until(`globalThis.__vault.went.length > 0`));
  await leave("sources", "vs_new01");
  assert.ok(await until(`document.querySelector('[data-vault="source-head"]')`), "its page is drawn once its row is in");
  assert.deepEqual(await run("globalThis.__lost"), [false]);
});

test("r4: an access change refused once its page is left is said where the person is", async () => {
  await open({ path: "TRAVEL_CARD", delay: "500" });
  await run(`globalThis.__vault.refuse["secret.set_policy"] = "Not the owner", true`);
  assert.ok(await pressWords(`${ACCESS} [data-grant="assistant"]`, "Ask each time"));
  await leave();
  assert.ok(await toastSays("Access to Travel card not changed"));
  // Still on the page, it is said there and only there.
  await open({ path: "TRAVEL_CARD", delay: "200" });
  await run(`globalThis.__vault.refuse["secret.set_policy"] = "Not the owner", true`);
  assert.ok(await pressWords(`${ACCESS} [data-grant="assistant"]`, "Ask each time"));
  assert.ok(await until(`document.querySelector('${ACCESS} .u-note.fault:not([hidden])')?.textContent.includes("Not the owner")`));
  assert.ok(!(await run(`document.body.textContent.includes("Access to Travel card not changed")`)));
});

test("r5: a limit typed with the line down and never sent does not stay on show as if it were kept", async () => {
  const cap = "#vt-as-cap";
  const shown = () => run(`document.querySelector(${J(cap)}).value`);
  const fault = `document.querySelector('${ACCESS} .u-note.fault:not([hidden])')`;
  for (const [path, kept] of [["TRAVEL_CARD", 50000], ["OPS_AMEX", null]]) {
    await open({ path });
    if (kept === null) {
      assert.ok(await pressWords(`${ACCESS} [data-grant="assistant"]`, "Always allow"));
      assert.ok(await until(`globalThis.__vault.workspace.rev === 1`));
    }
    assert.ok(await until(`document.querySelector(${J(cap)})`), path);
    const before = await shown();
    assert.equal(before === "", kept === null, `${path}: ${before}`);
    const already = await run(policySent);
    await world({ line: "offline" });
    await click(cap);
    await run(`document.querySelector(${J(cap)}).select(), true`);
    await type("100");
    await run(`document.querySelector(${J(cap)}).blur(), true`);
    assert.ok(await until(`${fault}?.textContent.includes("Can't reach your hub")`), `${path}: it says nothing was sent`);
    assert.equal(await shown(), "100", `${path}: what was typed is still there beside it`);
    await world({ line: "open" });
    await click(`${ACCESS} .u-switch[aria-labelledby="vt-ch-n"]`);
    assert.ok(await until(`${policySent} === ${already + 1}`));
    assert.ok(await until(`!${fault}`), `${path}: the message goes`);
    await sleep(150);
    assert.equal(await shown(), before, `${path}: and the limit is what the hub keeps`);
    assert.equal((await sent("secret.set_policy")).at(-1).assistant.max_amount_minor ?? null, kept, `${path}: which is what was sent`);
  }
});

test("a limit that is not an amount says so till the kept one is back in its place, and no longer", async () => {
  const cap = "#vt-as-cap";
  const field = () => run(`(() => { const e = document.querySelector(${J(cap)}); return [e.value, e.getAttribute("aria-invalid"), document.querySelector(${J(`${cap}-h`)})?.textContent.trim() ?? null]; })()`);
  await open({ path: "TRAVEL_CARD" });
  assert.ok(await until(`document.querySelector(${J(cap)})`));
  const [kept] = await field();
  assert.ok(kept, "a card with a limit");
  await click(cap);
  await run(`document.querySelector(${J(cap)}).select(), true`);
  await type("abc");
  await run(`document.querySelector(${J(cap)}).blur(), true`);
  assert.ok(await until(`document.querySelector(${J(`${cap}-h`)})`));
  assert.deepEqual(await field(), ["abc", "true", "Not an amount"]);
  assert.equal(await run(policySent), 0, "and nothing is sent");
  // Another choice of the same card puts the kept limit back: a good amount, never called a bad one.
  await click(`${ACCESS} .u-switch[aria-labelledby="vt-ch-n"]`);
  assert.ok(await until(`${policySent} === 1`));
  assert.ok(await until(`document.querySelector(${J(cap)}).value === ${J(kept)}`), "the kept limit is back");
  await sleep(150);
  assert.deepEqual(await field(), [kept, null, null]);
  assert.equal((await sent("secret.set_policy"))[0].assistant.max_amount_minor, 50000, "as it was");
});

test("a limit's name pressed while its amount is typed saves nothing; pressed from elsewhere it goes to the amount", async () => {
  const cap = "#vt-as-cap";
  const name = `${ACCESS} label[for="vt-as-cap"]`;
  const value = () => run(`document.querySelector(${J(cap)}).value`);
  await open({ path: "TRAVEL_CARD" });
  assert.ok(await until(`document.querySelector(${J(cap)})`));
  await click(name);
  assert.ok(await focused(cap), "the name leads to its amount");
  await run(`document.querySelector(${J(cap)}).select(), true`);
  await type("5");
  await click(name);
  assert.ok(await focused(cap), "still in the amount");
  assert.equal(await value(), "5");
  // Emptied to be typed again: no more a No limit than the 5 was a limit.
  await run(`document.querySelector(${J(cap)}).select(), true`);
  await key("Backspace");
  assert.equal(await value(), "");
  await click(name);
  await type("750");
  await sleep(150);
  assert.equal(await run(policySent), 0, "nothing saved itself half typed");
  await enter();
  assert.ok(await until(`${policySent} === 1`));
  assert.equal((await sent("secret.set_policy"))[0].assistant.max_amount_minor, 75000);
});

test("with No limit the currency is quiet, the same under a mouse, and every one in the list it opens is in full ink", async () => {
  const inks = () => run(`(() => { const a = document.querySelector("#vt-as-cap"), s = a.parentElement.querySelector(".vt-cur > select"), ink = (e) => getComputedStyle(e).color; return { amount: ink(a), currency: ink(s), name: ink(a.parentElement.querySelector(".vt-cap-n")), list: [...new Set([...s.options].map(ink))] }; })()`);
  for (const mode of ["ink", "paper"]) {
    await open({ path: "TRAVEL_CARD", mode });
    assert.ok(await until(`document.querySelector("#vt-as-cap")`));
    const kept = await inks();
    assert.notEqual(kept.amount, kept.name, `${mode}: two inks to tell apart`);
    assert.deepEqual([kept.currency, kept.list], [kept.amount, [kept.amount]], `${mode}: a limit`);
    await run(`(() => { const a = document.querySelector("#vt-as-cap"); a.value = ""; a.dispatchEvent(new InputEvent("input", { bubbles: true })); })()`);
    await sleep(50);
    const none = await inks();
    assert.deepEqual([none.currency, none.list], [kept.name, [kept.amount]], `${mode}: No limit`);
    // Under a mouse its fill answers; its ink does not fade, as one that can't be picked would.
    const cur = `document.querySelector("#vt-as-cap").parentElement.querySelector(".vt-cur > select")`;
    const [x, y] = await run(`(() => { const s = ${cur}; s.scrollIntoView({ block: "center" }); const b = s.getBoundingClientRect(); return [b.x + b.width / 2, b.y + b.height / 2]; })()`);
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
    assert.ok(await until(`${cur}.matches(":hover")`), `${mode}: the mouse is on it`);
    await sleep(300);
    assert.deepEqual(await run(`(() => { const c = getComputedStyle(${cur}); return [c.opacity, c.color]; })()`), ["1", kept.name], `${mode}: No limit, under a mouse`);
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1, y: 1 });
  }
});

// ---- A project's own page: its cards (AVW-2 follow-up) ----

const PJ = ".vt-pj";
const TRAVEL = `${PJ} [data-secret="TRAVEL_CARD"]`;
const PJ_CAP = "#vt-pj-TRAVEL_CARD-cap";
const cardsShown = () => run(`[...document.querySelectorAll("${PJ} [data-secret]")].map((r) => r.dataset.secret).sort()`);
const turnTo = async (project) => {
  await run(`void globalThis.__vaultProject(${J(project)})`);
  await sleep(150);
};

test("a project's Cards: one always allowed stands with Available to projects off, and says when a Vault password holds it", async () => {
  await open({ surface: "project" });
  assert.deepEqual(await cardsShown(), ["OPS_AMEX", "TRAVEL_CARD"], "both, listed to projects");
  await open({ surface: "project", unlisted: "1" });
  assert.deepEqual(await cardsShown(), ["TRAVEL_CARD"], "the one always allowed, never the one that asks");
  assert.equal(await words(`${TRAVEL} [aria-checked="true"]`), "Always allow");
  assert.equal(await words(`${PJ} h2`), "Cards");
  assert.ok(await has(PJ_CAP), "with its limit");
  assert.ok(!(await has(`${PJ} [data-vault="paused"]`)), "nothing holds it");
  await open({ surface: "project", unlisted: "1", lock: "1" });
  assert.deepEqual(await cardsShown(), ["TRAVEL_CARD"]);
  assert.match(await words(`${PJ} [data-vault="paused"]`), /Always allow paused/);
  // Asked each time, nothing waits: the line goes, and the row stays.
  assert.ok(await pressWords(TRAVEL, "Ask each time"));
  assert.ok(await gone(`${PJ} [data-vault="paused"]`));
  assert.deepEqual(await cardsShown(), ["TRAVEL_CARD"]);
});

test("a project's Cards: one asked again keeps its row and its limit till the page is left; then it goes, and the heading with it", async () => {
  await open({ surface: "project", unlisted: "1" });
  const before = await run(`document.querySelector(${J(PJ_CAP)}).value`);
  assert.ok(await pressWords(TRAVEL, "Ask each time"));
  assert.ok(await until(`globalThis.__vault.workspace.rev === 1`));
  await sleep(150);
  assert.equal(await words(`${TRAVEL} [aria-checked="true"]`), "Ask each time", "its row stands");
  assert.ok(!(await has(PJ_CAP)), "its limit folded away");
  assert.ok(await has("#pj-vc"));
  await run("globalThis.__vaultAgain().then(() => true)");
  await sleep(150);
  assert.deepEqual(await cardsShown(), ["TRAVEL_CARD"], "the vault read again meanwhile takes nothing away");
  assert.ok(await pressWords(TRAVEL, "Always allow"), "and it is put right there");
  assert.ok(await until(`globalThis.__vault.workspace.rev === 2`));
  assert.ok(await until(`document.querySelector(${J(PJ_CAP)})?.value === ${J(before)}`), "its limit as it was");
  const wrote = await sent("secret.set_policy");
  assert.deepEqual(wrote.map((p) => Object.values(p.projects).map((g) => [g.mode, g.max_amount_minor, g.currency])), [[["ask_each_time", 20000, "EUR"]], [["blanket", 20000, "EUR"]]]);
  assert.deepEqual(wrote.map((p) => p.allow_projects_list), [false, false], "the switch is left as it was");
  // Left as it is allowed, it is there again; left as it asks, it is not, and no heading stands over nothing.
  await turnTo(null);
  assert.ok(!(await has(PJ)));
  await turnTo("pill");
  assert.deepEqual(await cardsShown(), ["TRAVEL_CARD"]);
  assert.ok(await pressWords(TRAVEL, "Ask each time"));
  assert.ok(await until(`globalThis.__vault.workspace.rev === 3`));
  await sleep(150);
  assert.deepEqual(await cardsShown(), ["TRAVEL_CARD"]);
  await turnTo(null);
  await turnTo("pill");
  assert.deepEqual(await cardsShown(), []);
  assert.ok(!(await has(PJ)) && !(await has("#pj-vc")), "neither the section nor its heading");
});

test("a project's Cards: a row kept in sight is that project's alone, though the page turns to another's", async () => {
  await open({ surface: "project", unlisted: "1" });
  assert.ok(await pressWords(TRAVEL, "Ask each time"));
  assert.ok(await until(`globalThis.__vault.workspace.rev === 1`));
  await sleep(150);
  assert.deepEqual(await cardsShown(), ["TRAVEL_CARD"]);
  await turnTo("Accounting");
  assert.ok(!(await has(PJ)), "never allowed there: not a row, nor the heading");
  await turnTo("pill");
  assert.ok(!(await has(PJ)), "and the page was left");
});

test("a project's Cards: a change the hub refuses is taken back on its row, which says why; a refused way back keeps the row", async () => {
  const fault = `${TRAVEL} .vt-set-l.fault`;
  const refuse = (why) => run(`(globalThis.__vault.refuse["secret.set_policy"] = ${J(why)}, true)`);
  await open({ surface: "project", unlisted: "1" });
  const before = await run(`document.querySelector(${J(PJ_CAP)}).value`);
  await refuse("Not the owner");
  assert.ok(await pressWords(TRAVEL, "Ask each time"));
  assert.ok(await until(`document.querySelector(${J(fault)})?.textContent.includes("Not the owner")`), "it says why, on the row");
  assert.equal(await words(`${TRAVEL} [aria-checked="true"]`), "Always allow", "the grant the hub keeps stands");
  assert.equal(await run(`document.querySelector(${J(PJ_CAP)})?.value`), before, "with its limit");
  // Taken this time: asked each time, and the reason gone with it.
  await refuse(null);
  assert.ok(await pressWords(TRAVEL, "Ask each time"));
  assert.ok(await until(`globalThis.__vault.workspace.rev === 1`));
  assert.ok(await gone(fault));
  assert.equal(await words(`${TRAVEL} [aria-checked="true"]`), "Ask each time");
  // The way back refused: neither listed nor allowed now, its row stays in sight all the same.
  await refuse("Not the owner");
  assert.ok(await pressWords(TRAVEL, "Always allow"));
  assert.ok(await until(`document.querySelector(${J(fault)})?.textContent.includes("Not the owner")`));
  assert.deepEqual(await cardsShown(), ["TRAVEL_CARD"], "still there to be pressed again");
  assert.equal(await words(`${TRAVEL} [aria-checked="true"]`), "Ask each time");
  assert.ok(!(await has(PJ_CAP)), "and no limit for a grant it has not");
  assert.deepEqual((await sent("secret.set_policy")).map((p) => Object.values(p.projects).map((g) => g.mode)), [["ask_each_time"], ["ask_each_time"], ["blanket"]]);
});

test("a card's limit is one pill on its choice's edges: 36 in 44 on a phone or under a finger, 32 on a desktop; no amount is cut", async () => {
  // What is painted of a control: its box, less a border its fill is kept off.
  const box = (sel) => run(`(() => { const e = document.querySelector(${J(sel)}); const r = e.getBoundingClientRect(); const s = getComputedStyle(e); const [t, b] = s.backgroundClip === "border-box" ? [0, 0] : [parseFloat(s.borderTopWidth), parseFloat(s.borderBottomWidth)]; return { target: r.height, top: r.top + t, painted: r.height - t - b }; })()`);
  const pointer = async (finger) => {
    await send("Emulation.setTouchEmulationEnabled", finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    await send("Emulation.setEmulatedMedia", { features: finger ? [["hover", "none"], ["pointer", "coarse"], ["any-hover", "none"], ["any-pointer", "coarse"]].map(([name, value]) => ({ name, value })) : [] });
  };
  try {
    for (const [finger, width, height, target, painted] of [[false, 1440, 900, 32, 32], [false, 390, 844, 44, 36], [true, 834, 1194, 44, 36], [true, 390, 844, 44, 36]]) {
      await pointer(finger);
      for (const [query, id] of [[{ path: "TRAVEL_CARD" }, "vt-as"], [{ surface: "project" }, "vt-pj-TRAVEL_CARD"]]) {
        const at = `${id} at ${width}, ${finger ? "a finger" : "a mouse"}`;
        await open(query, width, height);
        assert.equal(await run(`matchMedia("(pointer: coarse)").matches`), finger, at);
        const pill = `.vt-cap-in:has(> #${id}-cap)`;
        const { target: tall, painted: fill } = await box(pill);
        assert.deepEqual([tall, fill], [target, painted], at);
        for (const part of [".vt-cap-n", ".vt-amt", ".vt-cur > select"]) assert.equal((await box(`${pill} > ${part}`)).target, target, `${at}: ${part} is pressed over the pill's whole height`);
        const [limit, choice] = await run(`(() => { const p = document.querySelector(${J(pill)}); return [p, p.closest("li").previousElementSibling.querySelector(".vt-seg")].map((e) => { const r = e.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.right)]; }); })()`);
        assert.deepEqual(limit, choice, `${at}: on its choice's two edges`);
        // The name gives its room to a long amount, a word at a time; the amount is whole.
        const reads = () => run(`(() => { const n = document.querySelector(${J(`${pill} > .vt-cap-n`)}); const a = document.querySelector(${J(`#${id}-cap`)}); const first = n.getBoundingClientRect().top + n.clientHeight; return [n.firstElementChild.getBoundingClientRect().top < first ? "Limit per use" : "Limit", a.scrollWidth <= a.clientWidth]; })()`);
        assert.deepEqual(await reads(), ["Limit per use", true], at);
        await run(`(() => { const a = document.querySelector(${J(`#${id}-cap`)}); a.focus(); a.value = "1,000,000.00"; a.dispatchEvent(new InputEvent("input", { bubbles: true })); })()`);
        await sleep(50);
        assert.equal((await reads())[1], true, `${at}: a long amount is whole`);
      }
    }
  } finally {
    await pointer(false);
  }
});

// ---- The feature-stage gate: a hub that does not say `feat:vault_sync_ui` ----

const FORBIDDEN = /^vault\.(source_|conflict_resolve|item_retake)/;
const sentNames = async () => JSON.parse(await run("JSON.stringify(globalThis.__vault.sent.map(([c]) => c))"));

test("sync off: no source, state, strip or sheet is drawn, and none of its commands can be reached", async () => {
  await open({ gate: "off" });
  assert.deepEqual(await run(`[...document.querySelectorAll(".vt-tab .um-int-tab-t")].map((t) => t.textContent)`), ["All", "Passwords", "Keys", "Cards"]);
  for (const sel of [".vt-strip", ".vt-c-src", ".vt-r-st", ".vt-filter-d", "[data-sync]"]) assert.ok(!(await has(sel)), sel);
  await click(".vt-add-b");
  await until(`document.querySelector(".u-menu-i")`);
  assert.deepEqual(await run(`[...document.querySelectorAll(".u-menu-i")].map((x) => x.textContent.trim())`), ["Password", "Card", "API key", "One-time code"]);
  await key("Escape");
  // None connected either: still nothing offers to connect one.
  await open({ gate: "off", nosources: "1" });
  assert.ok(!(await has('[data-vault="connect"]')));
  // A source's own address is the list; a synced login has no Resolve, no Edit, no Delete (the hub would delete it in its
  // manager), nothing of its source and no Access. The owner's own is changed and deleted here all the same.
  await open({ gate: "off", src: "vs_1p01" });
  assert.ok((await has(".vt-table")) && !(await has('[data-vault="source-head"]')));
  for (const path of ["1p/github", "kpx/stripe-0", "bw/old-forum", "GITHUB_LOGIN"]) {
    await open({ gate: "off", kept: "1", path });
    assert.ok(await has('[data-vault="entry-head"]'), path);
    const own = !/^(1p|kpx)/.test(path);
    for (const sel of [".vt-resolve", '[data-vault="provenance"]', '[data-vault="access"]']) assert.ok(!(await has(sel)), `${path}: ${sel}`);
    assert.equal(await has(".vt-edit-b"), own, `${path}: Edit only where it is the owner's own`);
    assert.equal(await deletes(), own, `${path}: Delete only where it is the owner's own`);
    for (const c of await sentNames()) assert.ok(!FORBIDDEN.test(c), c);
  }
  // Everything there is to press on the list, pressed: nothing of a source's goes out.
  await open({ gate: "off" });
  await run(`(() => { for (const b of [...document.querySelectorAll(".vt-area button")]) if (!b.closest("tbody") && !b.closest(".vt-bulk")) b.click(); return true; })()`);
  await sleep(300);
  for (const c of await sentNames()) assert.ok(!FORBIDDEN.test(c), c);
});

test("sync off: a card, a secret and a one-time code are added, allowed and deleted as before", async () => {
  await open({ gate: "off", add: "card", fill: "1", delay: LATE });
  await run(`(() => { const l = document.querySelector("#vt-label"); l.focus(); l.select(); return true; })()`);
  await type("Studio card");
  assert.ok(await pressWords(".vt-add", "Save"));
  assert.ok(await gone(".vt-add"));
  assert.equal((await sent("secret.save"))[0].name, "STUDIO_CARD");
  await open({ gate: "off", path: "TRAVEL_CARD" });
  assert.ok(await has('[data-vault="access"]'), "a card's Access is as it was");
  assert.ok(await pressWords(`${ACCESS} [data-grant="assistant"]`, "Ask each time"));
  await until(`globalThis.__vault.sent.some(([c]) => c === "secret.set_policy")`);
  assert.equal((await sent("secret.set_policy"))[0].assistant.mode, "ask_each_time");
  await open({ gate: "off", path: "AWS_ROOT_TOTP", delay: LATE });
  await click(".vt-more-b");
  await until(`document.querySelector(".u-menu-i.danger")`);
  await click(".u-menu-i.danger");
  await until(`document.querySelector(".u-confirm")`);
  assert.ok(await pressWords(".u-confirm", "Delete secret"));
  await until(`globalThis.__vault.sent.some(([c]) => c === "secret.delete")`);
  assert.deepEqual(await sent("secret.delete"), [{ name: "AWS_ROOT_TOTP" }]);
});

test("the gate follows the hub's word: nothing before the welcome, all of it once it is on", async () => {
  await open({ gate: "wait", src: "vs_1p01" });
  assert.ok(!(await has('[data-vault="source-head"]')) && !(await has(".vt-table")), "a source's address waits: neither its page nor the list");
  await world({ features: ["feat:vault_sync_ui"] });
  assert.ok(await until(`document.querySelector('[data-vault="source-head"]')`));
  await open({ gate: "off", tab: "sources" });
  await world({ features: ["feat:vault_sync_ui"] });
  assert.ok(await until(`document.querySelector('.vt-tab[data-tab="sources"]')`));
  await world({ features: [] });
  assert.ok(await gone('.vt-tab[data-tab="sources"]'), "and gone the moment it is off");
});

test("Apple Passwords is offered nowhere; a source of it kept from before opens, and is let go, as any other", async () => {
  const marks = (sel) => run(`document.querySelectorAll(${J(`${sel} .vt-mk`)}).length`);
  // The lab's Mac still says it is ready, as one not updated yet does: it is not in the list all the same.
  assert.ok(await open({ wizard: "1", dashlane: "1" }).then(() => run(`globalThis.__vault.outputs["vault.source_probe"].found.some((x) => x.provider === "apple_passwords" && x.state === "ready")`)), "the premise");
  assert.ok(!(await has('.vt-pv-b[data-provider="apple_passwords"]')));
  assert.doesNotMatch(await words(".vt-pv-list"), /Apple/);
  assert.doesNotMatch((await run("globalThis.__vaultIndex()")).find((x) => x.name === "Password managers")?.words ?? "", /apple/i);
  await open({ nosources: "1" });
  assert.equal(await marks('[data-vault="connect"]'), 3);
  await open({ nosources: "1", tab: "sources" });
  assert.equal(await marks('[data-vault="none"]'), 4);

  // Kept from before: listed, its page whole, nothing on it that sets up what is gone.
  await open({ tab: "sources" });
  assert.match(await words('[data-source="vs_apw01"]'), /Apple Passwords/);
  await open({ src: "vs_apw01", disconnect: "1" });
  for (const part of ["source-head", "source-status", "source-sync", "source-scope", "source-pool", "source-connection"]) assert.ok(await has(`[data-vault="${part}"]`), part);
  assert.equal(await words('[data-vault="source-sync"] [data-seg="direction"] .vt-val'), "Pull only");
  assert.doesNotMatch(await words(".vt-area"), /Reads from|export|Unlock automatically|Credential/);
  assert.ok(await pressWords(".u-confirm", "Disconnect"));
  await until(`globalThis.__vault.sent.some(([c]) => c === "vault.source_delete")`);
  assert.deepEqual(await sent("vault.source_delete"), [{ id: "vs_apw01", keep_items: true }]);
  // Its logins too.
  await open({ path: "apw/stripe-0" });
  assert.ok(await has('[data-vault="entry-head"]'));
  assert.match(await words('[data-vault="provenance"]'), /Apple Passwords/);
});

test("Dashlane is in Connect's list and a search of Settings only where the hub says it syncs it", async () => {
  const listed = () => run(`[...document.querySelectorAll(".vt-pv-b")].map((b) => b.dataset.provider)`);
  const searched = async () => (await run("globalThis.__vaultIndex()")).find((x) => x.name === "Password managers")?.words ?? "";
  const FIVE = ["onepassword", "bitwarden", "proton_pass", "keeper", "keepassxc"];
  await open({ wizard: "1" });
  assert.deepEqual(await listed(), FIVE);
  assert.ok(!(await run(`document.querySelector(".vt-pv-list").textContent`)).includes("Dashlane"));
  assert.match(await searched(), /keeper/);
  assert.doesNotMatch(await searched(), /dashlane/i);
  // The hub's next welcome says it, the sheet open.
  await world({ features: ["feat:vault_sync_ui", "feat:vault_sync_dashlane"] });
  assert.ok(await until(`document.querySelector('.vt-pv-b[data-provider="dashlane"]')`));
  await open({ wizard: "1", dashlane: "1" });
  assert.deepEqual(await listed(), ["onepassword", "bitwarden", "proton_pass", "keeper", "dashlane", "keepassxc"]);
  assert.match(await searched(), /\bdashlane\b/);
  // Without password manager sync itself it is nowhere.
  await open({ gate: "off" });
  await world({ features: ["feat:vault_sync_dashlane"] });
  assert.equal(await searched(), "");
});
