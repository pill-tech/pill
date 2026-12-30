// An entry of the vault put among the words (Wave N10 follow-up): the vault chip's model (`thread/composerModel.ts`), how
// a message reads it back (`attach/userText.ts`, `thread/composerHistory.ts`), the composer something was opened over
// (`thread/composerHold.ts`), then the app against a real hub that offers it: `/vault` finds an entry and puts its chip
// in, its Add row and ⌘K's "Add item to vault" save one and attach it to the composer they were opened from, a draft keeps
// it over a reload, and it is sent as a link and drawn as a chip. Nothing an entry holds is ever in a draft, on the
// clipboard or in a message: each value saved here is looked for in all three.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { openApp } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const read = (rel) => readFileSync(resolve(here, "../src", rel), "utf8");
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);

const [M, U, H] = await loadMany(["thread/composerModel", "attach/userText", "thread/composerHistory"]);
const G = await load("asks/secretGuard");
const HOLD = await load("thread/composerHold");
const C = await load("search/commands");
const I = await load("thread/slash/vaultItems");

const round = (v) => M.makeCodec().parse(M.serialize(v).text);

test("the chip's token: a name, and a label where it says more; read back whole from a draft", () => {
  assert.equal(M.formatChip(M.vaultChip("GITHUB", "GitHub", "password")), "[[pill:vault:GITHUB:GitHub]]");
  assert.equal(M.formatChip(M.vaultChip("GITHUB", "GITHUB")), "[[pill:vault:GITHUB]]");
  assert.equal(M.formatChip(M.vaultChip("GITHUB", "")), "[[pill:vault:GITHUB]]", "no label: called by its name");
  for (const [name, label, called = label] of [
    ["TRAVEL_CARD", "Travel card"],
    // A synced one's name holds a `/`, and the hub refuses only spaces and control characters.
    ["1p/work/github", "GitHub: work"],
    ["a:b]](c)%20|d", "Odd name"],
    ["K", "Prod [eu]"],
    ["K", "Prod [[eu]]", "Prod [ [eu] ]"],
    ["K", "two\nlines `code`", "two lines 'code'"],
    ["ключ", "Ключ 🔑"],
  ]) {
    const back = round(["use ", M.vaultChip(name, label, "card"), " now"]);
    assert.equal(back.length, 3, J(back));
    assert.deepEqual([back[1].type, back[1].value, back[1].label], ["vault", name, called]);
    assert.deepEqual([back[0], back[2]], ["use ", " now"]);
  }
});

test("what only looks like a vault token stays words", () => {
  for (const bad of ["[[pill:vault:]]", "[[pill:vault: ]]", "[[pill:vault:a b]]", "[[pill:vault:%E0%A4%A]]", `[[pill:vault:${"x".repeat(129)}]]`, "[[pill:vault:A\n]]"]) assert.equal(M.tokensIn(bad).length, 0, bad);
});

test("sent as a link every harness reads: what it is called, and the name to ask for it by", () => {
  const text = (...v) => M.vaultsAsLinks(M.serialize(v).text);
  assert.equal(text("use ", M.vaultChip("GITHUB", "GitHub")), "use [vault: GitHub (GITHUB)](pill-vault://GITHUB)");
  assert.equal(text(M.vaultChip("GITHUB", "GITHUB")), "[vault: GITHUB](pill-vault://GITHUB)");
  assert.equal(text(M.vaultChip("1p/work/github", "GitHub [work] (eu)")), "[vault: GitHub \\[work\\] \\(eu\\) (1p/work/github)](pill-vault://1p/work/github)");
  const ref = "[[pill:paste:sp_x1]]";
  assert.equal(M.vaultsAsLinks(`${ref} [[pill:vault:K]]`), `${ref} [vault: K](pill-vault://K)`, "every other token stays");
  const s = M.serialize([M.vaultChip("K", "Key")]);
  assert.deepEqual([s.refs, s.attachments, s.files, s.pending], [[], [], [], false], "nothing listed beside the words: no hub is asked anything new");
});

