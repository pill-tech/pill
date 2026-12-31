// The shell in Chinese (Wave I2), its own modules with no page: what its words come to once filled, where a word the
// device keeps in English is said in the app's language, and what must stay the same whatever is spoken.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { SYNC_FRAMES, loadMany } from "./ts.mjs";
import { asEnglish, englishWords } from "./i18n-english.mjs";

/** `t` with both Chinese in, as once their chunks are. */
const IN = {
  ...SYNC_FRAMES,
  "./catalogs": 'import { words as CN } from "./catalogs/zh-CN/index"; import { words as TW } from "./catalogs/zh-TW/index"; const wordsOf = (l, n) => ({ "zh-CN": CN, "zh-TW": TW })[l]?.[n];',
};
const [L, D, G, O, R, S, M, F, C, A, B, T] = await loadMany(["i18n/current", "shell/dock", "shell/grouping", "shell/threadOrder", "shell/refusals", "shell/settleToast", "shell/newTarget", "shell/fix", "shell/checks", "shell/lag", "thread/brief", "i18n/t"], IN);
// The split's rules read where the app is as they load: a route that stands still.
const [SL, P] = await loadMany(["i18n/current", "shell/splitPane"], { ...IN, "../route": 'const phone = () => false, place = () => ({ project: null, screen: { kind: "none" } }), back = () => {}, canGoBack = () => false, go = () => {}, openThread = () => {};' });
const guide = await loadMany(["i18n/current", "onboarding/state"], IN);
const speak = (locale) => [L, SL].forEach((l) => l.localeReadBy(() => locale));
const inEach = (say) => ["en", "zh-CN", "zh-TW"].map((l) => (speak(l), say()));
test.afterEach(() => speak("en"));

test("a count and a name stand in each language's own sentence, spaced as Chinese is", () => {
  assert.deepEqual(inEach(() => D.homeName(3)), ["Home, 3 unread messages", "首页，3 条未读消息", "首頁，3 則未讀訊息"]);
  assert.deepEqual(inEach(() => D.homeName(1)), ["Home, 1 unread message", "首页，1 条未读消息", "首頁，1 則未讀訊息"]);
  assert.deepEqual(inEach(() => G.movedWords("outcomes", 1, 2)), ["Outcomes moved to 2 of 2", "目标已移到第 2 位，共 2 位", "目標已移到第 2 位，共 2 位"]);
  assert.deepEqual(inEach(() => D.moreName({ waiting: 2, failed: 1 }, { well: true, fault: "" })), ["More, Assistant 2 waiting for approval, 1 routine failed", "更多，助手有 2 个等待批准，1 个自动化失败", "更多，助理有 2 個等待核准，1 個自動化失敗"]);
  const one = [{ id: "a", title: "Release notes", project: null }];
  assert.deepEqual(inEach(() => S.planSettleToast(one)), [
    { text: "Settled “Release notes”", undo: "Undo" },
    { text: "已归档“Release notes”", undo: "撤销" },
    { text: "已封存「Release notes」", undo: "復原" },
  ]);
});

test("the short clock and a last turn's time", () => {
  const now = new Date(2026, 11, 28, 12, 0).getTime();
  const MIN = 60_000;
  assert.deepEqual(inEach(() => [0, 5 * MIN, 180 * MIN, 2 * 1440 * MIN, 21 * 1440 * MIN].map((ms) => O.shortAgo(now - ms, now))), [
    ["now", "5m", "3h", "2d", "3w"],
    ["刚刚", "5 分钟", "3 小时", "2 天", "3 周"],
    ["剛剛", "5 分鐘", "3 小時", "2 天", "3 週"],
  ]);
  assert.deepEqual(inEach(() => O.lastTurnTitle(new Date(2026, 11, 7, 14, 32).getTime())), ["Last turn, 7 Dec 14:32", "上次活动，12月7日 14:32", "上次活動，12月7日 14:32"]);
});

test("a place is named as it is drawn, a dock's as it is asked: a switch renames both", () => {
  const labels = () => D.DOCK_TABS.map((t) => t.label);
  assert.deepEqual(inEach(labels), [["Home", "Inbox", "New", "Search", "More"], ["首页", "收件箱", "新建", "搜索", "更多"], ["首頁", "收件匣", "新增", "搜尋", "更多"]]);
  assert.deepEqual(inEach(() => D.MORE_PLACES.map((p) => p.label).slice(0, 3)), [["Overview", "Assistant", "Routines"], ["概览", "助手", "自动化"], ["總覽", "助理", "自動化"]]);
});

