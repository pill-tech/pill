// The channel plugins as Settings lists them, with no page: every iMessage provider pill.dev ships (Sendblue, Linq,
// Photon) side by side and named by its provider, a hand-installed duplicate folded away unless a channel runs on it,
// WhatsApp and Telegram by their plain names as before; the built-in manifests a hub's rows may not carry yet; a
// setting declared required holding Add back until it is filled; a new channel's name never one a channel has; and
// the plan features every built-in plugin reports, in words.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const C = await load("settings/channelPlugins", { "../ui": 'const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v));' });
const PLUGINS = resolve(dirname(fileURLToPath(import.meta.url)), "../../../plugins");
const manifest = (dir) => JSON.parse(readFileSync(resolve(PLUGINS, dir, "pill-plugin.json"), "utf8"));

const shipped = (id, name) => ({ id, name, kind: "channel", source: { kind: "built_in" } });
const byHand = (id, name) => ({ id, name, kind: "channel", source: { kind: "file", path: "/opt/p" } });
const SHIPPED = [
  shipped("dev.pill.linq", "iMessage (Linq)"),
  shipped("dev.pill.photon", "iMessage (Photon)"),
  shipped("dev.pill.sendblue", "iMessage (Sendblue)"),
  shipped("dev.pill.telegram", "Telegram"),
  shipped("dev.pill.whatsapp", "WhatsApp"),
];
const listed = (rows) => rows.map((p) => [p.id, p.name]);

test("oneEach: every iMessage provider pill.dev ships stays, each named by its provider", () => {
  assert.deepEqual(listed(C.oneEach(SHIPPED)), [
    ["dev.pill.linq", "iMessage (Linq)"],
    ["dev.pill.photon", "iMessage (Photon)"],
    ["dev.pill.sendblue", "iMessage (Sendblue)"],
    ["dev.pill.telegram", "Telegram"],
    ["dev.pill.whatsapp", "WhatsApp"],
  ]);
  assert.deepEqual(
    C.oneEach(SHIPPED).map((p) => p.via),
    ["Linq", "Photon", "Sendblue", "", ""],
  );
  // One iMessage provider alone: the plain service name, as before.
  assert.deepEqual(listed(C.oneEach([SHIPPED[2], SHIPPED[3]])), [
    ["dev.pill.sendblue", "iMessage"],
    ["dev.pill.telegram", "Telegram"],
  ]);
});

test("a plugin's row from before names were checked is said in plain text, folded and named as any other", () => {
  const old = byHand("dev.someone.old", "Lab\u202Eved\nx (By\u200Bme)");
  assert.equal(C.channelNameOf(old), "Lab\\u{202e}ved\\u{a}x");
  assert.equal(C.viaOf(old), "By\\u{200b}me");
  assert.equal(C.viaOf({ via: "By\u202Eme" }), "By\\u{202e}me");
  assert.deepEqual(listed(C.oneEach([old, ...SHIPPED.slice(3)]))[0], ["dev.someone.old", "Lab\\u{202e}ved\\u{a}x"]);
  assert.deepEqual(listed(C.oneEach([old, byHand("dev.someone.older", "Lab\u202Eved\nx (By\u200Bme)")])).length, 1, "still one a service and provider");
  assert.equal(C.defaultChannelName(old), "Lab\\u{202e}ved\\u{a}x", "never a channel named so");
  assert.deepEqual(C.fieldsOf([{ name: "key", label: "Key\u202E\nforged", kind: "secret" }]).map((f) => [f.name, f.label]), [["key", "Key\\u{202e} forged"]]);
  // Any other name is as it was.
  for (const same of ["iMessage", "Café 沙箱", "Lab \u{1F468}\u200D\u{1F4BB}", "می\u200Cخواهم"]) assert.equal(C.channelNameOf(byHand("x.y", `${same} (Sendblue)`)), same);
});

test("oneEach: a hand-installed duplicate is folded away unless a channel runs on it; a new provider stays", () => {
  const more = [...SHIPPED, byHand("dev.someone.imessage", "iMessage"), byHand("dev.someone.sendblue", "iMessage (sendblue)"), byHand("dev.someone.whatsapp", "WhatsApp"), byHand("dev.someone.bb", "iMessage (BlueBubbles)")];
  assert.deepEqual(
    C.oneEach(more).map((p) => p.id),
    ["dev.pill.linq", "dev.pill.photon", "dev.pill.sendblue", "dev.pill.telegram", "dev.pill.whatsapp", "dev.someone.bb"],
  );
  const lines = [
    { name: "Old iMessage", plugin: "dev.someone.imessage" },
    { name: "Old WhatsApp", plugin: "dev.someone.whatsapp" },
  ];
  const kept = C.oneEach(more, lines);
  assert.deepEqual(
    kept.map((p) => p.id),
    ["dev.pill.linq", "dev.pill.photon", "dev.pill.sendblue", "dev.pill.telegram", "dev.pill.whatsapp", "dev.someone.imessage", "dev.someone.whatsapp", "dev.someone.bb"],
  );
  // One installed by hand that names no provider reads plainly beside the ones that do.
  assert.equal(kept.find((p) => p.id === "dev.someone.imessage").name, "iMessage");
  assert.equal(kept.find((p) => p.id === "dev.someone.bb").name, "iMessage (BlueBubbles)");
  // Two plugins of one service, neither shipped: the one a channel runs on, then the one named plainly.
  assert.deepEqual(listed(C.oneEach([byHand("a.chat", "Chat (Acme)"), byHand("b.chat", "Chat (acme)")], [{ name: "Mine", plugin: "b.chat" }])), [["b.chat", "Chat"]]);
});