test("a message draws it as a chip, by its link and by the token a bubble has before it; never one from outside", () => {
  const vault = (s, o) => U.piecesOf(s, o).filter((p) => p.t === "vault");
  for (const [name, label] of [["GITHUB", "GitHub"], ["K", "K"], ["1p/work/github", "GitHub [work] (eu)"], ["a:b]](c)", "x\\y"]]) {
    const token = M.formatChip(M.vaultChip(name, label));
    for (const s of [`use ${M.vaultsAsLinks(token)} now`, `use ${token} now`]) {
      assert.deepEqual(vault(s), [{ t: "vault", name, label }], s);
      assert.deepEqual(vault(s, { allowTokens: true }).length, 1);
      // A contact's or a channel's words: drawn as written, nothing in them opens.
      assert.deepEqual(U.piecesOf(s, { allowTokens: false }), [{ t: "text", s }], s);
      assert.equal(U.plainOf(s), `use ${label} now`);
      assert.equal(U.gistOf(s).words, `use ${label} now`);
      assert.equal(U.readAs(s, () => ""), `use ${label} now`);
    }
  }
  assert.deepEqual(U.piecesOf("Now![vault: K](pill-vault://K)")[0], { t: "text", s: "Now!" }, "the sentence's own mark stays");
  assert.deepEqual(vault("`[vault: K](pill-vault://K)`"), [], "quoted in code it is code");
  assert.deepEqual(vault("[vault: K](pill-vault://%E0%A4%A)"), []);
});

test("a message recalled (Up) or taken back has its chip again; one from outside keeps its words", () => {
  const sent = "Now![vault: GitHub \\(eu\\) (GITHUB)](pill-vault://GITHUB) and [vault: K](pill-vault://K)";
  assert.equal(H.recallable(sent), "Now![[pill:vault:GITHUB:GitHub (eu)]] and [[pill:vault:K]]");
  assert.equal(H.recallable(sent, { allowInline: false }), sent);
  assert.equal(M.vaultsAsLinks(H.recallable(sent)), sent, "sent again as it was");
});