test("a refusal is read by the hub's English, and said in the app's language", () => {
  assert.deepEqual(inEach(() => R.editRefusal("the thread does not exist")), ["This thread is gone.", "这个会话已不存在。", "這個對話串已不存在。"]);
  assert.deepEqual(inEach(() => R.plainWords("timed out", "x")), ["Couldn't reach your hub. Try again.", "未能连接中枢，请重试。", "無法連線到中樞，請再試一次。"]);
});

test("a member's own names are never translated: a project called Home is found by its name", () => {
  speak("zh-CN");
  const places = M.startPlaces([{ id: "p1", name: "Home", state: "open" }], "");
  assert.deepEqual(places.map((p) => p.name), ["首页", "Home"]);
});

test("Home is found by its English name in any language, in the pickers as in Search", () => {
  const rows = [{ id: "a", title: "Notes", project: "首页", projectId: null, at: 1 }, { id: "b", title: "Notes", project: "Home", projectId: "p1", at: 2 }, { id: "c", title: "Notes", project: "Pill", projectId: "p2", at: 3 }];
  for (const l of ["zh-CN", "zh-TW"]) {
    speak(l);
    assert.deepEqual(M.startPlaces([{ id: "p1", name: "Pill", state: "open" }], "home").map((p) => p.id), [null], l);
    assert.deepEqual(M.startPlaces([{ id: "p1", name: "Pill", state: "open" }], l === "zh-CN" ? "首页" : "首頁").map((p) => p.id), [null], l);
    assert.deepEqual(P.rankThreads(rows, "home notes", [], []).map((r) => r.id), ["b", "a"], l);
  }
});

