// Why Settings' Vault kept what it had, and what goes as a name is taken (settings/vaultRefusal.ts), with no page: a value
// that no longer reads says what to do about it, by where the login is from, and no other refusal is taken for it; the
// question before a name is written over says what stays of a login and a card. Drawn and pressed:
// vault-sources-browser.test.mjs.

import { test, afterEach } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const read = (p) => readFileSync(resolve(HERE, p), "utf8");
const CHINESE = 'import { words as CN } from "./catalogs/zh-CN/index"; import { words as TW } from "./catalogs/zh-TW/index"; const wordsOf = (l, n) => ({ "zh-CN": CN, "zh-TW": TW })[l]?.[n];';
const [R, L] = await loadMany(["settings/vaultRefusal", "i18n/current"], { "@pill/sync": 'import { PROVIDER_INFO } from "../../../sync/src/vault";', "./catalogs": CHINESE });

const UNREAD = "the kept secret could not be read";
const own = { source_id: null, provider: null };
const synced = { source_id: "vs_1", provider: "keepassxc" };
afterEach(() => L.localeReadBy(() => "en"));

test("a value that no longer reads says nothing changed and to delete it and add it again", () => {
  const says = "Pill can't read what is saved here, so nothing was changed. Delete it, then add it again.";
  for (const entry of [own, null, undefined, { source_id: "vs_1", provider: null }]) assert.equal(R.saveRefused(UNREAD, entry), says);
  assert.equal(R.saveRefused(`invalid: ${UNREAD}`, own), says, "however the hub puts it");
});

test("a synced login that no longer reads is changed in its manager: deleted here it would go there too", () => {
  const said = R.saveRefused(UNREAD, synced);
  assert.equal(said, "Pill can't read what is saved here, so nothing was changed. Change it in KeePassXC, then sync.");
  assert.ok(!/delete/i.test(said));
});

test("no other refusal is taken for it: a store not read just now takes the same save again", () => {
  for (const reason of ["keys.db: not read just now", "`BANK` could not be read, so it is never written over: keep this one under a new name", "the kept secret is held", ""]) {
    for (const entry of [own, synced]) {
      const said = R.saveRefused(reason, entry);
      assert.ok(said && !/Delete it|then sync/.test(said), `${reason}: ${said}`);
    }
  }
  assert.equal(R.saveRefused("", own), "Not saved", "never nothing at all");
});

test("the hub says it in these words", () => {
  const hub = read("../../../crates/hub/src/vault.rs");
  assert.ok(hub.includes(`const KEPT_UNREAD: &str = "${UNREAD}";`));
});

test("taking a name says what stays: a login's notes and code, a card's billing details and notes, else nothing", () => {
  const all = "The value kept under this name goes. Nothing can bring it back.";
  assert.equal(R.replaceLead("password", { kind: "password" }), "The login kept under this name goes, except any notes and one-time code. Nothing can bring it back.");
  assert.equal(R.replaceLead("card", { kind: "card" }), "The card kept under this name goes, except any billing details and notes. Nothing can bring it back.");
  for (const [kind, kept] of [["api_key", "api_key"], ["totp", "totp"], ["password", "card"], ["card", "password"], ["api_key", "password"], ["password", "api_key"]]) assert.equal(R.replaceLead(kind, { kind: kept }), all, `${kind} over ${kept}`);
  for (const none of [null, undefined]) assert.equal(R.replaceLead("password", none), all, "nothing known of what is kept: nothing promised");
});

test("each is said in both Chinese catalogs, its manager named", () => {
  for (const locale of ["zh-CN", "zh-TW"]) {
    L.localeReadBy(() => locale);
    const said = [R.saveRefused(UNREAD, own), R.saveRefused(UNREAD, synced), R.replaceLead("password", { kind: "password" }), R.replaceLead("card", { kind: "card" }), R.replaceLead("api_key", { kind: "api_key" })];
    assert.equal(new Set(said).size, said.length, `${locale}: each its own`);
    for (const words of said) assert.ok(/[\u4e00-\u9fff]/.test(words) && !/[{}]/.test(words), `${locale}: ${words}`);
    assert.ok(said[1].includes("KeePassXC"), locale);
  }
});