test("the secret guard: an entry's name has a secret's shape and is none; a secret typed beside it is still held", () => {
  const names = ["npm_PUBLISH_TOKEN_1", "sk_LIVE_stripe_key_2026", "AKIAIOSFODNN7EXAMPLE", "Prod2026GithubDeployTokenMain9"];
  for (const name of names) {
    assert.ok(G.looksSecret(name), `${name}: a shape the guard holds`);
    const token = M.formatChip(M.vaultChip(name, `${name} key`));
    for (const s of [token, M.vaultsAsLinks(token), M.formatChip(M.vaultChip(name, name))]) {
      assert.equal(G.looksSecret(M.withoutVaultChips(`use ${s} please`)), false, s);
      assert.equal(G.looksSecret(M.withoutVaultChips(`use ${s} ghp_a1B2c3D4e5F6g7H8i9J0k1L2`)), true, `${s} and a real one`);
    }
  }
  assert.match(read("thread/SecretComposerGuard.tsx"), /!looksSecret\(withoutVaultChips\(text\)\)/);
  const composer = read("thread/Composer.tsx");
  assert.equal((composer.match(/looksSecret\(/g) ?? []).length, (composer.match(/looksSecret\(withoutVaultChips\(/g) ?? []).length, "every reading of the words passes the chips over");
});

test("a chip carries what names an entry, and nothing else", () => {
  assert.deepEqual(M.vaultChip("K", "Key", "card"), { type: "vault", value: "K", label: "Key", data: { kind: "card" } });
  const add = read("settings/VaultAdd.tsx");
  assert.match(add, /props\.onSaved\?\.\(\{ name: n, label: called, kind \}\);/, "what is told of an entry saved is never its value");
  assert.match(add, /attach\(vaultChip\(e\.name, e\.label, e\.kind\)\)/);
  assert.match(read("thread/slash/VaultPicker.tsx"), /props\.onPick\(\{ name: e\.name, label: entryTitle\(e\), kind: e\.kind \}\)/);
});

test("the composer something was opened over: the one with the focus, while it takes chips and shows the same draft", (t) => {
  // A page of its own: its frames run as they are asked for (`frame`), its listeners by hand.
  const page = { activeElement: null };
  const heard = new Map();
  let frames = [];
  const frame = () => frames.splice(0).forEach((f) => f());
  const stand = { document: { get activeElement() { return page.activeElement; }, addEventListener() {}, removeEventListener() {} }, window: { addEventListener: (n, f) => heard.set(n, f), removeEventListener: (n) => heard.delete(n) }, requestAnimationFrame: (f) => frames.push(f) };
  const had = Object.fromEntries(Object.keys(stand).map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]));
  for (const [k, v] of Object.entries(stand)) Object.defineProperty(globalThis, k, { value: v, configurable: true, writable: true });
  t.after(() => { for (const [k, d] of Object.entries(had)) d ? Object.defineProperty(globalThis, k, d) : delete globalThis[k]; });
  const made = (over = {}) => {
    const c = { at: "thr_1", takes: true, on: true, calls: [], words: "Use  now", sel: { start: 4, end: 4 }, el: { isConnected: true, contains: (x) => x === c.caret }, caret: {}, ...over };
    c.api = {
      field: () => (c.on ? c.el : undefined),
      draft: () => c.at,
      takesChips: () => c.takes,
      words: () => c.words,
      caret: () => c.sel,
      insert: (x, at) => (c.calls.push(["insert", x, at]), (c.words = "Use # now"), (c.sel = { start: 6, end: 6 })),
      focus: (at) => (c.calls.push(["focus", at]), (page.activeElement = c.inert ? null : c.caret)),
    };
    c.off = HOLD.registerComposer(c.api);
    return c;
  };
  const a = made();
  const b = made({ at: "thr_2" });
  assert.equal(HOLD.focusedComposer(null), null);
  assert.equal(HOLD.focusedComposer({ matches: () => false }), null, "the focus elsewhere: saved to the vault alone");
  const hold = HOLD.focusedComposer(b.caret);
  // The browser puts the caret at the start as the focus is handed back: the hold keeps where it was, and is.
  b.sel = { start: 0, end: 0 };
  assert.equal(hold.attach("chip"), true);
  b.sel = { start: 0, end: 0 };
  b.inert = true;
  hold.focus();
  frame();
  frame();
  b.inert = false;
  frame();
  frame();
  const there = { start: 6, end: 6 };
  assert.deepEqual([a.calls, b.calls], [[], [["insert", "chip", { start: 4, end: 4 }], ["focus", there], ["focus", there], ["focus", there]]], "asked until the page lets it, and no more");
  assert.equal(heard.size, 0, "nothing left listening");
  b.calls = [];
  // Words changed meanwhile (another tab): where they stand now, never a place in words gone.
  b.sel = { start: 2, end: 5 };
  const later = HOLD.focusedComposer(b.caret);
  b.words = "Other";
  assert.equal(later.attach("chip"), true);
  // A run selected is never written over: after it. A key meanwhile is the member's.
  b.sel = { start: 2, end: 5 };
  assert.equal(HOLD.focusedComposer(b.caret).attach("chip"), true);
  assert.deepEqual(b.calls, [["insert", "chip", null], ["insert", "chip", { start: 5, end: 5 }]]);
  later.focus();
  heard.get("keydown")();
  frame();
  assert.equal(b.calls.length, 2, "a key typed meanwhile: left alone");
  b.takes = false;
  assert.equal(hold.attach("chip"), false, "a queued message edited since takes words only");
  assert.equal(HOLD.focusedComposer(b.caret), null);
  b.takes = true;
  b.at = "thr_3";
  assert.equal(hold.attach("chip"), false, "another draft shown since");
  hold.focus();
  frame();
  b.at = "thr_2";
  b.off();
  assert.equal(hold.attach("chip"), false, "gone since");
  assert.equal(b.calls.length, 2, "nothing put in, no focus moved");
  // A tap on Search takes the focus first: the composer it left counts, for the length of a press, never from a field.
  const button = { matches: () => false };
  HOLD.noteFocusLeft(a.caret, 1000);
  assert.ok(HOLD.focusedComposer(button, 1300) && HOLD.focusedComposer(null, 1300));
  assert.equal(HOLD.focusedComposer({ matches: () => true }, 1300), null, "another field has the focus");
  assert.equal(HOLD.focusedComposer(button, 1001 + HOLD.PRESS_MS), null, "left a while ago");
  a.off();
});

test("the picker offers what an agent can ask for: never an entry gone from its password manager, nor one whose sync could not be read", () => {
  const e = (name, over = {}) => ({ name, kind: "password", label: null, meta: null, policy: null, ...over });
  assert.deepEqual(I.attachable([e("A"), e("GONE", { upstream_deleted: true, sync_state: "tombstoned" }), e("B", { sync_state: "conflict" })]).map((x) => x.name), ["A", "B"]);
  // Told to no thread either (SEC-7A), its source known or not.
  assert.deepEqual(I.attachable([e("A"), e("LOST", { provenance_unread: true }), e("KNOWN", { provenance_unread: true, source_id: "vs_a", read_only: true })]).map((x) => x.name), ["A"]);
  assert.deepEqual(I.attachable(null), []);
  // With none to offer: words typed find none; a vault whose logins can't be read is not an empty one.
  const lost = [e("LOST", { provenance_unread: true })];
  assert.equal(I.noneSaid(lost, " "), "thread.slash.vaultFault");
  assert.equal(I.noneSaid(lost, "git"), "thread.box.noMatch");
  for (const kept of [[], null, [e("GONE", { upstream_deleted: true })]]) assert.equal(I.noneSaid(kept, ""), "thread.slash.vaultEmpty");
  // The hub's answer read as the app reads it: a tombstoned one is told as gone, whichever way it says so.
  assert.match(read("settings/vaultParts.tsx"), /o\.upstream_deleted === true \|\| o\.sync_state === "tombstoned" \? \{ upstream_deleted: true \}/);
  assert.match(read("thread/slash/VaultPicker.tsx"), /attachable\(vaultEntries\(\)\)[\s\S]*t\(noneSaid\(vaultEntries\(\), query\(\)\)\)/);
});

test("Add item to vault: offered where the hub offers it, found by what is kept there, one effect", () => {
  C.resetPaletteRegistry();
  const ctx = (over) => ({ project: null, screen: "needs", thread: null, theme: "dark", shown: "dark", asks: { count: 0, first: null }, deliverable: { beside: false, screen: false }, idle: [], apple: true, newShortcutWorks: true, ...over });
  assert.ok(!C.paletteCommands(ctx()).some((c) => c.id === "vault.add"), "a hub that does not say it: never drawn");
  const cmds = C.paletteCommands(ctx({ vaultAdd: true }));
  for (const q of ["vault", "add item", "secret", "password", "api key", "totp", "otp", "credential"]) assert.equal(C.matchCommands(cmds, q)[0]?.id, "vault.add", q);
  assert.equal(C.matchCommands(cmds, "new")[0].id, "new", "New thread keeps its word");
  const calls = [];
  cmds.find((c) => c.id === "vault.add").run(ctx(), { addToVault: () => calls.push("add") });
  assert.deepEqual(calls, ["add"]);
  const search = read("search/Search.tsx");
  assert.match(read("search/state.ts"), /if \(on && !open\(\)\) from = focusedComposer\(\);\s*setOpenNow\(on\);/, "the composer is read before the palette's field takes the focus");
  assert.match(search, /vaultAdd: hasFeature\("composer_superpowers"\) && vaultOwner\(\)/, "the hub takes a save from the owner alone");
  assert.match(read("thread/slash/VaultPicker.tsx"), /<Show when=\{owner\(\)\}>\s*<CommandItem class="mni vpk-r vpk-add"/);
});

// ---- the app -------------------------------------------------------------------------------------------------------

async function appOn(t, env, opts = {}) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J(env);
  try {
    return await openApp({ ...opts, signal: t.signal });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}
const HUB = resolve(here, "../../../target/release/pill-hub");
const hubCmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());