test("the built-in fallbacks carry what each manifest declares", () => {
  for (const [dir, id] of [
    ["sendblue", "dev.pill.sendblue"],
    ["linq", "dev.pill.linq"],
    ["photon", "dev.pill.photon"],
  ]) {
    const m = manifest(dir);
    const b = C.BUILT_IN[id];
    assert.ok(b, id);
    assert.equal(b.setup_url, m.setup_url, id);
    assert.equal(b.setup_note, m.setup_note, id);
    assert.ok(b.description, id);
    assert.deepEqual(b.auth, C.fieldsOf(m.auth), id);
    assert.deepEqual(b.settings, C.fieldsOf(m.settings), id);
    const fallback = C.declared({ id });
    assert.deepEqual({ auth: fallback.auth, settings: fallback.settings }, { auth: b.auth, settings: b.settings }, "a row with none: the built-in's");
    assert.equal(C.builtIn({ id }), true);
  }
  assert.equal(C.BUILT_IN["dev.pill.sendblue"].settings[0].label, "The line it sends from");
  assert.deepEqual(
    C.BUILT_IN["dev.pill.photon"].settings.filter((f) => f.required).map((f) => f.name),
    ["project_id"],
  );
  assert.deepEqual(C.BUILT_IN["dev.pill.linq"].auth.map((f) => f.name), ["api_token"]);
  // A row that carries its own wins.
  assert.deepEqual(C.declared({ id: "dev.pill.photon", auth: [{ name: "k", label: "K", kind: "secret" }] }).auth, [{ name: "k", label: "K", kind: "secret" }]);
});

test("whom each built-in reaches: the fallback says what each manifest declares", () => {
  const ids = [];
  for (const dir of ["sendblue", "linq", "photon", "whatsapp", "telegram"]) {
    const m = manifest(dir);
    ids.push(m.id);
    assert.ok(m.capabilities?.audience, `${dir} declares its audience`);
    assert.equal(C.BUILT_IN_AUDIENCE[m.id], m.capabilities.audience, m.id);
  }
  assert.deepEqual(Object.keys(C.BUILT_IN_AUDIENCE).sort(), ids.sort(), "one entry a built-in, no more");
});

test("an address as it may be shown: a provider's own id never, a handle a person wrote as written", () => {
  const cases = [
    [{ kind: "user_id", address: "7123456789" }, true, ""],
    [{ kind: "phone", address: "  User:4242  " }, true, ""],
    [{ kind: "phone", address: " +12025550199 " }, false, "+12025550199"],
    [{ kind: "username", address: "@owner_me" }, false, "@owner_me"],
    [null, false, ""],
    [undefined, false, ""],
    [{}, false, ""],
  ];
  for (const [a, opaque, shown] of cases) {
    assert.equal(C.opaqueAddress(a), opaque, `opaque ${JSON.stringify(a)}`);
    assert.equal(C.shownAddress(a), shown, `shown ${JSON.stringify(a)}`);
  }
});

test("reaches only you: as the catalog says, else the plugin row, else the built-in's own word", () => {
  const catalog = (id, audience) => ({ plugins: [{ id, ...(audience ? { audience } : {}) }] });
  // The catalog first, over the row and the fallback.
  assert.equal(C.isSelfOnly({ id: "dev.pill.whatsapp", offers: { audience: "self_only" } }, catalog("dev.pill.whatsapp", "contacts")), false);
  assert.equal(C.isSelfOnly({ id: "dev.someone.chat", offers: { audience: "contacts" } }, catalog("dev.someone.chat", "self_only")), true);
  // A catalog entry that names no audience, or another plugin's: the row decides.
  assert.equal(C.isSelfOnly({ id: "dev.someone.chat", offers: { audience: "self_only" } }, catalog("dev.someone.chat")), true);
  assert.equal(C.isSelfOnly({ id: "dev.someone.chat", offers: { audience: "self_only" } }, catalog("dev.pill.telegram", "groups")), true);
  // The row's `offers.audience` over the built-in fallback.
  assert.equal(C.isSelfOnly({ id: "dev.pill.whatsapp", offers: { audience: "contacts" } }), false);
  assert.equal(C.isSelfOnly({ id: "dev.pill.telegram", offers: { audience: "self_only" } }), true);
  // Neither says: the built-in's own word.
  assert.equal(C.isSelfOnly({ id: "dev.pill.whatsapp" }), true);
  assert.equal(C.isSelfOnly({ id: "dev.pill.whatsapp" }, null), true);
  assert.equal(C.isSelfOnly({ id: "dev.pill.telegram" }), false);
  assert.equal(C.isSelfOnly({ id: "dev.pill.sendblue" }), false);
  // Unknown or missing: reaches people.
  assert.equal(C.isSelfOnly({ id: "dev.someone.chat" }), false);
  assert.equal(C.isSelfOnly({}), false);
  assert.equal(C.isSelfOnly(undefined), false);
});

