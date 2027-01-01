// The small helpers Settings says its lists and drawn sentences with, in each language (src/settings/listWords.ts,
// commas.ts, Within.tsx's marks).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { load } from "./appearance-lib.mjs";
import { inLocale } from "./i18n-switch.mjs";

const { andNames, manyOf } = await load("settings/listWords.ts");
const { nameComma, factComma, semicolon, colon, sentences, nth } = await load("settings/commas.ts");
const { ACCESS_CHOICES, machineAccessValue } = await load("settings/folderAccess.ts");
const { linkRefused } = await load("settings/oauthCapture.ts");
const { PALETTES } = await load("appearance/palettes.ts");
const { said } = await load("settings/findWords.ts");
const { t, tIn } = await load("i18n/t.ts");
const { ago } = await load("kit/say.ts");
const { since, saysDate, agoWithin } = await load("settings/since.ts");
const { ruleUse, remoteCommandsFacts } = await load("settings/remoteCommands.ts");
const { awaySaid, seenLabel } = await load("settings/placesWords.ts");
const { machineLineState, targetLineState } = await load("settings/projectPlaces.ts");
const { serverStateWord, serversWords } = await load("settings/agentManaged.ts");
const { machineAwayWord, retentionOf, workSaid } = await load("settings/nodeStorageModel.ts");
const { descriptionFault, DESCRIPTION_MAX } = await load("settings/projectPage.ts");
const { wordsFound } = await load("settings/find.ts");
const C = await load("settings/integrations/catalog.ts");
const { asSentence } = await load("settings/integrations/sentence.ts");
const Harness = await load("settings/harnessAuth.ts");
const Auth = await load("settings/authModel.ts");
const Add = await load("settings/addModels.ts");
const { limitWords } = await load("settings/steady.ts");
await load("i18n/catalogs/en/usage.ts");
await load("i18n/catalogs/en/appearance.ts");

const SRC = join(dirname(fileURLToPath(import.meta.url)), "..", "src");
const source = (path) => readFileSync(join(SRC, path), "utf8");
const CHINESE = ["zh-CN", "zh-TW"];

test("names in a sentence: English commas and and, Chinese its own, one alone as it is", async () => {
  assert.deepEqual([andNames([]), andNames(["Studio"]), andNames(["Studio", "Mini"])], ["", "Studio", "Studio and Mini"]);
  for (const locale of ["zh-CN", "zh-TW"]) {
    const said = await inLocale(locale, () => andNames(["Studio", "Mini", "Air"]));
    assert.ok(said.startsWith("Studio、Mini") && !/, | and /.test(said), said);
    assert.equal(await inLocale(locale, () => andNames(["Studio"])), "Studio");
  }
});

test("a count of what a list names by its English plural", async () => {
  assert.equal(manyOf(3, "machines"), "3 machines");
  for (const locale of ["zh-CN", "zh-TW"]) assert.match(await inLocale(locale, () => manyOf(3, "machines")), /^3\s?\p{Script=Han}+$/u);
});

test("what stands between words, in each language", async () => {
  const marks = () => [nameComma(), factComma(), semicolon(), colon(), sentences("Not working.", "Try again.")];
  assert.deepEqual(marks(), [", ", ", ", "; ", ": ", "Not working. Try again."]);
  for (const locale of ["zh-CN", "zh-TW"]) assert.deepEqual(await inLocale(locale, marks), ["、", "，", "；", "：", "Not working。Try again."]);
});

test("a list made as its file loads follows a switch: its words are read as they are drawn", async () => {
  const words = () => [...ACCESS_CHOICES.map((c) => c.name), PALETTES[0].name, PALETTES[0].variants.dark, linkRefused("that is not from this sign-in (its state differs): start again")];
  const english = words();
  assert.deepEqual(english, ["Inherit", "All folders", "Fine-grained", "Pill Default", "Dark", "That link is from a different sign-in. Open the page again, then paste the new link."]);
  for (const locale of ["zh-CN", "zh-TW"]) for (const word of await inLocale(locale, words)) assert.match(word, /\p{Script=Han}/u);
  assert.deepEqual(words(), english);
});