const KEYS = { Enter: 13, Escape: 27, ArrowDown: 40, ArrowUp: 38, ArrowLeft: 37, Backspace: 8, k: 75 };
async function key(app, k, modifiers = 0) {
  const code = k === "k" ? "KeyK" : k;
  const e = { key: k, code, modifiers, windowsVirtualKeyCode: KEYS[k], nativeVirtualKeyCode: KEYS[k] };
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...e });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...e });
}
const insert = (app, text) => app.send("Input.insertText", { text });
async function typed(app, words) {
  await app.run(`(() => { const t = document.querySelector('#msg'); t.focus(); t.value = ''; t.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'deleteContentBackward' })); return true; })()`);
  if (words) await insert(app, words);
}
const value = `document.querySelector('#msg').value`;
const inWords = `document.querySelector('#msg').contains(document.activeElement)`;
const chips = `[...document.querySelectorAll('.rte .ich[data-type="vault"]')].map((c) => c.querySelector('.icht').textContent)`;
const rows = `[...document.querySelectorAll('.vpk .vpk-r')].map((r) => r.querySelector('.pkn, .vi-t').textContent)`;
const lit = `document.querySelector('.vpk .vpk-r[data-highlighted] :is(.pkn, .vi-t)')?.textContent`;
const sheet = `document.querySelector('.vt-add')`;
const fill = (sel, v) => `(() => { const i = document.querySelector(${J(sel)}); const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(i), 'value').set; set.call(i, ${J(v)}); i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
const spy = `(() => { const p = __pill.the(); if (p.__spy) return true; const o = p.send.bind(p); p.__spy = true; window.__sent = []; p.send = (n, a, x) => { window.__sent.push([n, a]); return o(n, a, x); }; return true; })()`;

test("in the app: /vault attaches an entry, its Add row and the palette's save one into the composer; sent as a chip", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, { PILL_HUB_FEATURES: "composer_superpowers" }, { listen: true });
  // The caret is given back within a frame or two of the focus: a hand is never that quick.
  const settle = () => new Promise((r) => setTimeout(r, 300));
  const VALUES = ["hunter2-github-value", "4242424242424242", "pw-added-from-the-picker", "sk-added-from-the-palette", "pw-saved-from-nowhere"];
  const until = (cond, what, ms = 10_000) =>
    app.until(cond, ms).catch(async (e) => {
      throw new Error(`${what}: ${e.message}: ${J(await app.run(`({ value: document.querySelector('#msg')?.value, rows: ${rows}, sheet: ${sheet}?.textContent, focus: document.activeElement?.outerHTML?.slice(0, 160), hash: location.hash })`))}`);
    });
  try {
    // The demo's own two go, so the list is these alone.
    for (const name of ["demo/imessage-token", "demo/imessage-webhook"]) hubCmd(app.hub, "secret.delete", { name });
    for (const s of [
      { name: "GITHUB", kind: "password", label: "GitHub", value: J({ v: 1, kind: "password", username: "sam", password: VALUES[0] }) },
      { name: "TRAVEL_CARD", kind: "card", label: "Travel card", value: J({ v: 1, kind: "card", cardholder: "Sam Doe", number: VALUES[1], exp_month: 12, exp_year: 2031, cvv: "123" }) },
      { name: "npm_PUBLISH_TOKEN_1", kind: "api_key", value: "npm-value" },
    ]) hubCmd(app.hub, "secret.save", s);
    const project = app.world.projects[0];
    await until(`(__pill.the().status.features ?? []).includes("feat:composer_superpowers")`, "offered", 30_000);
    await app.run(spy);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
    await until(`!!document.querySelector('.comp #msg')`, "the composer");

    step("/vault opens the picker: every entry told apart as Settings tells it: whose it is, a card's end, never a value");
    await typed(app, "Deploy with /vault");
    await until(`!!document.querySelector('.slp [role=option]:not([hidden])')`, "the / list");
    await key(app, "Enter");
    await until(`${rows}.length === 4 && document.activeElement?.matches('.vpk input')`, "the picker");
    assert.deepEqual(await app.run(rows), ["GitHub", "npm_PUBLISH_TOKEN_1", "Travel card", "Add item to vault"]);
    const words = await app.run(`document.querySelector('.vpk').textContent`);
    assert.ok(words.includes("Visa 4242") && words.includes("API key") && words.includes("sam"), words);
    for (const v of VALUES) assert.ok(!words.includes(v), "no value drawn");

    step("the keys walk it, Escape gives the words back with the caret where it was");
    await until(`${lit} === 'GitHub'`, "the first row lit");
    await key(app, "ArrowDown");
    await until(`${lit} === 'npm_PUBLISH_TOKEN_1'`, "down");
    await key(app, "ArrowUp");
    await until(`${lit} === 'GitHub'`, "up");
    await insert(app, "zzz");
    await until(`${rows}.length === 1 && document.querySelector('.vpk-x').textContent.includes('No match')`, "no match");
    await key(app, "Escape");
    await until(`!document.querySelector('.vpk') && ${inWords}`, "closed at one Escape");
    assert.equal(await app.run(value), "Deploy with");

    step("found by a card's last four, taken with Enter: a chip at the caret, and the words go on after it");
    await insert(app, " /vault");
    await until(`!!document.querySelector('.slp [role=option]:not([hidden])')`, "the / list again");
    await key(app, "Enter");
    await until(`document.activeElement?.matches('.vpk input')`, "the picker again");
    await insert(app, "4242");
    await until(`${rows}.length === 2 && ${lit} === 'Travel card'`, "the card alone");
    await key(app, "Enter");
    await until(`${chips}.join() === 'Travel card' && ${inWords}`, "the chip");
    await insert(app, "and ");
    assert.equal(await app.run(value), "Deploy with [[pill:vault:TRAVEL_CARD:Travel card]] and ");

    step("the picker's Add row: saved there, attached here");
    await insert(app, "/vault");
    await until(`!!document.querySelector('.slp [role=option]:not([hidden])')`, "the / list");
    await key(app, "Enter");
    await until(`${rows}.length === 4`, "the picker");
    await key(app, "ArrowUp");
    await until(`${lit} === 'Add item to vault'`, "Up from the first is the last");
    await key(app, "Enter");
    await until(`!!${sheet} && document.activeElement?.id === 'vt-label'`, "the sheet");
    assert.match(await app.run(`${sheet}.textContent`), /Add to vault\s*Attaches to composer/);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.vt-kinds [role=radio]')].map((r) => [r.textContent, r.getAttribute('aria-checked')])`), [["Password", "true"], ["Card", "false"], ["API key", "false"], ["One-time code", "false"]]);
    await insert(app, "Staging db");
    await app.run(fill('.vt-add input[id*="password"], .vt-add [data-covered]', VALUES[2]));
    await app.run(`[...document.querySelectorAll('.vt-add .u-sheet-f button')].pop().click()`);
    await until(`!${sheet} && ${chips}.includes('Staging db') && ${inWords}`, "saved and attached");
    await until(`document.body.textContent.includes('Staging db saved to vault')`, "said by its name");
    assert.equal(await app.run(value), "Deploy with [[pill:vault:TRAVEL_CARD:Travel card]] and [[pill:vault:STAGING_DB:Staging db]] ");

    step("⌘K from the words: another kind picked empties the last one's fields; saved, attached at the caret");
    await key(app, "k", 2);
    await until(`!!document.querySelector('.srw .pcm input') && document.activeElement?.matches('.srw .pcm input')`, "the palette");
    await insert(app, "vault");
    await until(`document.querySelector('.srw .rr[aria-selected=true] .rn')?.textContent === 'Add item to vault'`, "the command");
    await key(app, "Enter");
    await until(`!!${sheet} && !document.querySelector('.srw .pcm') && document.activeElement?.id === 'vt-label'`, "the sheet over the thread");
    assert.match(await app.run(`${sheet}.textContent`), /Attaches to composer/);
    await insert(app, "Stripe");
    // The switcher stays where it is whatever kind is picked, so it never moves from under the pointer.
    const tops = [];
    for (const kind of ["Card", "API key", "One-time code", "Password"]) {
      await app.run(`[...document.querySelectorAll('.vt-kinds [role=radio]')].find((r) => r.textContent === ${J(kind)}).click()`);
      await settle();
      tops.push(Math.round(await app.run(`document.querySelector('.vt-kinds').getBoundingClientRect().top`)));
    }
    assert.equal(new Set(tops).size, 1, `the kind switcher moved: ${tops}`);
    await app.run(fill('.vt-add [data-covered]', "typed-as-a-password"));
    await app.run(`[...document.querySelectorAll('.vt-kinds [role=radio]')].find((r) => r.textContent === 'API key').click()`);
    await until(`/API key/.test(${sheet}.querySelector('.vt-add-f').textContent) && !${sheet}.textContent.includes('Username')`, "the API key's field");
    assert.equal(await app.run(`document.querySelector('.vt-add [data-covered]').value`), "", "never carried over");
    assert.equal(await app.run(`document.querySelector('#vt-label').value`), "Stripe", "its name stays");
    await app.run(fill('.vt-add [data-covered]', VALUES[3]));
    await app.run(`[...document.querySelectorAll('.vt-add .u-sheet-f button')].pop().click()`);
    await until(`!${sheet} && ${chips}.includes('Stripe') && ${inWords}`, "saved and attached");
    const attached = "Deploy with [[pill:vault:TRAVEL_CARD:Travel card]] and [[pill:vault:STAGING_DB:Staging db]] [[pill:vault:STRIPE:Stripe]] ";
    assert.equal(await app.run(value), attached);
    await settle();
    await insert(app, "now ");
    const draft = `${attached}now `;
    assert.equal(await app.run(value), draft, "typing goes on after the chip");

    step("nothing found: Add opens with no name, whatever was looked for: a card's number, a one-time code's seed, a word");
    for (const sought of ["4000 0566 5566 5556", "JBSWY3DPEHPK3PXQ", "heroku"]) {
      await insert(app, "/vault");
      await until(`!!document.querySelector('.slp [role=option]:not([hidden])')`, "the / list");
      await key(app, "Enter");
      await until(`document.activeElement?.matches('.vpk input')`, "the picker");
      await insert(app, sought);
      await until(`${lit} === 'Add item to vault' && ${rows}.length === 1`, "Add alone");
      await key(app, "Enter");
      await until(`!!${sheet} && document.activeElement?.id === 'vt-label'`, "the sheet");
      await settle();
      assert.deepEqual(await app.run(`[document.querySelector('#vt-label').value, !!document.querySelector('.vt-add .vt-ref')]`), ["", false], `no name from ${sought}`);
      if (sought === "heroku") break;
      await app.run(`[...document.querySelectorAll('.vt-add .u-sheet-f button')][0].click()`);
      await until(`!${sheet} && ${inWords}`, "closed, the words focused");
      await settle();
      // The space before a `/query` goes with it.
      await insert(app, " ");
      assert.equal(await app.run(value), draft);
    }

    step("⌘K over the sheet leaves it, and where it attaches, as they were");
    await insert(app, "Heroku staging");
    await until(`document.querySelector('#vt-label').value === 'Heroku staging'`, "named");
    await key(app, "k", 2);
    await until(`document.activeElement?.matches('.srw .pcm input')`, "the palette over the sheet");
    await insert(app, "vault");
    await until(`document.querySelector('.srw .rr[aria-selected=true] .rn')?.textContent === 'Add item to vault'`, "the command");
    await key(app, "Enter");
    await until(`!document.querySelector('.srw .pcm') && !!${sheet}`, "back to the sheet");
    assert.match(await app.run(`${sheet}.textContent`), /Attaches to composer/, "still the composer's");
    assert.equal(await app.run(`document.querySelector('#vt-label').value`), "Heroku staging", "what was typed stays");
    await app.run(`[...document.querySelectorAll('.vt-add .u-sheet-f button')][0].click()`);
    await until(`!${sheet} && ${inWords}`, "closed, the words focused");
    await settle();
    // The space before a `/query` goes with it.
    assert.equal(await app.run(value), draft.trimEnd());
    await insert(app, " ");
    assert.equal(await app.run(value), draft);

    step("the head's Search pressed from the words counts as from them, though the press took the focus");
    const at0 = await app.run(`(() => { const r = [...document.querySelectorAll('button[aria-label="Search"][aria-haspopup="dialog"]')].find((b) => b.getClientRects().length).getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at0, button: "left", clickCount: 1 });
    await until(`document.activeElement?.matches('.srw .pcm input')`, "the palette");
    await insert(app, "vault");
    await until(`document.querySelector('.srw .rr[aria-selected=true] .rn')?.textContent === 'Add item to vault'`, "the command");
    await key(app, "Enter");
    await until(`!!${sheet} && ${sheet}.textContent.includes('Attaches to composer')`, "attaches");
    await app.run(`[...document.querySelectorAll('.vt-add .u-sheet-f button')][0].click()`);
    await until(`!${sheet} && ${inWords}`, "closed, the words focused");
    assert.equal(await app.run(value), draft);

    step("Cancel attaches nothing, gives the words back with the caret where it was and leaves nothing typed");
    await settle();
    for (let i = 0; i < 4; i++) await key(app, "ArrowLeft");
    await settle();
    await key(app, "k", 2);
    await until(`document.activeElement?.matches('.srw .pcm input')`, "the palette");
    await insert(app, "vault");
    await until(`document.querySelector('.srw .rr[aria-selected=true] .rn')?.textContent === 'Add item to vault'`, "the command");
    await key(app, "Enter");
    await until(`!!${sheet} && document.activeElement?.id === 'vt-label'`, "the sheet");
    await app.run(fill('.vt-add [data-covered]', "typed-then-cancelled"));
    await app.run(`[...document.querySelectorAll('.vt-add .u-sheet-f button')][0].click()`);
    await until(`!${sheet} && ${inWords}`, "closed");
    assert.equal(await app.run(value), draft);
    await settle();
    await insert(app, "z");
    assert.equal(await app.run(value), `${attached}znow `, "the caret where it was, among the words");
    await key(app, "Backspace");
    await until(`${value} === ${J(draft)}`, "taken out again");

    step("a reload keeps the chips and their marks; no value is on the device");
    await app.send("Page.reload", {});
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
    await app.run(spy);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
    await until(`${chips}.length === 3`, "the chips after a reload", 15_000);
    assert.equal((await app.run(value)).trim(), draft.trim());
    await until(`[...document.querySelectorAll('.rte .ich[data-type="vault"] use')].map((u) => u.getAttribute('href')).filter((h) => h !== '#i-x').join() === '#i-card,#i-key,#i-code'`, "each kind's mark, read from the vault");
    const kept = await app.run(`JSON.stringify({ ...localStorage })`);
    for (const v of [...VALUES, "typed-as-a-password", "typed-then-cancelled"]) assert.ok(!kept.includes(v), "no value kept on the device");

    step("copied out, a chip is what it is called");
    const copied = await app.run(`(() => { const t = document.querySelector('#msg'); t.focus(); t.select(); return new Promise((done) => setTimeout(() => { const d = new DataTransfer(); t.dispatchEvent(new ClipboardEvent('copy', { clipboardData: d, bubbles: true, cancelable: true })); done([d.getData('text/plain'), d.getData('text/html')]); }, 200)); })()`);
    assert.match(copied[0], /Deploy with Travel card and Staging db Stripe/);
    for (const v of VALUES) assert.ok(!copied.join().includes(v));

    step("sent as links with nothing listed beside them, drawn as chips that open the entry's page");
    await app.run(`(document.querySelector('form.comp').requestSubmit(), true)`);
    await until(`window.__sent.some(([n]) => n === 'thread.send')`, "the send");
    const sent = await app.run(`window.__sent.find(([n]) => n === 'thread.send')[1].text`);
    assert.equal(sent, "Deploy with [vault: Travel card (TRAVEL_CARD)](pill-vault://TRAVEL_CARD) and [vault: Staging db (STAGING_DB)](pill-vault://STAGING_DB) [vault: Stripe (STRIPE)](pill-vault://STRIPE) now");
    await until(`document.querySelectorAll('.msgs .ech[data-vault]').length === 3`, "the chips in the message", 15_000);
    assert.ok(!(await app.run(`document.querySelector('.msgs').textContent`)).includes("pill-vault://"));
    await until(`location.hash.includes('thr_')`, "the thread");
    const thread = await app.run(`location.hash`);
    await app.run(`document.querySelector('.msgs .ech[data-vault="STAGING_DB"]').click()`);
    await until(`/settings\\/vault\\/STAGING_DB/.test(location.hash)`, "its page");

    step("⌘K anywhere else saves to the vault alone, over the screen shown");
    const at = await app.run(`location.hash`);
    await key(app, "k", 2);
    await until(`document.activeElement?.matches('.srw .pcm input')`, "the palette");
    await insert(app, "vault");
    await until(`document.querySelector('.srw .rr[aria-selected=true] .rn')?.textContent === 'Add item to vault'`, "the command");
    await key(app, "Enter");
    await until(`!!${sheet} && document.activeElement?.id === 'vt-label'`, "the sheet");
    assert.ok(!(await app.run(`${sheet}.textContent`)).includes("Attaches to composer"));
    await insert(app, "Solo");
    await app.run(fill('.vt-add [data-covered]', VALUES[4]));
    await app.run(`[...document.querySelectorAll('.vt-add .u-sheet-f button')].pop().click()`);
    await until(`!${sheet} && document.body.textContent.includes('Solo saved to vault')`, "saved, said");
    assert.equal(await app.run(`location.hash`), at, "the screen stays");

    step("under a finger a tap opens the chip it lands on, though each chip's reach runs over the line above and below");
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.run(`(location.hash = ${J(thread)}, true)`);
    await until(`document.querySelectorAll('.msgs .utx .ech[data-vault]').length === 3 && matchMedia('(pointer: coarse)').matches`, "the message again", 15_000);
    // Narrow, so its chips stand one over the other; a toast still up is out of the way of the points looked at.
    await app.run(`(document.querySelector('.u-toasts')?.style.setProperty('display', 'none'), document.querySelector('.msgs .utx:has(.ech[data-vault])').style.width = '150px', true)`);
    await settle();
    const taps = await app.run(`(() => {
      const all = [...document.querySelectorAll('.msgs .utx .ech[data-vault]')];
      all[1].scrollIntoView({ block: 'center' });
      const box = all.map((c) => c.getBoundingClientRect());
      const stacked = box.some((a, i) => box.some((b, j) => j !== i && b.top > a.top && b.top - a.bottom < 13 && Math.min(a.right, b.right) - Math.max(a.left, b.left) > 20));
      const wrong = [];
      all.forEach((c, i) => { for (const y of [box[i].top + 2, (box[i].top + box[i].bottom) / 2, box[i].bottom - 2]) for (const x of [box[i].left + 12, (box[i].left + box[i].right) / 2, box[i].right - 12]) { const at = document.elementFromPoint(x, y)?.closest('.ech'); if (at !== c) wrong.push([c.textContent, at?.textContent ?? null]); } });
      return { stacked, wrong };
    })()`);
    assert.deepEqual(taps, { stacked: true, wrong: [] });

    step("the page threw nothing on the way");
    assert.deepEqual(app.said.filter((s) => /is not a function|REACTIVITY_HALTED/.test(s.text)).map((s) => s.text.slice(0, 300)), []);
  } finally {
    await app.close();
  }
});

test("on a hub that does not offer it: no command in the palette, and a chip in a draft still goes with its words", { timeout: 180_000 }, async (t) => {
  const app = await appOn(t, { PILL_HUB_FEATURES: "-composer_superpowers" });
  try {
    const project = app.world.projects[0];
    await app.until(`Array.isArray(__pill.the().status.features)`, 30_000);
    await app.run(spy);
    await app.run(`(localStorage.setItem(${J(`pill:draft:new:${project}`)}, 'Use [[pill:vault:GITHUB:GitHub]]'), true)`);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
    await app.until(`${chips}.length === 1`, 15_000);
    await app.run(`(document.querySelector('#msg').focus(), true)`);
    await key(app, "k", 2);
    await app.until(`document.activeElement?.matches('.srw .pcm input')`, 10_000);
    await insert(app, "vault");
    await new Promise((r) => setTimeout(r, 400));
    assert.equal(await app.run(`[...document.querySelectorAll('.srw .rr.pa .rn')].some((r) => r.textContent === 'Add item to vault')`), false);
    await key(app, "Escape");
    await key(app, "Escape");
    await app.until(`!document.querySelector('.srw .pcm')`, 10_000);
    await app.run(`(document.querySelector('form.comp').requestSubmit(), true)`);
    await app.until(`window.__sent.some(([n, a]) => n === 'thread.send' && a.text === 'Use [vault: GitHub (GITHUB)](pill-vault://GITHUB)')`, 15_000);
  } finally {
    await app.close();
  }
});