test("a required setting holds Add back until it is filled; the others may stay blank", () => {
  const settings = C.fieldsOf(manifest("photon").settings);
  const project = settings.find((f) => f.name === "project_id");
  assert.equal(project.required, true);
  assert.ok(settings.filter((f) => f.name !== "project_id").every((f) => !f.required), "only project_id is required");
  const values = (v) => (f) => v[f.name] ?? f.default ?? "";
  assert.equal(C.requiredFilled(settings, values({})), false);
  assert.equal(C.requiredFilled(settings, values({ project_id: "   " })), false, "spaces are not a value");
  assert.equal(C.requiredFilled(settings, values({ project_id: "pho_prj_1" })), true);
  // Sendblue and Linq declare none: nothing holds them back.
  for (const dir of ["sendblue", "linq", "whatsapp", "telegram"]) assert.equal(C.requiredFilled(C.fieldsOf(manifest(dir).settings), values({})), true, dir);
  // A sign-in declared `required: false` may be left blank, as before.
  assert.deepEqual(C.fieldsOf([{ name: "pin", label: "PIN", kind: "secret", required: false }]), [{ name: "pin", label: "PIN", kind: "secret", optional: true }]);
});

test("a new channel's name: the service's, else with its provider, else numbered", () => {
  const linq = C.oneEach(SHIPPED).find((p) => p.id === "dev.pill.linq");
  assert.equal(C.defaultChannelName(linq, []), "iMessage");
  assert.equal(C.defaultChannelName(linq, [{ name: "iMessage" }]), "iMessage (Linq)");
  assert.equal(C.defaultChannelName(linq, [{ name: "imessage" }, { name: "iMessage (Linq)" }]), "iMessage (Linq) 2");
  assert.equal(C.defaultChannelName(shipped("dev.pill.photon", "iMessage (Photon)"), [{ name: "iMessage" }]), "iMessage (Photon)");
  // The only iMessage provider, named plainly by oneEach: its provider still names the second channel.
  const only = C.oneEach([SHIPPED[2]])[0];
  assert.equal(only.name, "iMessage");
  assert.equal(C.defaultChannelName(only, [{ name: "iMessage" }]), "iMessage (Sendblue)");
  assert.equal(C.defaultChannelName(shipped("dev.pill.telegram", "Telegram"), [{ name: "Telegram" }]), "Telegram 2");
});