test("an area is called on the list what its own page is called, in every language", async () => {
  const settings = source("settings/Settings.tsx");
  const areas = [...settings.match(/export const SETTINGS_AREAS[^=]*= \[([\s\S]*?)\n\];/)[1].matchAll(/\{ id: "([a-z-]+)", name: "([^"]+)"/g)].map((m) => [m[1], m[2]]);
  assert.equal(areas.length, 14);
  // Each title's own word for the area's first page, where the area is drawn.
  const FIRST = {
    general: ["Settings", "function generalTitle"], appearance: ["appearance/Appearance", "function title"], notifications: ["Notifications", "function notificationsTitle"], agents: ["Settings", "const agentsTitle"],
    models: ["Harnesses", "function modelsTitle"], skills: ["Skills", "function skillTitle"], integrations: ["Integrations", "function integrationsTitle"], memory: ["Memory", "function memoryTitle"],
    vault: ["VaultSection", "vaultTitle"], voice: ["Dictation", "function voiceTitle"], places: ["Places", "function placesTitle"], "isolated-vms": ["IsolatedVms", "title: (path) =>"],
    devices: ["Devices", "function devicesTitle"], updates: ["Updates", "updatesTitle"],
  };
  const title = Object.fromEntries(areas.map(([id]) => {
    const [file, at] = FIRST[id];
    const text = source(`settings/${file}.tsx`);
    const from = text.indexOf(at);
    assert.ok(from >= 0, `${id}: ${at}`);
    const key = /(?:!path\.length|!name\b|!a\b|path\.length \?)[^\n]*?\bt\("([\w.]+)"\)/.exec(text.slice(from, from + 900))?.[1];
    assert.ok(key, `${id}: the word its first page is titled with`);
    return [id, key];
  }));
  const pairs = () => areas.map(([id, name]) => [id, said(name), t(title[id])]);
  for (const [id, name, page] of pairs()) assert.equal(name, page, id);
  for (const locale of CHINESE)
    for (const [id, name, page] of await inLocale(locale, pairs)) {
      assert.equal(name, page, `${locale} ${id}`);
      assert.match(name, /\p{Script=Han}/u, `${locale} ${id}`);
    }
  assert.deepEqual(await inLocale("zh-CN", () => said("Memory")), "记忆", "what is remembered, never a machine's RAM");
  assert.deepEqual(await inLocale("zh-TW", () => said("Memory")), "記憶");
});

test("one English word with two senses is said in the sense it has there", async () => {
  // [the word where it is said, the same English in its other sense]
  const APART = [
    ["settings.vaultEntry.code", "appearance.appearance.code"], ["settingsInline.setupKinds.codeField", "appearance.appearance.code"], ["appearance.appearance.reading", "settingsInline.setupKinds.reading"],
    ["settings.vaultSources.storage", "settings.nodeStorage.storage"], ["settings.nodeSpotlight.failed", "settings.updates.failed2"], ["settingsInline.resourceReach.free", "settings.desktopIntegrationSection.free"],
    ["settings.nodeSignIn.plan", "settings.places.plan"], ["settings.pluginDetail.from", "settings.updates.from"], ["usage.price.change", "usage.usage.change"], ["settings.projectParts.up", "settings.sandboxes.up"],
    ["settings.harnesses.modelsOn", "settings.isolatedVms.ofOn"],
  ];
  const params = { failed: "2" };
  for (const [here, there] of APART) {
    assert.equal(tIn("en", here, params), tIn("en", there, params), here);
    for (const locale of CHINESE) await inLocale(locale, () => assert.notEqual(t(here, params), t(there, params), `${locale} ${here}`));
  }
});

test("no English is written into what a Settings screen draws: a row's value, its line, a label, a placeholder", () => {
  // Names, and what is typed as it stands.
  const AS_IT_IS = new Set(["Redpill", "TRAVEL_CARD", "Tailscale", "models.dev"]);
  const DRAWN = /^(value|line|name|label|title|sub|second|hint|note|help|text|placeholder|aria-label|summary|fallback|tip|data-tip|lead|ok|safe|alt)$/;
  const found = [];
  for (const dir of ["settings", "appearance", "usage", "fleet", "memory", "agents", "review"])
    for (const f of readdirSync(join(SRC, dir), { recursive: true }).map(String).filter((x) => x.endsWith(".tsx"))) {
      const file = `${dir}/${f}`;
      const tree = ts.createSourceFile(file, source(file), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
      const at = (n, words) => !AS_IT_IS.has(words) && found.push(`${file}:${tree.getLineAndCharacterOfPosition(n.getStart()).line + 1} ${words}`);
      const walk = (n) => {
        if (ts.isJsxAttribute(n) && DRAWN.test(n.name.getText()) && n.initializer) {
          const v = ts.isJsxExpression(n.initializer) ? n.initializer.expression : n.initializer;
          if (v && ts.isStringLiteralLike(v) && /^[A-Z][A-Za-z]/.test(v.text)) at(n, v.text);
          if (v && ts.isTemplateExpression(v) && /[A-Za-z]{3,} | [a-z]{3,}/.test([v.head, ...v.templateSpans.map((x) => x.literal)].map((x) => x.text).join("\u0001"))) at(n, v.getText());
        }
        if (ts.isJsxText(n) && /[A-Za-z]{3,}/.test(n.text)) at(n, n.text.trim());
        ts.forEachChild(n, walk);
      };
      walk(tree);
    }
  assert.deepEqual(found, []);
});

test("the built-in integrations are found by a shelf's English name and by the one shown", async () => {
  const mail = C.CATEGORIES.find((c) => c.id === "everyday_personal");
  const entry = { id: "emails", name: "Himalaya", line: "", cat: mail.id, group: "mail_calendar", tags: [], tier: "open", aliases: [], also: [], runs: { name: "himalaya" } };
  const plugin = { id: "x", name: "Ledger", line: "", cat: "business_finance", group: undefined, aliases: [] };
  const hits = (q) => C.search([C.findableEntry(entry), C.findablePlugin(plugin)], q).map((h) => h.key);
  const english = ["mail", "calendar", "everyday"];
  for (const q of english) assert.deepEqual(hits(q), ["emails"], q);
  assert.deepEqual(hits("custom"), ["plugin:x"]);
  for (const [locale, typed] of [["zh-CN", "日历"], ["zh-TW", "行事曆"]])
    await inLocale(locale, () => {
      const group = mail.groups.find((g) => g.id === "mail_calendar");
      assert.ok(group.name.includes(typed) && group.en === "Mail & Calendar", `${group.name} / ${group.en}`);
      for (const q of [...english, typed]) assert.deepEqual(hits(q), ["emails"], `${locale} ${q}`);
      for (const q of ["custom", "finance"]) assert.deepEqual(hits(q), ["plugin:x"], `${locale} ${q}`);
      // Settings' own search reads the same names.
      for (const q of ["everyday", mail.name]) assert.ok(wordsFound([mail.name, mail.en, ...mail.groups.map(C.bothNames)].join(" "), q), `${locale} ${q}`);
    });
  assert.match(source("settings/Integrations.tsx"), /words: \[c\.en, \.\.\.c\.groups\.map\(bothNames\)\]\.join\(" "\)/);
  assert.match(source("settings/appearance/Appearance.tsx"), /words: `theme palette \$\{paletteFinds\(x\)\}`/);
});

test("an integration's state is said in the language, read as it is drawn", async () => {
  const words = () => [C.STATUS_WORD.connected, C.STATUS_WORD.attention, C.STATUS_WORD.disconnected, C.UNLISTED.word, C.REMOVED.word];
  assert.deepEqual(words(), ["Connected", "Needs attention", "Disconnected", "Unlisted", "Retired"]);
  assert.deepEqual(await inLocale("zh-CN", words), ["已连接", "需要处理", "未连接", "未列出", "已停用"]);
  assert.deepEqual(await inLocale("zh-TW", words), ["已連線", "需要處理", "未連線", "未列出", "已停用"]);
});

test("a time is told from a date in every language, and said inside a line", async () => {
  const now = new Date(2026, 11, 27, 12).getTime();
  const spans = [5_000, 14 * 60_000, 3 * 3_600_000, 2 * 86_400_000];
  const dates = [14 * 86_400_000, 400 * 86_400_000];
  const check = () => {
    for (const s of spans) for (const say of [ago, since]) assert.deepEqual([saysDate(now - s, now), /\d月| [A-Z][a-z]{2}$/.test(say(now - s, now))], [false, false], say(now - s, now));
    for (const s of dates) assert.equal(saysDate(now - s, now), true, ago(now - s, now));
    for (const none of [null, undefined, 0, ""]) assert.equal(saysDate(none, now), false);
  };
  check();
  for (const locale of CHINESE) await inLocale(locale, check);
  assert.equal(agoWithin("Just now"), "just now");
  const used = (n, gone) => () => Object.values(ruleUse(n, gone && now - gone, now));
  assert.deepEqual([used(3, dates[0])(), used(1, spans[1])(), used(0, null)()], [["3 runs", "last 13 Dec"], ["1 run", "14 min ago"], ["Unused", null]]);
  assert.equal(used(1200, spans[1])()[0], "1200 runs", "no comma English did not have");
  assert.deepEqual(await inLocale("zh-CN", used(3, dates[0])), ["3 次运行", "上次 12月13日"]);
  assert.deepEqual(await inLocale("zh-TW", used(3, spans[1])), ["3 次執行", "14 分鐘前"]);
});

test("a count English wrote plain still is: no comma comes with the catalog", () => {
  const long = "x".repeat(DESCRIPTION_MAX + 1200);
  assert.ok(descriptionFault(long).includes(String(DESCRIPTION_MAX + 1200)), descriptionFault(long));
  assert.deepEqual([1, 2, 3, 4, 11, 12, 13, 21, 22, 112].map(nth), ["1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "112th"]);
});

test("a project's place and an Agent-Managed server say how they stand in the language, and only offline is a fault in each", async () => {
  const away = [{ updating: true }, { reconnecting: true }, {}];
  const words = () => [
    ...[undefined, ...away].map(machineLineState).map((s) => [s.word, s.bad]),
    [targetLineState(false, undefined).word, targetLineState(false, undefined).bad],
    ...away.map((h) => [serverStateWord({ up: true, state: "running" }, h), false]),
    ...[1, 2].map((n) => [serversWords(n), false]),
  ];
  assert.deepEqual(words(), [["Up", false], ["Updating", false], ["Reconnecting", false], ["Offline", true], ["Not ready", true], ["Updating", false], ["Reconnecting", false], ["Offline", false], ["1 server", false], ["2 servers", false]]);
  for (const locale of CHINESE) {
    const said = await inLocale(locale, words);
    for (const [word] of said) assert.match(word, /^(?:\d\s?)?\p{Script=Han}+$/u, `${locale} ${word}`);
    assert.deepEqual(said.map(([, bad]) => bad), words().map(([, bad]) => bad), locale);
  }
});

test("why a machine is away is said in the language wherever it stands, and never twice beside when it was seen", async () => {
  const AWAY = ["Offline", "Updating", "Reconnecting"];
  const beat = (away) => t("settings.places.awaySeen", { away: awaySaid(away), since: "3 min ago" });
  const words = () =>
    AWAY.map((away) => [awaySaid(away), remoteCommandsFacts({}, false, 0, away).connection, machineAccessValue("all_folders", false, null, "", away), machineAwayWord(away), seenLabel(beat(away)), seenLabel(awaySaid(away)), JSON.stringify(workSaid(retentionOf({}), null, { online: false, away, hubUp: true, hub: false }).note)]);
  const english = words();
  assert.deepEqual(english.map((w) => w.slice(0, 6)), [
    ["Offline", "Offline", "Offline, All folders", "Offline", "Seen 3 min ago", ""],
    ["Updating", "Updating", "Updating, All folders", "Machine updating", "Seen 3 min ago", ""],
    ["Reconnecting", "Reconnecting", "Reconnecting, All folders", "Machine reconnecting", "Seen 3 min ago", ""],
  ]);
  assert.match(english[2][6], /This machine is reconnecting\./);
  for (const locale of CHINESE) {
    const said = await inLocale(locale, words);
    for (const [away, connection, folders, chip, seen, alone, note] of said) {
      assert.equal(connection, away);
      for (const word of [away, folders, chip, note]) assert.match(word, /\p{Script=Han}/u);
      for (const word of [away, folders, chip, note]) assert.doesNotMatch(word, /Offline|Updating|Reconnecting|This machine/);
      assert.ok(folders.startsWith(`${away}，`), folders);
      assert.ok(!seen.includes(away) && seen.endsWith("3 min ago") && !/^[，,]/.test(seen), seen);
      assert.equal(alone, "");
    }
    assert.equal(new Set(said.map((w) => w[0])).size, 3, "each its own word");
  }
});

test("the label saved on a profile is the same in every language, and follows its machine's new name", async () => {
  const chrome = { id: "your-browser", name: "Your Browser", local: true, auth: "extension_pair" };
  const imessage = { id: "imessage", name: "iMessage", local: true, auth: "local_permission" };
  const renamed = [{ id: "nod_a", name: "Northfield" }];
  const read = () => [
    C.profilesNow(chrome, undefined, [{ name: "Chrome", node_id: "nod_a", account_label: C.savedLabel("Chrome", "Mac Studio") }], renamed)[0].account_label,
    C.profilesNow(imessage, undefined, [{ name: "Mac Studio", node_id: "nod_a", account_label: C.savedLabel("iMessage", "Mac Studio") }], renamed)[0].name,
  ];
  assert.equal(C.savedLabel("Chrome", "Mac Studio"), "Chrome on Mac Studio");
  assert.deepEqual(read(), ["Chrome on Northfield", "Northfield"]);
  for (const locale of CHINESE) assert.deepEqual(await inLocale(locale, read), read(), locale);
  // Both places that save one use it: a translated label is one nothing here could read back.
  assert.match(source("settings/integrations/ExtensionPairSetup.tsx"), /const account = savedLabel\(b, x\.hostName\(\)\);/);
  assert.match(source("settings/integrations/SetupKinds.tsx"), /account: \(\) => \(x\.entry\.local \? x\.again\?\.account_label\?\.trim\(\) \|\| savedLabel\(inEnglishName\(x\.entry\), x\.hostName\(\)\) : ""\)/);
  // One whose name is a description, said in Chinese on its own page: the label has the English one.
  const mail = { id: "emails", name: "电子邮件", en: { name: "Email", line: "" }, local: true, auth: "local_permission" };
  assert.equal(C.savedLabel(C.inEnglishName(mail), "Mac Studio"), "Email on Mac Studio");
  assert.equal(C.inEnglishName(imessage), "iMessage");
  // Dia goes by its browser's name through Your Browser's sheet, in the label it saves too: never "Dia Browser on Mac Studio".
  const line = source("settings/integrations/SetupSheet.tsx").match(/const entryFor = \(id: string\): Entry => \{\n([\s\S]*?)\n  \};/)?.[1];
  assert.ok(line, "the entry each browser's part of the sheet is drawn for");
  const dia = { id: "dev.pill.dia", name: "Dia Browser", en: { name: "Dia Browser", line: "" }, local: true };
  const entryFor = new Function("entryOf", "catalog", "entry", "child", "DIA", "id", line);
  const drawn = (id) => entryFor((all, x) => all.find((e) => e.id === x), () => [dia, imessage], imessage, dia, { id: "dia", name: "Dia" }, id);
  assert.equal(drawn(dia.id).name, "Dia");
  assert.equal(C.savedLabel(C.inEnglishName(drawn(dia.id)), "Mac Studio"), "Dia on Mac Studio");
  assert.equal(drawn("imessage"), imessage, "any other as it is");
});

test("a card names a connection in the language: whose account it is, or what Pill itself wrote, its machine by name", async () => {
  const [github, imessage, dia] = [{ id: "github", name: "GitHub" }, { id: "imessage", name: "iMessage", local: true }, { id: "dia", name: "Dia Browser", local: true }];
  const says = () => [
    C.connectedAs("iMessage", imessage, { name: "Editing Mac", account_label: C.savedLabel("iMessage", "Editing Mac") }),
    C.connectedAs("Your Browser", dia, { name: "Dia", account_label: C.savedLabel("Dia Browser", "Editing Mac") }),
    C.connectedAs("GitHub", github, { name: "Personal", account_label: "okafor" }),
  ];
  assert.deepEqual(says(), ["iMessage on Editing Mac", "Dia on Editing Mac", "GitHub as okafor"]);
  assert.deepEqual(await inLocale("zh-CN", says), ["Editing Mac 上的 iMessage", "Editing Mac 上的 Dia", "GitHub，账号为 okafor"]);
  assert.deepEqual(await inLocale("zh-TW", says), ["Editing Mac 上的 iMessage", "Editing Mac 上的 Dia", "GitHub，帳號為 okafor"]);
  // Named in Chinese here, and known all the same by the English its label was saved in.
  const own = { id: "mail", name: "电子邮件", en: { name: "Email" }, local: true };
  const read = () => C.ownLabel(own, { name: "Editing Mac", account_label: C.savedLabel("Email", "Editing Mac") });
  assert.deepEqual(await inLocale("zh-CN", read), { title: "电子邮件", machine: "Editing Mac", says: "Editing Mac 上的电子邮件" });
});

test("Your Browser disconnected says whose sign-in was left behind, in every language", async () => {
  const page = source("settings/integrations/BrowserDetail.tsx");
  const part = page.slice(page.indexOf("export interface Gone"), page.indexOf("/** The toast a refused Disconnect goes up under. */"));
  const late = source("settings/integrations/lateAnswer.ts");
  const toastOf = late.slice(late.indexOf("export function doneToast("), late.indexOf("/** The toast an integration's or a profile's refusal goes up under"));
  const js = ts.transpileModule((toastOf + part).replace(/^export /gm, ""), { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
  const { joined } = await load("i18n/spacing.ts");
  const { noteAfter } = await load("i18n/join.ts");
  const { doneSays, stoppedSays } = new Function("t", "joined", "noteAfter", "andNames", "asSentence", "REFUSED_MS", `${js}\nreturn { doneSays, stoppedSays };`)(t, joined, noteAfter, andNames, asSentence, 10_000);
  const says = (name) => () => {
    const machine = "Studio server";
    const chrome = { names: "Chrome", one: true, left: t("settingsInline.api.signStillWhichNotConnected", { machine }) };
    const dia = { names: "Dia", one: true, left: t("settingsInline.api.pillCouldNotConfirmSign", { machine }) };
    const done = doneSays(name, [chrome, dia]);
    return [done.text, done.subtitle, done.heard, stoppedSays([chrome], "Dia", "").lead];
  };
  const [en, cn, tw] = [says("Your Browser")(), await inLocale("zh-CN", says("你的浏览器")), await inLocale("zh-TW", says("你的瀏覽器"))];
  assert.deepEqual(en, [
    "Your Browser disconnected",
    "Chrome's sign-in is still on Studio server, which is not connected. Pill could not confirm Dia's sign-in was removed from Studio server.",
    "Your Browser disconnected. Chrome's sign-in is still on Studio server, which is not connected. Pill could not confirm Dia's sign-in was removed from Studio server.",
    "Chrome is disconnected. Dia is still connected. Chrome's sign-in is still on Studio server, which is not connected.",
  ]);
  assert.deepEqual(cn, [
    "你的浏览器已断开连接",
    "Chrome 的登录信息仍在 Studio server 上，该机器未连接。Pill 无法确认 Dia 的登录信息已从 Studio server 中移除。",
    "你的浏览器已断开连接。Chrome 的登录信息仍在 Studio server 上，该机器未连接。Pill 无法确认 Dia 的登录信息已从 Studio server 中移除。",
    "Chrome 已断开连接。Dia 仍保持连接。Chrome 的登录信息仍在 Studio server 上，该机器未连接。",
  ]);
  assert.deepEqual(tw, [
    "你的瀏覽器已中斷連線",
    "Chrome 的登入資訊仍在 Studio server 上，該機器未連線。Pill 無法確認 Dia 的登入資訊已從 Studio server 中移除。",
    "你的瀏覽器已中斷連線。Chrome 的登入資訊仍在 Studio server 上，該機器未連線。Pill 無法確認 Dia 的登入資訊已從 Studio server 中移除。",
    "Chrome 已中斷連線。Dia 仍保持連線。Chrome 的登入資訊仍在 Studio server 上，該機器未連線。",
  ]);
});

test("a line is closed once, with the stop of the language it ends in", () => {
  for (const [text, closed] of [["Mac mini is away", "Mac mini is away."], ["Try again.", "Try again."], ["未断开连接", "未断开连接。"], ["请重试。", "请重试。"], ["它说“不行。”", "它说“不行。”"], ["它说“不行”", "它说“不行”。"], ["", ""]]) assert.equal(asSentence(text), closed);
  const integrations = join(SRC, "settings/integrations");
  for (const f of readdirSync(integrations)) if (/\.tsx?$/.test(f) && f !== "sentence.ts") assert.doesNotMatch(readFileSync(join(integrations, f), "utf8"), /import \{[^}]*asSentence[^}]*\} from "\.\.\/\.\.\/shell\/refusals"/, f);
});

test("a provider that lists no models, a switch at its limit and what a model can do are said, and found, in the screen's language", async () => {
  const refusal = (field, reason) => Auth.providerRefusal({ rejected: { why: "key_refused", field, retry_later: false }, reason });
  const row = { key: "a", source: "api:Lab", from: "Lab", model: "kimi-k3", id: "lab/kimi", label: "Kimi K3", origins: ["API"], caps: ["Vision"], context: "200K", available: true, on: false };
  for (const locale of CHINESE)
    await inLocale(locale, () => {
      // The hub's reasons are English, and read as such; the forms tell one from another by the words shown.
      const wants = refusal("address", "the key was not taken: the address lists no models, and the account names no model");
      assert.deepEqual([wants.field, wants.words], ["models", Auth.wantsModel()], locale);
      assert.notEqual(refusal("models", "refused (404)").words, wants.words);
      const most = limitWords("a provider serves at most 200 models");
      assert.match(most, /200/);
      for (const words of [wants.words, Auth.refusedModel(), most, Auth.discoveryWords({ ok: true, found: 0, at: 1 }, 2).words]) assert.match(words, /\p{Script=Han}/u, `${locale} ${words}`);
      assert.equal(Auth.sourceWords({ source: "discovered" }, "", true), Auth.listedWord());
      const [all, sees] = Add.filtersOf([row], "ability", false);
      for (const f of [all, sees]) assert.match(f.name, /\p{Script=Han}/u, `${locale} ${f.name}`);
      for (const typed of ["vision", sees.name, "lab/kimi"]) assert.deepEqual(Add.shownEntries([row], "all", typed).map((e) => e.key), ["a"], `${locale} ${typed}`);
    });
});

test("a permission is not allowed, in the glossary's word, and a device's sign-in is refused in its own", async () => {
  const words = () => [t("settingsInline.accessRequestCard.deny"), t("settingsInline.devices.deny")];
  assert.deepEqual(words(), ["Deny", "Deny"]);
  assert.match(source("settings/integrations/AccessRequestCard.tsx"), /if \(d === "deny"\) return t\("settingsInline\.accessRequestCard\.deny"\);/);
  assert.deepEqual(await inLocale("zh-CN", words), ["不允许", "拒绝"]);
  assert.deepEqual(await inLocale("zh-TW", words), ["不允許", "拒絕"]);
});

test("access at two levels is one line in every language, its groups parted as the language parts them", async () => {
  const profiles = [{ id: "a", name: "Chrome" }, { id: "b", name: "Dia" }];
  const policy = { all_profiles: false, max_capability_tier: "standard", profiles: [{ profile: "a" }, { profile: "b", max_capability_tier: "read_only" }] };
  const says = () => C.accessAcross([{ e: { id: "x", name: "X" }, policy, profiles }]);
  for (const [locale, mark] of [["en", "; "], ["zh-CN", "；"], ["zh-TW", "；"]])
    await inLocale(locale, () => {
      const line = says();
      assert.equal(line.split(mark).length, 2, `${locale} ${line}`);
      assert.deepEqual(C.accessInRow(line), { line }, locale);
      assert.deepEqual(C.accessInRow("Dia"), { value: "Dia" });
    });
});

test("how often a trigger is looked at is in the language's own words, and a pill-router's facts are all in the language", async () => {
  const often = () => [30, 900, 21600].map((every) => C.howSays({ how: "poll", every }));
  assert.deepEqual(often(), ["Checked every 30 seconds", "Checked every 15 minutes", "Checked every 6 hours"]);
  assert.deepEqual(await inLocale("zh-CN", often), ["每 30 秒检查一次", "每 15 分钟检查一次", "每 6 小时检查一次"]);
  assert.deepEqual(await inLocale("zh-TW", often), ["每 30 秒檢查一次", "每 15 分鐘檢查一次", "每 6 小時檢查一次"]);
  const facts = () => Harness.pillRouterTraits({ antigravity_broker: true, data_plane_protected: true }, 1);
  assert.deepEqual(facts(), ["1 model", "Antigravity broker", "Key protected"]);
  for (const locale of CHINESE) for (const word of await inLocale(locale, facts)) assert.match(word, /\p{Script=Han}/u, `${locale} ${word}`);
});

test("a Settings address that names nothing gives Back no name, in every language", () => {
  assert.match(source("settings/Settings.tsx"), /nameSettingsPages\(\(area, path\) => \{\n[^}]*return name === notFound\(\) \? "" : name;/);
  assert.doesNotMatch(source("shell/settingsPageNames.ts"), /"Not found" \?/);
});

test("a raise with no sign-in names Every profile and Access as the page has them, in each language", async () => {
  const words = () => [t("settings.profile.placesEveryProfileAlsoRise"), t("settingsInline.accessRequestCard.everyProfile"), t("settingsInline.detailParts.access")];
  assert.equal(words()[0], "Places set to Every profile also rise, up to their limit. Others keep the level set under Access.");
  for (const locale of CHINESE) {
    const [lead, every, access] = await inLocale(locale, words);
    const [open, close] = locale === "zh-CN" ? ["“", "”"] : ["「", "」"];
    for (const word of [every, access]) assert.ok(lead.includes(`${open}${word}${close}`), `${locale}: ${word} in ${lead}`);
    assert.doesNotMatch(lead, /[A-Za-z]/);
  }
});

test("Last error is not Status over again, whatever stands between Status's two parts", async () => {
  const { saysNoMore } = await load("settings/integrations/failureCopy.ts");
  const page = source("settings/integrations/lastError.ts");
  const cut = page.slice(page.indexOf("const SENT_HERE = "));
  const { lastErrorSays } = new Function("AUTH_STATE_WORD", "saysNoMore", "sentences", `${ts.transpile(cut.replaceAll("export ", ""), { target: ts.ScriptTarget.ES2022 })}; return { lastErrorSays };`)(C.AUTH_STATE_WORD, saysNoMore, sentences);
  const said = () => {
    const out = C.AUTH_STATE_WORD.expired;
    const why = sentences(out, "Level lowered, sign in again");
    return [out, lastErrorSays("Level lowered, sign in again", why, false), lastErrorSays("Rippling is not signed in", out, false), lastErrorSays("The server refused the sign-in", why, false)];
  };
  assert.deepEqual(said(), ["Signed out", "", "", "The server refused the sign-in"]);
  for (const locale of CHINESE) {
    const [out, ...rest] = await inLocale(locale, said);
    assert.match(out, /\p{Script=Han}/u);
    assert.deepEqual(rest, ["", "", "The server refused the sign-in"], locale);
  }
});
