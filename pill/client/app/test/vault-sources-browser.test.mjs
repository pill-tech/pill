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
// - with password manager sync off on the hub, none of its commands can be reached, and the vault is as it was;
// - Apple Passwords is offered nowhere, though a machine still says it is ready; a source of it kept from before opens and
//   is disconnected as any other, and its logins still read;
// - Dashlane is offered, and found by a search of Settings, only where the hub says it syncs it.
//
//   CHROME=/path/to/chrome node --test test/vault-sources-browser.test.mjs

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { HOVER_FLAGS, freePort } from "./browser.mjs";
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

const run = async (expression) => {
  const r = await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
  return r.result.value;
};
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
  await send("Page.navigate", { url: `${base}?${new URLSearchParams({ surface: "vault", mode: "ink", ...query })}` });
  assert.ok(await until("!!window.__vaultLab", 45_000), "the lab drew");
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
const world = (change) => run(`void globalThis.__vaultSet(${J(change)})`);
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
  proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", ...HOVER_FLAGS, ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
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

test("a project is allowed from the menu, listed, and asks again in one press", async () => {
  await open({ path: "GITHUB_LOGIN" });
  assert.equal(await run(`document.querySelectorAll('${ACCESS} [data-project]').length`), 0, "none is listed while all ask");
  await click(".vt-allow");
  await until(`document.querySelector(".u-menu-i")`);
  await click(".u-menu-i");
  await until(`document.querySelector('${ACCESS} [data-project]')`);
  const [first] = await sent("secret.set_policy");
  assert.deepEqual(Object.values(first.projects).map((g) => g.mode), ["blanket"]);
  await click(`${ACCESS} [data-project] .vt-x`);
  await until(`globalThis.__vault.sent.filter(([c]) => c === "secret.set_policy").length === 2`);
  assert.deepEqual(Object.values((await sent("secret.set_policy"))[1].projects).map((g) => g.mode), ["ask_each_time"]);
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
  assert.equal(await run(`document.querySelectorAll(".vt-table tbody tr").length`), 0);
  await run("void globalThis.__vaultLine()");
  assert.ok(await until(`document.querySelectorAll(".vt-table tbody tr").length === 100`), "the first page of it, with no press");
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
  assert.equal(await run(`document.querySelectorAll(".vt-table tbody tr").length`), 6);
  await click(".vt-on");
  assert.equal(await run(`document.querySelectorAll(".vt-table tbody tr").length`), 100);
});

test("the ledger's columns run straight down the page and hold their place from tab to tab", async () => {
  await open({});
  const lefts = `(() => { const t = document.querySelector(".vt-table"); return [...t.querySelectorAll("thead th")].map((h, i) => [h.textContent.trim(), [...new Set([...t.querySelectorAll("tr > :nth-child(" + (i + 1) + ")")].map((c) => Math.round(c.getBoundingClientRect().left)))]]); })()`;
  const all = await run(lefts);
  for (const [name, xs] of all) assert.equal(xs.length, 1, `${name || "Status"} is one line down the page: ${xs}`);
  await click('.vt-tab[data-tab="passwords"]');
  const own = await run(lefts);
  assert.deepEqual(own.map(([, xs]) => xs), all.map(([, xs]) => xs), "nothing shifts from one tab to the next");
  // Its start edge is the page title's own.
  const edge = await run(`[document.querySelector(".vt-table th").getBoundingClientRect().left, document.querySelector("#us-t").getBoundingClientRect().left].map(Math.round)`);
  assert.ok(Math.abs(edge[0] - edge[1]) <= 1, `the ledger starts under the title: ${edge}`);
});

test("a phone's five tabs stand on one line, all in sight, and its first entry above the fold", async () => {
  for (const dir of ["ltr", "rtl"]) {
    await open({ dir }, 390, 844);
    const at = await run(`(() => { const s = document.querySelector(".vt-tabs"); const t = [...s.children].map((x) => x.getBoundingClientRect()); return { rows: new Set(t.map((b) => Math.round(b.top))).size, cut: t.some((b) => b.left < 0 || b.right > innerWidth), page: document.documentElement.scrollWidth - document.documentElement.clientWidth, first: Math.round(document.querySelector(".vt-rows > li").getBoundingClientRect().top) }; })()`);
    assert.deepEqual([at.rows, at.cut, at.page], [1, false, 0], dir);
    assert.ok(at.first < 422, `the first entry is in the upper half of the screen: ${at.first}`);
  }
});

