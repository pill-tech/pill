// The vault's typed secrets in the app (VC-3): the `/secret` page's link taken out of the address before anything is
// drawn, and read whole; a `secret` part's kind, label and fields as its card draws them; and guards on the source that
// keep a value out of every place it must never reach (storage, the outbox, a log, a signal).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { SECRET_FORM, asEnglish } from "./i18n-english.mjs";
import { load, loadMany } from "./ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(HERE, "../src");
const src = (p) => readFileSync(resolve(SRC, p), "utf8");
const code = (p) => src(p).replace(/^\s*\/\/.*$/gm, "").replace(/\/\*[\s\S]*?\*\//g, "");

const L = await load("home/relayLink");
const W = await load("asks/secretWords");
const FW = await load("secret-form/words");
const FA = await load("secret-form/assistant");

const KEY = "A".repeat(42) + "Q";
const HUB = "abcdefghijklmnopqrstuvwxyz234567";

test("the /secret page takes its link out of the address at once, and reads it whole", () => {
  assert.ok(L.isSecretPath("/secret"));
  assert.ok(L.isSecretPath(`/secret/${HUB}`));
  assert.ok(!L.isSecretPath("/secrets"));
  assert.ok(!L.isSecretPath("/pair/x"));
  const replaced = [];
  const got = L.takeSecretLink(
    { pathname: "/secret", search: `?relay=https%3A%2F%2Fpill.link&hub=${HUB}&mode=paper`, hash: `#k=${KEY}&t=sit_0123456789abcdef`, href: "", origin: "https://app.pill.link" },
    (u) => replaced.push(u),
  );
  assert.deepEqual(got, { relay: "https://pill.link", hub: HUB, k: KEY, t: "sit_0123456789abcdef", origin: "https://app.pill.link" });
  assert.deepEqual(replaced, ["https://app.pill.link/secret?mode=paper"], "no fragment, no relay, no hub: any other query kept");
  // Opened straight at the hub's own address, the hub id in the path.
  const direct = L.takeSecretLink({ pathname: `/secret/${HUB}`, search: "", hash: `#k=${KEY}&t=sit_0123456789abcdef`, href: "", origin: "https://relay.example.org" }, () => {});
  assert.equal(direct.hub, HUB);
  // The form's own origin (`secrets.pill.link/<hub>`): pill.link unless the query names another relay; the path stays.
  const own = [];
  const hosted = L.takeSecretLink({ pathname: `/${HUB}`, search: "", hash: `#k=${KEY}&t=sit_0123456789abcdef`, href: "", origin: "https://secrets.pill.link" }, (u) => own.push(u), { defaultRelay: "https://pill.link" });
  assert.deepEqual(hosted, { relay: "https://pill.link", hub: HUB, k: KEY, t: "sit_0123456789abcdef", origin: "https://secrets.pill.link" });
  assert.deepEqual(own, [`https://secrets.pill.link/${HUB}`]);
  const other = L.takeSecretLink({ pathname: `/${HUB}`, search: "?relay=https%3A%2F%2Frelay.example.org", hash: `#k=${KEY}&t=x`, href: "", origin: "https://secrets.pill.link" }, () => {}, { defaultRelay: "https://pill.link" });
  assert.equal(other.relay, "https://relay.example.org", "a named relay is kept, for the form to confirm");
  // No fragment: nothing taken, the address left alone.
  const none = [];
  assert.equal(L.takeSecretLink({ pathname: "/secret", search: "", hash: "", href: "", origin: "https://app.pill.link" }, (u) => none.push(u)), null);
  assert.deepEqual(none, []);
  // A browser refusing the address: the link is still read.
  assert.ok(L.takeSecretLink({ pathname: "/secret", search: "", hash: `#k=${KEY}&t=x`, href: "", origin: "https://app.pill.link" }, () => { throw new Error("refused"); }));
});

test("main.tsx takes a secret link before it looks for a pairing link", () => {
  const main = code("main.tsx");
  const at = main.indexOf("if (isSecretPage(location))");
  assert.ok(at > 0, "main routes /secret");
  assert.ok(at < main.indexOf("const c = await config();"), "before config() reads the fragment as a pairing link");
  assert.ok(main.indexOf("takeSecretLink(location", at) < main.indexOf('import("./secret-form/SecretForm")', at), "the link leaves the address before the form's chunk is even asked for");
});

test("a secret part's kind, label and fields", () => {
  const s = W.secretSpec({ name: "TRAVEL_CARD", secret_kind: "card", label: "Travel card", fields: [] });
  assert.equal(s.kind, "card");
  assert.equal(s.label, "Travel card");
  assert.ok(W.isTypedSecret(s));
  assert.equal(W.secretQuestion(s), "Add a card: Travel card");
  const plain = W.secretSpec({ name: "github-token" });
  assert.equal(plain.kind, "generic");
  assert.ok(!W.isTypedSecret(plain));
  assert.equal(W.secretQuestion(plain), "Add the secret github-token");
  assert.ok(!W.isTypedSecret(W.secretSpec({ name: "k", secret_kind: "api_key" })), "an API key stays one sealed field");
  assert.equal(W.secretSpec({ name: "x", secret_kind: "nonsense" }).kind, "generic");
  assert.equal(FW.saveWord("card"), "Save card", "in the app, the member's own hub saves it");
  assert.equal(FW.expiresWords(Date.now() + 14 * 60_000 + 5_000), "14 min left");
  assert.equal(FW.expiresWords(Date.now() - 1), "Expired");
});

test("the /secret page says where the secret goes: sent to the assistant its hub names, else to the hub, never saved by pill.dev", () => {
  const words = { card: "card", password: "password", totp: "key", api_key: "API key", generic: "secret", custom: "secret" };
  for (const [kind, what] of Object.entries(words)) {
    assert.equal(FW.sendWord(kind, "Atlas"), `Send ${what} to Atlas`);
    // An older hub names no assistant; a name too long for a button is in the band alone, and the hub is not said for it.
    for (const none of [undefined, null, "", "  "]) assert.equal(FW.sendWord(kind, none), `Send ${what} to hub`);
    assert.equal(FW.sendWord(kind, "A".repeat(29)), `Send ${what}`);
    assert.equal(FW.sendWord(kind, "A".repeat(28)), `Send ${what} to ${"A".repeat(28)}`);
  }
  const form = asEnglish(code("secret-form/SecretForm.tsx"), SECRET_FORM);
  assert.ok(!/\bsaveWord\b|Saved|Hub vault|Claims/.test(form), "nothing is said to be saved, or claimed");
  assert.match(form, /sendWord\(kind, assistant\(\)\.name\)/);
  // Named by the hub, the assistant is the band's title; else the hub is. Sent, it is the page's.
  assert.match(form, /const to = \(\) => \(state\(\)\.at === "form" \|\| state\(\)\.at === "done" \|\| \(\(share\(\) \|\| vault\(\)\) && state\(\)\.at === "fault"\) \? assistant\(\)\.name : null\);/);
  assert.match(form, /<span class="vf-band-t">\{to\(\) \?\? <HubName \/>\}<\/span>/);
  assert.match(form, /<h1 class="vf-band-t" id="vf-h">\s*<Show\s+when=\{to\(\)\}\s+fallback=\{\s*<>\s*Sent to \s*<HubName \/>\s*<\/>\s*\}\s*>\s*\{\(name\) => `Sent to \$\{name\(\)\}`\}\s*<\/Show>\s*<\/h1>/, "sent: whom it went to is the page's title");
  // Nothing is sent to be kept by a card's share (PC-2 N3d), nor by a link that is no good, and the Vault password goes to
  // the hub, never to the assistant: each is a request from it.
  assert.match(form, /state\(\)\.at === "fault" \|\| share\(\) \|\| vault\(\) \? "Request from" : "Send to"/);
  // Under an assistant's name the hub is still named, by the id checked against its key.
  assert.match(form, /<span class="u-chip vf-self">\s*<Show when=\{to\(\) && hub\(\)\?\.id\} fallback="Self-hosted">\s*<HubName \/>/);
  assert.match(form, /<span class="vf-hub" title=\{hub\(\)\?\.id \|\| undefined\}>/);
  // The assistant's picture, or no mark at all: no stand-in for one.
  assert.match(form, /<Show when=\{to\(\) && assistant\(\)\.picture\}>\s*\{\(src\) => \(\s*<span class="vf-band-av" aria-hidden="true">/);
  assert.ok(!/vf-band-mk/.test(form + code("design/vault.css")), "nothing stands where a picture would");
  assert.equal(form.split("<img").length, 2);
  // Said of the assistant from the hub's spec alone, through the checks in `secret-form/assistant`.
  assert.ok(!/assistant_(name|picture)/.test(form.replace(/Pick<SecretIntakeSpec, "assistant_name" \| "assistant_picture">/, "")), "never read past its checks");
  assert.match(form, /<form\s+class="vf-form"\s+novalidate\s+aria-describedby="vf-dest"/);
  assert.match(form, /<div class="vf-band" id="vf-dest">/);
  // It heads its own request, whichever form or state is under it: drawn once, by the page, before the card.
  assert.match(form, /<main class="vf-main">\s*<Band \/>\s*\{body\(\)\}\s*<\/main>/);
  assert.equal(form.split("<Band />").length, 2);
  assert.match(form, /const Band = \(\) => \(\s*<Show when=\{hub\(\)\}>/, "in every state: nothing but a link not read yet is without it");
  // Who asks is the hub's own word: one line of what is seen, marked as the hub's.
  assert.match(form, /<Row k="Requested by">\s*<Show when=\{assistantNameOf\(spec\.requester\)\}>\{\(who\) => <span>\{who\(\)\}<\/span>\}<\/Show>\s*<span class="u-chip">\s*<Ic i="i-server" class="u-ic" \/>\s*Hub\s*<\/span>/);
  // The hub named is the link's own, set only once its id is checked against its key.
  assert.ok(form.indexOf("await verifiedSecretLink(") < form.indexOf("setHub({"), "checked before it is shown");
  // Sealed end to end is said of a hub reached through a relay alone: a direct link has no tunnel (`relaySocket`).
  assert.match(form, /<Show when=\{hub\(\)\?\.id\}>\s*<span class="u-chip">\s*<Ic i="i-shield" class="u-ic" \/>\s*(?:\{\}\s*)?\{share\(\) \? "Encrypted to this hub" : "End-to-end encrypted"\}/, "a card's share: of this page, never of its link");
  assert.equal(form.split("End-to-end encrypted").length, 2);
  // pill.dev's mark is the page's foot, never the request's head.
  assert.ok(form.indexOf("innerHTML={LOCKUP}") > form.indexOf('<footer class="vf-foot">'));
  assert.equal(form.split("LOCKUP}").length, 2);
  // The page's title where the hub gives none.
  assert.equal(FW.addWord("api_key"), "Add an API key");
  for (const kind of Object.keys(words)) assert.match(FW.addWord(kind), /^Add an? /);
});

test("the assistant a hub names: a line of plain words, and a picture by its bytes alone", () => {
  assert.equal(FA.assistantNameOf("  Atlas \n"), "Atlas");
  assert.equal(FA.assistantNameOf("Zoë 👩‍🚀"), "Zoë 👩‍🚀");
  assert.equal(FA.assistantNameOf("At\u202elas\u0000\nof  Lisbon"), "Atlas of Lisbon", "one line, that turns nothing around it");
  for (const none of [undefined, null, 7, {}, "", "   ", "\u200b\u200d", "\u202e"]) assert.equal(FA.assistantNameOf(none), null);
  assert.equal([...FA.assistantNameOf("é".repeat(500))].length, 80);

  const url = (type, bytes) => `data:${type};base64,${Buffer.from(bytes).toString("base64")}`;
  const PNG = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13];
  const good = { "image/png": PNG, "image/jpeg": [0xff, 0xd8, 0xff, 0xe0, 0, 16], "image/gif": Buffer.from("GIF89a and on"), "image/webp": Buffer.from("RIFF\x01\x02\x03\x04WEBPVP8 ", "latin1") };
  for (const [type, bytes] of Object.entries(good)) {
    assert.equal(FA.safeAssistantPicture(url(type, bytes)), url(type, bytes), type);
    // Its bytes say what it is: said to be another kind, it is not drawn.
    for (const other of Object.keys(good)) if (other !== type) assert.equal(FA.safeAssistantPicture(url(other, bytes)), null, `${type} said to be ${other}`);
  }
  assert.ok(FA.safeAssistantPicture(url("image/gif", Buffer.from("GIF87a and on"))));
  for (const bad of [
    undefined, null, 7, "", "https://example.com/me.png", "sha256:" + "ab".repeat(32), "blob:https://example.com/x", "javascript:alert(1)",
    url("image/svg+xml", Buffer.from("<svg xmlns='http://www.w3.org/2000/svg'/>")), url("image/png", Buffer.from("<svg onload='alert(1)'/>")), url("text/html", PNG),
    `${url("image/png", PNG)}"onerror="x`, `${url("image/png", PNG)}\n`, ` ${url("image/png", PNG)}`, "data:image/png;base64,", "data:image/png;base64,iVBO", url("image/png", PNG).replace("data:", "DATA:"), url("image/webp", Buffer.from("RIFF\x01\x02\x03\x04WAVE", "latin1")),
  ]) assert.equal(FA.safeAssistantPicture(bad), null, String(bad));
  // As large as a hub sends (512 KiB), and no larger than the page takes.
  assert.ok(FA.safeAssistantPicture(url("image/png", [...PNG, ...new Uint8Array(512 * 1024 - PNG.length)])));
  assert.equal(FA.safeAssistantPicture(url("image/png", [...PNG, ...new Uint8Array(600 * 1024)])), null);
  // An older hub says neither.
  assert.deepEqual(FA.assistantOf({}), { name: null, picture: null });
  assert.deepEqual(FA.assistantOf({ assistant_name: "Atlas", assistant_picture: null }), { name: "Atlas", picture: null });
});

test("an assistant's name hides nothing: what is not seen is taken out, and what shapes a word or an emoji stays", () => {
  for (const [name, seen] of [
    ["P\u200bill.dev", "Pill.dev"],
    ["At\u00adlas", "Atlas"],
    ["\ufeffAtlas", "Atlas"],
    ["Atlas\u{E0041}\u{E0042}", "Atlas"],
    ["At\u200dl\u200cas\u200d", "Atlas"],
    ["At\ufe0fl\u034fas", "Atlas"],
    ["At\u3164l\u115f\u1160as\uffa0\u2800", "Atlas"],
    ["At\ud83dlas", "Atlas"],
    ["Atlas \u200b of \u2060 Lisbon", "Atlas of Lisbon"],
    ["\u2066Atlas\u2069\u2028of Lisbon", "Atlas of Lisbon"],
  ]) assert.equal(FA.assistantNameOf(name), seen, JSON.stringify(name));
  for (const none of ["\u3164", "\u2800\uffa0", "\u200d\u200c", "\u115f\u1160", "\u{E0041}", "\ufe0f", "\ufeff \u00ad", "\ud83d"]) assert.equal(FA.assistantNameOf(none), null, JSON.stringify(none));
  // Emoji of several parts, a keycap, and names spelled with joiners (Persian, Sinhala).
  for (const kept of ["Zoë 👩‍🚀", "👩🏽‍🚀", "👩‍❤️‍👩", "🏳️‍🌈 Atlas", "1️⃣ Atlas", "علی\u200cرضا", "ශ්\u200dරී"]) assert.equal(FA.assistantNameOf(kept), kept);
  assert.equal(FA.assistantNameOf("👩\u200d\u200d🚀"), "👩🚀", "a joiner that joins nothing is not kept");
  // Cut inside an emoji of several parts, it ends on no joiner.
  assert.equal(FA.assistantNameOf(`${"a".repeat(77)}👩‍🚀 and on`), `${"a".repeat(77)}👩…`);

  // However much a hub sends, a name's worth is read.
  for (const huge of ["\u200b".repeat(15 << 20), "a".repeat(15 << 20), " a".repeat(8 << 20)]) {
    const t0 = performance.now();
    FA.assistantNameOf(huge);
    const took = performance.now() - t0;
    assert.ok(took < 250, `${took} ms`);
  }
});

test("a picture's base64 is whole: no odd length, no padding out of place", () => {
  const head = "data:image/png;base64,iVBORw0KGgoAAAAA";
  for (const good of ["", "AAAA", "AAA=", "AA=="]) assert.equal(FA.safeAssistantPicture(head + good), head + good, good);
  for (const bad of ["A", "A=", "A==", "AA=", "AAA==", "AAAA=", "AAAA==", "AAAAA", "AAAAA==", "AA==AA", "===="]) assert.equal(FA.safeAssistantPicture(head + bad), null, bad);
  for (const bad of ["data:image/png;base64,iVBORw0KGgoAAAAAA", "data:image/png;base64,iVBORw0KGgoAAAAAA=="]) assert.equal(FA.safeAssistantPicture(bad), null, bad);
});

test("no value is kept: no storage, no console, no outbox, no value in a signal", () => {
  const files = [...readdirSync(resolve(SRC, "secret-form")).map((f) => `secret-form/${f}`), "settings/VaultAdd.tsx", "settings/VaultEntry.tsx", "settings/VaultAccess.tsx", "settings/VaultList.tsx", "settings/VaultSection.tsx", "settings/vaultParts.tsx"];
  for (const f of files) {
    const text = code(f);
    for (const bad of ["localStorage", "sessionStorage", "indexedDB", "console.", "disk", "drafts", "held("]) assert.ok(!text.includes(bad), `${f} names ${bad}`);
  }
  // The typed fields keep their values in the DOM alone: no signal is ever set from a field's value.
  const fields = code("secret-form/TypedSecretFields.tsx");
  assert.ok(!/set\w*\([^)]*\.value\)/.test(fields.replace(/el\.value = |other\.value = /g, "")), "a field's value is never put in a signal");
  assert.match(fields, /wipe\(\) \{[\s\S]*?el\.value = ""/, "wipe empties every field");
  assert.match(fields, /onCleanup\(\(\) => \{\s*for \(const el of els\.values\(\)\) el\.value = ""/, "a field gone from the page is emptied");
  // The form empties its fields as the press is taken, before it waits for the hub.
  const form = code("secret-form/SecretForm.tsx");
  const sendAt = form.indexOf("const send = async");
  assert.ok(sendAt > 0 && form.indexOf("fields?.wipe();", sendAt) < form.indexOf("await intake.submit(", sendAt), "fields wiped before the send is awaited");
  // A card's fields carry the browser's own card autofill names.
  for (const ac of ['"cc-number"', '"cc-exp"', '"cc-csc"', '"cc-name"']) assert.ok(fields.includes(ac), `card autofill ${ac}`);
});

test("the vault's owner-only commands are sent as the wiki names them", () => {
  const v = ["VaultAdd", "VaultEntry", "VaultAccess", "VaultAuthor", "VaultList", "VaultSection"].map((f) => code(`settings/${f}.tsx`)).concat(code("settings/vaultWrites.ts")).join("\n");
  for (const c of ['"secret.save"', '"secret.delete"', '"secret.set_policy"']) assert.ok(v.includes(c), c);
  assert.ok(!v.includes('read("secret.'), "a value is never read back");
  // Statuses as chips and rows, never a sentence fragment like "Used by".
  for (const bad of ["Used by", "Not used yet", "·"]) assert.ok(!v.includes(bad), bad);
});

test("the static host never caches the secret form", () => {
  const h = readFileSync(resolve(HERE, "../public/_headers"), "utf8");
  assert.match(h, /^\/secret\n  Cache-Control: no-store/m);
  assert.match(h, /^\/secret\/\*\n  Cache-Control: no-store/m);
});

test("a secret link never enters the pairing flow: opened, pasted or scanned, in every shape (Review 1 P2-1, P2-2)", async () => {
  const SIT = "sit_" + "0123456789abcdef".repeat(4);
  const PD = "pd_0123456789abcdef";
  const secretHash = `#k=${KEY}&t=${SIT}`;
  const pairHash = `#k=${KEY}&t=${PD}`;
  const D = await load("platform/deepLink");
  const here = { href: "https://app.pill.link/", origin: "https://app.pill.link" };
  // Every shape of a secret link: the app's own /secret (any case), a relay's /secret/<hub>, the form's own origin, and
  // any address at all whose fragment holds an intake token.
  const shapes = [
    `https://app.pill.link/secret?relay=https%3A%2F%2Fpill.link&hub=${HUB}${secretHash}`,
    `https://app.pill.link/Secret?relay=https%3A%2F%2Fpill.link&hub=${HUB}${pairHash}`,
    `https://pill.link/secret/${HUB}${pairHash}`,
    `https://secrets.pill.link/${HUB}${pairHash}`,
    `https://app.pill.link/connect?relay=https%3A%2F%2Fpill.link&hub=${HUB}${secretHash}`,
    `https://pill.link/pair/${HUB}${secretHash}`,
    `https://hub.example.com/${secretHash}`,
    `https://hub.example.com/secret#k=hpk_0123456789abcdef0123&t=${PD}`,
  ];
  for (const text of shapes) {
    assert.ok(L.secretAddress(text), `secretAddress: ${text}`);
    assert.equal(L.pastedRelayLink(text), null, `pastedRelayLink: ${text}`);
    assert.equal(L.pairingLinkIn(text, here), null, `linkIn (Sign-in paste): ${text}`);
    assert.equal(D.parsePairingText(text), null, `parsePairingText (scanned): ${text}`);
    const u = new URL(text);
    const replaced = [];
    assert.equal(L.takeOpenedLink({ pathname: u.pathname, search: u.search, hash: u.hash, href: text, origin: u.origin }, (x) => replaced.push(x)), null, `takeOpenedLink: ${text}`);
    assert.deepEqual(replaced, [], `the pairing reader never rewrites a secret link's address: ${text}`);
    assert.ok(L.isSecretPage({ pathname: u.pathname, hash: u.hash, origin: u.origin }), `main.tsx routes it to the form: ${text}`);
  }
  // A pairing link is still one, opened, pasted or scanned.
  const pair = `https://pill.link/pair/${HUB}${pairHash}`;
  assert.ok(!L.secretAddress(pair));
  assert.ok(L.pairingLinkIn(pair, here));
  assert.ok(L.takeOpenedLink({ pathname: "/", search: `?relay=https%3A%2F%2Fpill.link&hub=${HUB}`, hash: pairHash, href: "", origin: "https://app.pill.link" }, () => {}), "the root's /#k=… still pairs");
  assert.equal(L.pastedRelayLink(`https://app.pill.link/connect?relay=https%3A%2F%2Fpill.link&hub=${HUB}${pairHash}`), `https://pill.link/pair/${HUB}${pairHash}`);
  assert.equal(D.parsePairingText(`https://hub.example.com/#k=hpk_0123456789abcdef0123&t=${PD}`)?.kind, "pair");
  // The sign-in page's paste is that same reader.
  assert.match(code("home/SignIn.tsx"), /return pairingLinkIn\(typed, location, withScheme\);/);
});

test("a secret link cut short still leaves the address (Review 1 M2)", () => {
  for (const hash of [`#t=sit_${"0".repeat(64)}`, `#k=${KEY}`, "#garbage"]) {
    const replaced = [];
    assert.equal(L.takeSecretLink({ pathname: "/secret", search: "?mode=paper", hash, href: "", origin: "https://app.pill.link" }, (u) => replaced.push(u)), null, hash);
    assert.deepEqual(replaced, ["https://app.pill.link/secret?mode=paper"], `${hash}: stripped all the same`);
  }
  const none = [];
  L.takeSecretLink({ pathname: "/secret", search: "", hash: "", href: "", origin: "https://app.pill.link" }, (u) => none.push(u));
  assert.deepEqual(none, [], "no fragment, nothing to strip");
});

test("validation is the form's own, never the browser's popup (Visual Audit, card errors)", () => {
  const fields = code("secret-form/TypedSecretFields.tsx");
  assert.ok(!/^\s*required:\s*f\.required,\s*$/m.test(fields), "no native required on an input: the browser's popup would stand over the form");
  assert.match(fields, /"aria-required": f\.required/);
  assert.ok(!/type=\{?["'](password|url|email)["']/.test(fields), "no field type the browser validates or offers to keep");
  for (const f of ["secret-form/SecretForm.tsx", "settings/VaultAdd.tsx"]) assert.match(code(f), /<form\s+class="v[ft][-\w]*"\s+novalidate/, `${f}: novalidate`);
});

test("a link the hub could not read is opened again; one it refused is not", async () => {
  // One copy of the sync package's errors, the form's and this test's.
  const [{ faultOf }, { SecretIntakeError }] = await loadMany(["secret-form/SecretForm", "../../sync/src/secretIntake"], { "./bits": 'const Ic = () => null, LOCKUP = "";' });
  const fault = (words, refused = true) => faultOf(new SecretIntakeError(words, refused));
  const hub = readFileSync(resolve(HERE, "../../../crates/hub/src/secret_intake.rs"), "utf8");
  const said = (name) => new RegExp(`${name}: &str = "([^"]+)"`).exec(hub)[1];
  assert.deepEqual(fault(said("const UNREAD")), { at: "fault", word: "Couldn't load this request", retry: true });
  // The hub had too many forms open: its link was not looked at.
  const feed = readFileSync(resolve(HERE, "../../../crates/sync/src/feed.rs"), "utf8");
  assert.deepEqual(fault(/intake_lines[\s\S]{0,200}?refuse\(inner, &mut say, ByeWhy::\w+, "([^"]+)"\)/.exec(feed)[1]), { at: "fault", word: "Couldn't load this request", retry: true });
  // Nor where the form's first frame did not come in time.
  assert.deepEqual(fault(/Err\(_\) => return refuse\(&inner, &mut say, ByeWhy::Hello, "([^"]+)"\)/.exec(feed)[1]), { at: "fault", word: "Couldn't load this request", retry: true });
  assert.deepEqual(fault(said("EXPIRED")), { at: "fault", over: "expiredOrUsed", retry: false });
  assert.deepEqual(fault("anything else"), { at: "fault", word: "Link refused", retry: false });
  assert.deepEqual(fault("no line", false), { at: "fault", word: "Hub unreachable", retry: true });
});

test("every word the form says is one of its own, and none it has is left unsaid", async () => {
  const { secretForm: EN } = await load("i18n/catalogs/en/secretForm");
  // Written whole wherever it is said, but the few made of a kind (`say(`sendTo.${WHAT[kind]}`)`).
  const all = readdirSync(resolve(SRC, "secret-form")).filter((f) => /\.tsx?$/.test(f)).map((f) => code(`secret-form/${f}`)).join("\n");
  const said = new Set([...all.matchAll(/"([a-z][A-Za-z0-9]*(?:\.[a-z][A-Za-z0-9]*)*)"/g)].map((m) => m[1]).filter((key) => key in EN));
  const made = [...all.matchAll(/say\(`(\w+)\.\$\{WHAT\[kind\]\}`/g)].map((m) => m[1]);
  assert.deepEqual(made.toSorted(), ["add", "save", "send", "sendTo"]);
  const whats = [.../const WHAT = \{([^}]*)\}/.exec(all)[1].matchAll(/: "(\w+)"/g)].map((m) => m[1]);
  for (const of of made) for (const what of whats) {
    assert.ok(`${of}.${what}` in EN, `${of}.${what}`);
    said.add(`${of}.${what}`);
  }
  assert.deepEqual(Object.keys(EN).filter((key) => !said.has(key)), []);
  // And each key a call names is one: a call's own, both sides of a choice, and none misspelt.
  for (const m of all.matchAll(/\bsay\(\s*"([^"]+)"/g)) assert.ok(m[1] in EN, m[1]);
  for (const m of all.matchAll(/\bsay\([^"`;]*\? "([^"]+)" : (?:[^"`;]*\? )?"([^"]+)"/g)) for (const key of [m[1], m[2]]) assert.ok(key in EN, key);
});

test("what the sync package says of a value or a link is said in the form's words: each of its sentences has one", async () => {
  const S = await load("secret-form/say");
  const sync = (p) => readFileSync(resolve(SRC, "../../sync/src", p), "utf8");
  const vault = sync("vault.ts");
  const until = vault.slice(vault.indexOf("export function cardNumberProblem"), vault.indexOf("/** A payload as the string"));
  const said = new Set([...until.matchAll(/(?:return[^;]*?|problems[.[][^;]*?= |[?:] |\{ (?:value|_): )"([A-Z0-9][^"]*[a-z][^"]*|Use MM\/YY)"/g)].map((m) => m[1]).filter((w) => /^(?:[A-Z][a-z]+(?: |$)|\d)/.test(w) && w !== "Card"));
  for (const w of ["Required", "Too short", "Too long", "Check the number", "Use MM/YY", "Digits only", "3 or 4 digits", "Use a Base32 key", "No fields"]) assert.ok(said.has(w), `${w} is read from it`);
  const links = [...sync("secretIntake.ts").matchAll(/new SecretLinkError\("([^"]+)"\)/g)].map((m) => m[1]);
  assert.ok(links.length >= 9);
  const table = code("secret-form/say.ts");
  for (const w of [...said, ...links]) {
    assert.ok(table.includes(`"${w}": "`) || table.includes(`${w}: "`), `say.ts has no words for “${w}”`);
    assert.equal(S.saySync(w), w, "in English, as they are");
  }
  assert.equal(S.saySync("Name taken"), "Name taken", "a caller's own, as it is");
});

