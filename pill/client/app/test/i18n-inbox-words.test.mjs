// The Inbox, the assistant, the board, the wiki and the roles in Chinese (wave I3), where a sentence is more than a key
// looked up: one with a name drawn in it, a toast's verb, a refusal the app acts on by its words, a move's fault.

import { test } from "node:test";
import assert from "node:assert/strict";
import { loadMany } from "./ts.mjs";

const [Current, Said, Toast, Refusal, Words, Ago, Facts, Row, Logic, InApp, Setup, Diagram, Simplified, Traditional] = await loadMany(
  ["i18n/current", "asks/saidWith", "asks/askToast", "asks/refusal", "wiki/words", "hive/agoSaid", "asks/factWords", "asks/rowAnswer", "assistant/logic", "chat/inApp", "assistant/setup/setupWords", "wiki/diagram", "i18n/catalogs/zh-CN/index", "i18n/catalogs/zh-TW/index"],
  // The Chinese is a chunk of the build's; here it is the catalogs themselves.
  { "./catalogs": "const wordsOf = (locale, namespace) => globalThis.__words[locale]?.[namespace];" },
);
globalThis.__words = { "zh-CN": Simplified.words, "zh-TW": Traditional.words };
let locale = "en";
Current.localeReadBy(() => locale);
/** What `say` says in each language. */
const each = (say) => ["en", "zh-CN", "zh-TW"].map((l) => ((locale = l), say()));

test("a sentence keeps what is drawn in it wherever the language puts it, and more than one apart", () => {
  const sentence = `Move ${Said.marked(0, "a.pdf")} to ${Said.marked(1, "发布")}.`;
  assert.deepEqual(Said.piecesOf(sentence), [
    { at: null, text: "Move " }, { at: 0, text: "a.pdf" }, { at: null, text: " to " }, { at: 1, text: "发布" }, { at: null, text: "." },
  ]);
  const turned = `到${Said.marked(1, "b")}：${Said.marked(0, "a")}`;
  assert.deepEqual(Said.piecesOf(turned).filter((p) => p.at !== null), [{ at: 1, text: "b" }, { at: 0, text: "a" }]);
  // A name that holds the mark itself loses it, and never splits its sentence.
  assert.deepEqual(Said.piecesOf(Said.marked(0, "x\ufeffy")), [{ at: 0, text: "xy" }]);
  assert.deepEqual(Said.piecesOf("plain"), [{ at: null, text: "plain" }]);
});

test("a hub's field and plain value are said in words, and what it does not know as the hub said it", () => {
  locale = "en";
  for (const label of ["When to use", "At once", "Prompt cache lifetime", "A newer field"]) assert.equal(Facts.factLabel(label), label);
  for (const value of ["None", "On", "default model", "toString", "gpt-6.1"]) assert.equal(Facts.factValue(value), value);
  assert.deepEqual(each(() => Facts.factLabel("When to use")), ["When to use", "使用场景", "使用時機"]);
  assert.deepEqual(each(() => Facts.factLabel("A newer field")), ["A newer field", "A newer field", "A newer field"]);
});

test("what acts on a refusal by its words does so in every language", () => {
  for (const [reason, kind] of [["the ask was withdrawn", "conflict"], ["timed out", "offline"], ["this part was updated while you were answering", "rewritten"], ["nonsense", "refused"]])
    assert.deepEqual(each(() => Refusal.faultKindOf(Refusal.refusalWords(reason))), [kind, kind, kind], reason);
  assert.deepEqual(each(() => Refusal.secretRefusal("this ask is for another member", null, { name: "KEY", who: "Hive", exists: false }).keep), [false, false, false]);
  const full = "a login keeps at most 32 urls, and this one has them already: leave its website blank";
  assert.deepEqual(each(() => Refusal.secretRefusal(full, null, { name: "BANK", who: "Hive", exists: true }).words), [
    "BANK already has 32 websites, the most a login can hold. Leave the website blank, or remove one in Settings, Vault.",
    "BANK 已有 32 个网站，达到单个登录项的上限。请将网站留空，或在设置的保险库中移除一个。",
    "BANK 已有 32 個網站，達到單一登入資訊的上限。請將網站留空，或在設定的保險庫中移除一個。",
  ]);
  const past = (reason) => each(() => Refusal.secretRefusal(reason, null, { name: "BANK", who: "Hive", exists: true }).words);
  assert.deepEqual(past("a custom secret has at most 16 fields, and with those kept already this one has more: keep it under a new name"), [
    "With what BANK already holds, this is over 16 fields. Hive has to ask for another name.",
    "加上 BANK 已有的内容，超出 16 个字段的上限。Hive 需要换一个名称。",
    "加上 BANK 已有的內容，超出 16 個欄位的上限。Hive 需要換一個名稱。",
  ]);
  assert.deepEqual(past("a secret is at most 64 KiB, and with what is kept already this one is more"), [
    "With what BANK already holds, this is over 64 KB. Use a shorter value.",
    "加上 BANK 已有的内容，超出 64 KB 上限。请使用更短的值。",
    "加上 BANK 已有的內容，超出 64 KB 上限。請使用較短的值。",
  ]);
});