test("at a tablet's width no name is cut: a source gives up where it syncs from and when, an entry its account", async () => {
  for (const [query, sel] of [[{ tab: "sources" }, ".vt-table-src .vt-name-n"], [{}, ".vt-table .vt-name-n"], [{ path: "apw/stripe-0" }, ".vt-stat-t"], [{ path: "1p/github" }, ".vt-stat-t"]]) {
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
  assert.match(await words(".u-confirm"), /318 logins.*stop working now and are deleted after 7 days/);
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

test("P1-3: a login kept after its source went is edited here as one made by hand: the hub keeps its code and notes", async () => {
  for (const path of ["bw/old-forum", "bw/wiki", "GITHUB_LOGIN"]) {
    await open({ kept: "1", path });
    assert.ok(await has('[data-vault="entry-head"]'), path);
    assert.ok(await has(".vt-edit-b"), `${path}: Edit`);
    assert.ok(await has(".us-danger"), `${path}: the owner's to delete`);
  }
});

test("P2-1: a search finds across everything, whatever source was picked, and the pick comes back with the tabs", async () => {
  await open({ source: "vs_kpx01" });
  assert.match(await words(".vt-on"), /Archive\.kdbx/);
  await click("#vt-q");
  await type("travel");
  assert.ok(await until(`document.querySelector('.vt-table [data-secret="TRAVEL_CARD"]')`), "a card is no item of that source, and is found");
  assert.ok(!(await has(".vt-on")) && !(await has(".vt-filter-b:not([hidden])")), "nothing says it is narrowed: it is not");
  await run(`document.querySelector(".vt-search .u-search-x").click()`);
  assert.ok(await until(`document.querySelector(".vt-on")`), "emptied, the list is as it was");
  assert.ok(!(await has('[data-secret="TRAVEL_CARD"]')));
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
  assert.ok(!(await has(".us-danger")) && !(await has('[data-vault="access"]')), "a synced login's source is not taken for gone");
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
  assert.ok(await until(`document.querySelectorAll(".vt-table tbody tr").length === 2`), "its two, none of the others'");
  assert.match(await words(".vt-on"), /Apple Passwords conflicts/);

  await open({ path: "TRAVEL_CARD" });
  await click(`${ACCESS} [data-project] .vt-x`);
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
  assert.ok(await until(`document.querySelectorAll(".vt-table tbody tr").length === 100`));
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
  const cap = await run(`"#" + [...document.querySelectorAll('${ACCESS} [data-project]')].find((r) => r.textContent.includes("pill")).querySelector("input").id`);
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

// ---- The feature-stage gate: a hub that does not say `feat:vault_sync_ui` ----

const FORBIDDEN = /^vault\.(source_|conflict_resolve)/;
const sentNames = async () => JSON.parse(await run("JSON.stringify(globalThis.__vault.sent.map(([c]) => c))"));

test("sync off: no source, state, strip or sheet is drawn, and none of its commands can be reached", async () => {
  await open({ gate: "off" });
  assert.deepEqual(await run(`[...document.querySelectorAll(".vt-tab .um-int-tab-t")].map((t) => t.textContent)`), ["All", "Passwords", "Cards", "Keys"]);
  for (const sel of [".vt-strip", ".vt-c-src", ".vt-c-st", ".vt-filter-d", ".vt-filter-b", "[data-sync]"]) assert.ok(!(await has(sel)), sel);
  await click(".vt-add-b");
  await until(`document.querySelector(".u-menu-i")`);
  assert.deepEqual(await run(`[...document.querySelectorAll(".u-menu-i")].map((x) => x.textContent.trim())`), ["Password", "Card", "API key", "One-time code"]);
  await key("Escape");
  // None connected either: still nothing offers to connect one.
  await open({ gate: "off", nosources: "1" });
  assert.ok(!(await has('[data-vault="connect"]')));
  // A source's own address is the list; a conflicted login has no Resolve, no Edit, no Delete (the hub would delete it in
  // its manager), nothing of its source and no Access.
  await open({ gate: "off", src: "vs_1p01" });
  assert.ok((await has(".vt-table")) && !(await has('[data-vault="source-head"]')));
  for (const path of ["1p/github", "kpx/stripe-0", "bw/old-forum", "GITHUB_LOGIN"]) {
    await open({ gate: "off", kept: "1", path });
    assert.ok(await has('[data-vault="entry-head"]'), path);
    for (const sel of [".vt-resolve", ".vt-edit-b", '[data-vault="provenance"]', '[data-vault="access"]']) assert.ok(!(await has(sel)), `${path}: ${sel}`);
    assert.equal(await has(".us-danger"), !/^(1p|kpx)/.test(path), `${path}: Delete only where it is the owner's own`);
    for (const c of await sentNames()) assert.ok(!FORBIDDEN.test(c), c);
  }
  // Everything there is to press on the list, pressed: nothing of a source's goes out.
  await open({ gate: "off" });
  await run(`(() => { for (const b of [...document.querySelectorAll(".vt-area button")]) if (!b.closest("tbody")) b.click(); return true; })()`);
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
  await click(".us-danger button");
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