test("the plan features every built-in iMessage plugin reports, in words", () => {
  const want = {
    voice_note: "Voice notes",
    reaction: "Tapback reactions",
    reply_to: "Inline replies",
    read_receipt: "Read receipts",
    edit: "Edit messages",
    delete: "Unsend messages",
    sms_rcs_fallback: "SMS & RCS fallback",
    per_phone_routing: "Per-line routing",
    dedicated: "Dedicated line",
    direct_dm: "Direct messages",
    typing: "Typing indicators",
    media: "Media & attachments",
    dedicated_line: "Dedicated phone number",
  };
  for (const [key, words] of Object.entries(want)) assert.equal(C.featureOf(key), words, key);
  assert.equal(C.featureOf("webhooks"), "Webhooks", "still read for a third-party plugin");
  assert.equal(C.featureOf("brand_new_thing"), "Brand new thing", "an unknown key as words");
  // Every key the built-in plugins put in a tier reads in words, never as a raw key.
  const src = ["pill-sendblue", "pill-linq", "pill-photon"].map((b) => readFileSync(resolve(PLUGINS, "../crates/plugin/src/bin", `${b}.rs`), "utf8")).join("\n");
  // A tier's features: `features(&[...])`, `with_every_plan(&[...])`, `PluginTier::unknown("…", &[...])`, the lists
  // they are built from (`const CORE: &[&str] = &[...]`), the constants pushed onto them, and each restriction's key
  // (`TierRestriction::new("…", …)`).
  const lists = [...src.matchAll(/(?:features|with_every_plan)\(&\[([^\]]*)\]\)|PluginTier::unknown\("[^"]*",\s*&\[([^\]]*)\]\)|const (?:CORE|PAID|EVERY_PLAN): &\[&str\] = &\[([^\]]*)\]/g)].map((m) => m[1] ?? m[2] ?? m[3]);
  const named = [...src.matchAll(/const (?:PROACTIVE_OUTBOUND|GROUP_REPLY|GROUP_CREATE): &str = "([a-z_]+)"/g)].map((m) => m[1]);
  const restricted = [...src.matchAll(/TierRestriction::new\(\s*"([a-z_]+)"/g)].map((m) => m[1]);
  const keys = new Set([...lists.flatMap((l) => [...l.matchAll(/"([a-z_]+)"/g)].map((k) => k[1])), ...named, ...restricted]);
  for (const k of ["verified_contacts", "per_phone_routing", "delete", "sms_rcs_fallback"]) assert.ok(keys.has(k), `the scan finds ${k}`);
  assert.ok(keys.size > 3, `found the keys: ${[...keys]}`);
  for (const key of keys) assert.ok(C.FEATURE[key], `no words for ${key}`);
});

// `siteName` sits in a page module (DetailParts.tsx): its few lines are taken out of the source and compiled alone.
const siteName = await (async () => {
  const src = asEnglish(readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src/settings/DetailParts.tsx"), "utf8"));
  const from = src.indexOf("const SITE_SERVICES");
  const to = src.indexOf("\n};\n", src.indexOf("export const siteName", from)) + 4;
  assert.ok(from >= 0 && to > from, "siteName is found in DetailParts.tsx");
  const ts = (await import("typescript")).default;
  const js = ts.transpileModule(src.slice(from, to), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  return (await import(`data:text/javascript,${encodeURIComponent(js)}`)).siteName;
})();

test("siteName: a dashboard link is named by its provider, never by the part of the address in front", () => {
  const want = {
    "https://sendblue.com/dashboard": "Sendblue",
    "https://dashboard.sendblue.com/api": "Sendblue",
    "https://dashboard.linqapp.com/api-tooling": "Linq",
    "https://app.photon.codes/dashboard": "Photon",
    "https://t.me/BotFather": "Telegram",
    "https://faq.whatsapp.com/1022679690578731": "WhatsApp",
    "https://developers.facebook.com/apps": "Facebook",
    "https://example.com/developers": "Example",
    "https://www.example.com/": "Example",
    "https://app.example.co.uk/": "Example",
    // A label that is also a name on every object is still only a label.
    "https://app.constructor.io/": "Constructor",
    "https://__proto__.io/": "__proto__",
    "https://hasownproperty.com/": "Hasownproperty",
  };
  for (const [url, name] of Object.entries(want)) assert.equal(siteName(url), name, url);
  assert.equal(siteName("not an address"), "the provider's");
  assert.equal(siteName(""), "the provider's");
});

test("M4 (#14434): one built-in predicate for a channel's removal and the plugin page, by its entry or its row", () => {
  const mine = byHand("dev.someone.chat", "Chat");
  const ours = shipped("dev.pill.telegram", "Telegram");
  // Either the catalog entry or the row saying it ships with Pill is enough; neither known is not attached by hand.
  for (const [entry, row, ships] of [
    [{ builtIn: true }, undefined, true],
    [{ builtIn: false }, undefined, false],
    [undefined, ours, true],
    [undefined, mine, false],
    [{ builtIn: false }, ours, true],
    [{ builtIn: true }, mine, true],
    [{ builtIn: false }, mine, false],
    [undefined, undefined, false],
  ]) {
    assert.equal(C.shipsWithPill(entry, row), ships, JSON.stringify([entry, row?.id]));
    assert.equal(C.attachedByHand(entry, row), (!!entry || !!row) && !ships, JSON.stringify([entry, row?.id]));
  }
  const lines = asEnglish(readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src/assistant/Lines.tsx"), "utf8"));
  assert.match(lines, /const byHand = attachedByHand\(entry\(\), pluginRow\(\)\);/, "a channel's removal");
  assert.match(lines, /const bundled = \(\) => shipsWithPill\(entry\(\), row\(\)\);/, "the plugin page");
  assert.doesNotMatch(lines, /!entry\(\)!\.builtIn|entry\(\)\?\.builtIn \|\|/, "no second predicate of its own");
  assert.match(lines, /shownName\(str\(pluginRow\(\)\?\.name\)\) \|\| shownName\(pluginId\(\)\)\}/, "a plugin with no name is said by its id in plain text");
  assert.match(lines, /shownName\(str\(row\(\)\?\.name\)\) \|\| shownName\(props\.id\)\)/, "on its own page too");
});