test("a toast names what was answered, its quotes the region's, a verb the title opens with said once", () => {
  const said = (title, approve = true) => each(() => Toast.toastText([{ title, approve, kind: "approval" }]));
  assert.deepEqual(said("Approve the brief"), ["Approved “the brief”", "已批准“the brief”", "已核准「the brief」"]);
  assert.deepEqual(said("Deploy", false), ["Declined “Deploy”", "已拒绝“Deploy”", "已拒絕「Deploy」"]);
  assert.deepEqual(each(() => Toast.toastText([{ title: "a", approve: true }, { title: "b", approve: true }])), ["Approved 2 asks", "已批准 2 个请求", "已核准 2 個請求"]);
});

test("a contact's public cards switch is told in the language spoken, their name spaced as it asks", () => {
  assert.deepEqual(each(() => Logic.publicCardsSaid("Sam", true)), ["Public pill.link cards turned on for Sam", "已为 Sam 开启公开 pill.link 卡片", "已為 Sam 開啟公開 pill.link 卡片"]);
  assert.deepEqual(each(() => Logic.publicCardsSaid("小明", false)), ["Public pill.link cards turned off for 小明", "已为小明关闭公开 pill.link 卡片", "已為小明關閉公開 pill.link 卡片"]);
});

test("a time is said once: Chinese has no second word for ago, and days are the region's", () => {
  assert.deepEqual(each(() => Ago.agoSaid("now")), ["just now", "刚刚", "剛剛"]);
  assert.equal(((locale = "en"), Ago.agoSaid("9 min")), "9 min ago");
  assert.equal(((locale = "zh-CN"), Ago.agoSaid("9 分钟前")), "9 分钟前");
  const now = new Date(2026, 11, 28, 12).getTime();
  const day = 86_400_000;
  assert.deepEqual(each(() => InApp.dayWord(now - day, now)), ["Yesterday", "昨天", "昨天"]);
  assert.deepEqual(each(() => InApp.dayWord(now - 3 * day, now)), ["Friday", "周五", "週五"]);
  assert.deepEqual(each(() => Logic.dayMonth(now)), ["28 Dec", "12月28日", "12月28日"]);
});

test("the channel wizard's sentences stand on their own: no English article, no space after a Chinese full stop", () => {
  const e = { name: "Telegram", via: null, auth: [{ name: "token", kind: "secret", label: "Bot token", required: true }], settings: [], line_setting: null };
  assert.deepEqual(each(() => Setup.emptyField(e.auth[0])), ["Paste the bot token first.", "先粘贴“Bot token”。", "先貼上「Bot token」。"]);
  assert.deepEqual(each(() => Setup.checkTrouble(e, { ok: false, error_kind: "unreachable" }).under), [
    "Telegram did not answer. Check the connection, then try again.", "Telegram 没有回应。请检查连接，然后重试。", "Telegram 沒有回應。請檢查連線，然後再試一次。",
  ]);
});

test("a row that cannot be answered says why, and is told by those words in every language", () => {
  const ask = { id: "ask_1", parts: [{ id: "p", spec: { kind: "secret", name: "KEY" } }] };
  each(() => assert.equal(Row.rowAnswer(ask, () => ({})).why, Row.SECRET_ROW()));
  // A vault card to save on file: said by its row, and never ticked, whatever the language.
  const save = { id: "ask_2", parts: [{ id: "p", spec: { kind: "card_save", card: "TRAVEL_CARD", vendor: "Fly", purpose: "Later bills" } }] };
  assert.deepEqual(each(() => Row.rowAnswer(save, () => ({}))), ["Save card", "保存银行卡", "儲存卡片"].map((why) => ({ ok: false, why })));
});

test("a move is refused by what is wrong with it, not by its English", () => {
  const pages = [{ slug: "a" }, { slug: "b/c" }];
  each(() => assert.equal(Words.moveFault("a", "b/c", pages).kind, "taken"));
  assert.equal(Words.moveFault("b", "b/d", pages, true).kind, "itself");
  assert.equal(Words.moveFault("a", "x".repeat(400), pages).kind, "too_far");
  assert.equal(Words.moveFault("a", "z", pages), null);
  assert.equal(Words.pickProblem("a", "b", "c", pages).off, true);
});

test("a diagram with no title of its own is called by its kind in every language, and one not known a diagram", () => {
  const called = (source) => each(() => Diagram.diagramTitle(`${source}\n  x`));
  for (const [source, said] of Object.entries({
    "radar-beta": ["Radar chart", "雷达图", "雷達圖"],
    kanban: ["Kanban board", "看板", "看板"],
    "treeView-beta": ["Tree view", "树形图", "樹狀圖"],
    "packet-beta": ["Packet diagram", "数据包结构图", "封包結構圖"],
    "venn-beta": ["Venn diagram", "韦恩图", "文氏圖"],
    eventmodeling: ["Event model", "事件模型", "事件模型"],
    "cynefin-beta": ["Cynefin diagram", "Cynefin 框架图", "Cynefin 框架圖"],
    "treemap-beta": ["Treemap", "矩形树图", "矩形樹狀圖"],
    "xychart-beta": ["XY chart", "XY 图表", "XY 圖表"],
    timeline: ["Timeline", "时间线", "時間軸"],
  })) assert.deepEqual(called(source), said, source);
  for (const source of ["whatever", "constructor"]) assert.deepEqual(called(source), ["Diagram", "图表", "圖表"], source);
});