test("a Status fix is sent to the agent in English whatever the app speaks; its chip and field are the member's", () => {
  // Each kind of row Health draws a Fix for, with no diagnostic of the hub's own: every word of the brief is this app's.
  const word = () => C.checkWord("signed_out");
  const kinds = {
    machine: () => F.diagnosisOf(null, { title: T.t("shell.fix.title.offline", { name: "Desk" }), facts: [[T.t("shell.fix.offlineSince"), "14:32"]], look: T.t("shell.fix.look.machine", { name: "Desk" }) }),
    unnamed: () => F.diagnosisOf(null, { title: T.t("shell.fix.title.offline", { name: T.t("shell.fix.aMachine") }), facts: [], look: T.t("shell.fix.look.machine", { name: T.t("shell.fix.thatMachine") }) }),
    harness: () => F.diagnosisOf(null, { title: T.t("shell.fix.title.notWorking", { name: "Claude" }), facts: [[T.t("shell.fix.why"), R.plainWords("timed out", "")]], look: T.t("shell.fix.look.harness", { name: "Claude" }) }),
    check: () => ({ ...F.diagnosisOf(null, { title: T.t("shell.fix.title.state", { name: C.checkName({ kind: "account", account: "" }, null), state: word() }), facts: [], look: T.t("shell.fix.look.check", { name: "GitHub" }) }), facts: C.checkFacts([["State", "signed_out"], ["Reason", "timed out"]]) }),
    memory: () => F.diagnosisOf(null, { title: T.t("shell.fix.title.memoryBehind", { time: A.lagWords(7500) }), facts: [[T.t("shell.fix.behind"), A.lagWords(7500)], [T.t("shell.fix.notRead"), "3"]], look: T.t("shell.fix.look.memory") }),
  };
  const HAN = /\p{Script=Han}|[，。：、？]/u;
  for (const [kind, diagnosis] of Object.entries(kinds)) {
    speak("en");
    const english = F.fixBrief(F.forAgent(diagnosis));
    assert.deepEqual(english.chip, { kind: "Fix", subject: english.subject }, kind);
    for (const l of ["zh-CN", "zh-TW"]) {
      speak(l);
      const b = F.fixBrief(F.forAgent(diagnosis));
      const sent = B.withBrief("", b);
      assert.doesNotMatch(sent + b.title, HAN, `${l} ${kind}`);
      assert.equal(sent, B.withBrief("", english), `${l} ${kind}: word for word what English sends`);
      assert.match(b.instruction, /^Investigate and fix: /);
      for (const own of [b.chip.kind, b.chip.subject, b.prompt]) assert.match(own, HAN, `${l} ${kind}: ${own}`);
      assert.equal(T.t("common.home"), l === "zh-CN" ? "首页" : "首頁", "and the app goes on in its own language");
    }
  }
  // One thrown out of leaves nothing behind.
  speak("zh-CN");
  assert.throws(() => L.inEnglish(() => { throw new Error("x"); }));
  assert.equal(L.localeNow(), "zh-CN");
  // Every Fix is opened through it.
  const panel = readFileSync(new URL("../src/shell/HealthPanel.tsx", import.meta.url), "utf8");
  assert.match(panel, /onClick=\{\(\) => props\.onFix\(forAgent\(props\.diagnosis\)\)\}/);
  assert.equal(panel.match(/\bdiscussBrief\(/g).length, 1);
  assert.match(panel, /discussBrief\(fixBrief\(d\)\);/);
});

test("a harness added and not set up is named in the agent's checklist, several as each language lists them", () => {
  const [N, S2] = guide;
  const says = (unready) => ["en", "zh-CN", "zh-TW"].map((l) => (N.localeReadBy(() => l), S2.checklist({ wantName: "", name: "Pill-E", ready: [], signInWaiting: false, unready, named: false, relayOn: false, relayReady: false, paired: [], pairWaiting: false }).find((r) => r.id === "harness").state));
  assert.deepEqual(says(["Pi"]), ["Pi added, not set up", "已添加 Pi，未设置", "已加入 Pi，未設定"]);
  assert.deepEqual(says(["Pi", "OpenCode"]), ["Pi and OpenCode added, not set up", "已添加 Pi 和 OpenCode，未设置", "已加入 Pi 和 OpenCode，未設定"]);
  assert.deepEqual(says([]), ["To do", "待办", "待辦"]);
  N.localeReadBy(() => "en");
});

test("nothing is looked up by words that are translated: a hook of its own, never a label or a title", () => {
  const SRC = new URL("../src/", import.meta.url);
  const files = readdirSync(SRC, { recursive: true }).map((f) => String(f).replaceAll("\\", "/")).filter((f) => (/^(shell|home|onboarding|kit|search|glance|tray|secret-form)\/.*\.(tsx?|css)$/.test(f) || /^design\/.*\.css$/.test(f) || /^\w+\.tsx?$/.test(f)) && !f.includes(".test."));
  assert.ok(files.length > 300, `${files.length} read`);
  const by = /\[(?:aria-label|title|placeholder|alt)\s*[~|^$*]?=/;
  assert.match('.a>:not([aria-label="Cancel"])', by);
  assert.doesNotMatch('.a:not([aria-label]) [aria-labelledby="x"]', by);
  assert.deepEqual(files.flatMap((f) => readFileSync(new URL(f, SRC), "utf8").split("\n").flatMap((l, i) => (by.test(l.replace(/^\s*(?:\/\/|\/?\*).*$/, "")) ? [`${f}:${i + 1}`] : []))), []);
});

test("a source read in English is as it was before its words had keys", () => {
  assert.equal(englishWords().get("common.newThread"), "New thread");
  for (const [source, english] of [
    ['<b title={t("common.home")}>', '<b title="Home">'],
    ['<span>{t("common.less")}</span>', "<span>Less</span>"],
    ['on ? t("common.pause") : t("common.stop")', 'on ? "Pause" : "Stop"'],
    ['t("shell.side.move", { name: name() })', "`Move ${name()}`"],
    ['t("shell.side.moved", { name: a(b, "c, d"), n: String(at + 1), of: String(of) })', '`${a(b, "c, d")} moved to ${at + 1} of ${of}`'],
    ['t("shell.settle.not.settled", {\n  title: f(`x ${y}`),\n})', "`Couldn't settle “${f(`x ${y}`)}”`"],
    ['t("shell.no.such.key") + part("common.home")', 't("shell.no.such.key") + part("common.home")'],
    // A plain .ts file: `<T>(` is no tag there, and what comes after it is still read.
    ['const top = <T>(x: T) => x;\nconst b = t("common.home");', 'const top = <T>(x: T) => x;\nconst b = "Home";'],
    ['import "../i18n/catalogs/en/shell";\nimport { t } from "../i18n/t";\nimport { x } from "./x";', 'import { x } from "./x";'],
  ]) assert.equal(asEnglish(source), english);
});
