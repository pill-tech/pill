// Chinese that still read as English does (Wave I9B): a mid-dot of the transcript's drawn as a half-width comma, a time
// past with no 前, and a list of reasons said half in each language. What a line is read by stays English throughout.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { SRC, load } from "./appearance-lib.mjs";
import { inLocale } from "./i18n-switch.mjs";

const { t } = await load("i18n/t.ts");
const ZH = ["zh-CN", "zh-TW"];
const src = (f) => readFileSync(join(SRC, f), "utf8");
/** What `say` gives in English, Simplified and Traditional Chinese. */
const each = async (say) => [say(), await inLocale("zh-CN", say), await inLocale("zh-TW", say)];

test("who asked and the thread it is in, by one name, are said once; two names, both", async () => {
  const L = await load("asks/lead.ts");
  assert.ok(L.sameName(" PR review ", "pr Review") && !L.sameName("PR review", "PR reviews"));
  assert.deepEqual(await each(() => L.provenance({ role: "PR review", thread: " pr review " })), ["pr review", "pr review", "pr review"]);
  assert.deepEqual(await each(() => L.provenance({ role: "PR 审查", thread: "PR 审查", item: "发布" })), ["PR 审查, about 发布", "PR 审查，关于发布", "PR 审查，關於发布"]);
  assert.deepEqual(await each(() => L.provenance({ hive: true, thread: "Hive" })), ["Hive", "Hive", "Hive"]);
  assert.deepEqual(await each(() => L.provenance({ role: "Reviewer", thread: "PR 88" })), ["Reviewer in PR 88", "Reviewer（PR 88）", "Reviewer（PR 88）"]);
  assert.equal(L.provenance({ role: "PR review", thread: "PR review", inThread: true }), "PR review", "in its own thread, who asked is still said");
});

test("a mid-dot is drawn as the language's own comma, and read as English's", async () => {
  const A = await load("thread/actionLanguage.ts");
  const line = (text, more = {}) => ({ kind: "action", text, state: "done", ...more });
  assert.deepEqual(await each(() => A.saidLabel(line("已读取知识库 · 账单导出"))), ["已读取知识库, 账单导出", "已读取知识库，账单导出", "已读取知识库，账单导出"]);
  assert.deepEqual(await each(() => A.saidStep("已讀取知識庫 · 帳單匯出", "done")), ["已讀取知識庫, 帳單匯出", "已讀取知識庫，帳單匯出", "已讀取知識庫，帳單匯出"]);
  // One the app has words for: they are found as they were, and what it quotes has the same mark.
  assert.deepEqual(await each(() => A.saidStep("Searched the web for 天气 · 北京", "done", { toolId: "web_search" })), ["Searched the web for 天气, 北京", "已在网上搜索“天气，北京”", "已在網路上搜尋「天气，北京」"]);
  // A file's one word is one word: a comma never makes two of them one.
  assert.equal(await inLocale("zh-CN", () => A.saidStep("Read a.ts · b.ts")), "Read a.ts, b.ts");
  assert.deepEqual(await each(() => A.saidLabel(line("Checked · "))), ["Checked,", "Checked,", "Checked,"]);
  // A line with no Chinese in it, the agent's own sentence, has the comma it is written with.
  const own = "The hub answers, now checking the logs";
  assert.deepEqual(await each(() => A.saidLabel(line("The hub answers · now checking the logs"))), [own, own, own]);
  assert.deepEqual(await each(() => A.saidStep("The hub answers · now checking the logs", "done")), [own, own, own]);
  // A comma the agent wrote is its own, and so is a line the node narrated.
  for (const l of ZH) assert.equal(await inLocale(l, () => A.saidLabel(line("Checked the logs, then the disk"))), "Checked the logs, then the disk");
  for (const l of ZH) assert.equal(await inLocale(l, () => A.saidLabel(line(" kept as is ", { category: "run", toolId: "exec" }))), " kept as is ");
  // What reads a line has the English, whatever the app speaks.
  const read = "Read 知识库, 账单导出";
  assert.deepEqual(await each(() => A.cleanActionLabel("Read 知识库 · 账单导出")), [read, read, read]);
  assert.deepEqual(await each(() => A.shownLabel(line("Read 知识库 · 账单导出"))), [read, read, read]);
  // The Thought sheet's rows hand over the line as it was kept, not one already cleaned.
  assert.match(src("thread/Thread.tsx"), /return c \? saidStep\(c\.label, waiting\(\)/);
});

test("the Desk's line has the language's own comma between, and none at either end", async () => {
  const D = await load("thread/deskState.ts");
  const turn = (item) => ({ live: true, blocks: [{ kind: "work", items: [item] }] });
  const tool = (text) => D.deskStatus("tool", turn({ kind: "action", state: "running", text }));
  const thought = (text) => D.deskStatus("thinking", turn({ kind: "thought", text }));
  assert.deepEqual(await each(() => tool("读取知识库 · 账单导出")), ["读取知识库, 账单导出", "读取知识库，账单导出", "读取知识库，账单导出"]);
  assert.deepEqual(await each(() => thought("Reading \u2014 then writing")), ["Reading, then writing", "Reading, then writing", "Reading, then writing"]);
  const own = "The hub answers, now I'll check the logs";
  assert.deepEqual(await each(() => thought("The hub answers \u2014 now I'll check the logs")), [own, own, own], "English has its own comma, whatever the app speaks");
  assert.deepEqual(await each(() => tool("The hub answers \u00b7 now I'll check the logs")), [own, own, own]);
  assert.deepEqual(await each(() => thought("先看 logs \u2014 then fix")), ["先看 logs, then fix", "先看 logs，then fix", "先看 logs，then fix"]);
  assert.deepEqual(await each(() => thought("· 先看日志 ·")), ["先看日志", "先看日志", "先看日志"]);
  assert.deepEqual(await each(() => thought("，先看日志， ")), ["先看日志", "先看日志", "先看日志"]);
  // Chinese writes a dash as two: one comma, not two.
  assert.equal(await inLocale("zh-CN", () => thought("先看日志\u2014\u2014再修复")), "先看日志，再修复");
});

test("a time past says it is, from either of the app's short forms", async () => {
  const [Ago, Order] = [await load("hive/agoSaid.ts"), await load("shell/threadOrder.ts")];
  const now = Date.UTC(2026, 11, 29, 12);
  const short = (ms) => Order.shortAgo(now - ms, now);
  const [MIN, DAY] = [60_000, 86_400_000];
  assert.deepEqual(await each(() => Ago.agoSaid(short(0))), ["just now", "刚刚", "剛剛"]);
  assert.deepEqual(await each(() => Ago.agoSaid(short(5 * MIN))), ["5m ago", "5 分钟前", "5 分鐘前"]);
  assert.deepEqual(await each(() => Ago.agoSaid(short(60 * DAY))), ["2mo ago", "2 个月前", "2 個月前"]);
  // The boards' form is whole in Chinese already: never 前前.
  assert.deepEqual([Ago.agoSaid("9 min"), await inLocale("zh-CN", () => Ago.agoSaid("9 分钟前")), await inLocale("zh-TW", () => Ago.agoSaid("9 分鐘前"))], ["9 min ago", "9 分钟前", "9 分鐘前"]);
  assert.deepEqual(await each(() => Ago.agoSaid("")), ["", "", ""]);

  // pill-router's page: English as it was.
  await load("i18n/catalogs/en/settings.ts");
  const synced = (ms) => t("settings.pillRouter.synced", { shortAgo: Ago.agoTight(short(ms)) });
  assert.deepEqual(await each(() => synced(0)), ["Synced now", "同步于刚刚", "同步於剛剛"]);
  assert.deepEqual(await each(() => synced(5 * MIN)), ["Synced 5m", "同步于 5 分钟前", "同步於 5 分鐘前"]);
  assert.match(src("settings/PillRouter.tsx"), /t\("settings\.pillRouter\.synced", \{ shortAgo: agoTight\(shortAgo\(at, now\(\)\)\) \}\)/);
});

test("providers' reasons are said all in Chinese or all as the hub wrote them, whatever an operator put in brackets", async () => {
  const R = await load("settings/targetReason.ts");
  const nested = "Lab: Lab is paused by its operator (quota (org 1); retry later); Cloud: Cloud is offline";
  const twice = "Lab: Lab is paused by its operator (a (b); c (d); e); Cloud: Cloud is off";
  for (const l of ZH) for (const words of [nested, twice]) assert.equal(await inLocale(l, () => R.reasonSaid(words)), words, "no name goes past a `; `");
  await inLocale("zh-CN", () => {
    assert.equal(R.reasonSaid("Lab: Lab is paused by its operator (quota (org 1)); Cloud: Cloud is offline"), "Lab：Lab 已被运营方暂停；Cloud：Cloud 已离线");
    assert.equal(R.reasonSaid("Lab: Lab is paused by its operator (quota; back at 5); Cloud: Cloud is offline"), "Lab：Lab 已被运营方暂停；Cloud：Cloud 已离线");
  });
  assert.equal(R.reasonSaid(nested), nested);
});

test("a list whose first reason and last both end in a bracket is never read as the first alone", async () => {
  const R = await load("settings/targetReason.ts");
  // The first part reads on its own (`… (quota (org 1)`), what is left of it does not: the whole list stands as it is.
  const paused = "Lab: Lab is paused by its operator (quota (org 1); retry later)";
  const lasts = [
    "Cloud: Cloud is paused by its operator (quota)",
    "E2B: pill-sandbox-e2b is not installed on the hub's machine (it is not on the hub's PATH)",
    "Cloud: its plugin cannot be run on the hub's machine (/opt/cloud)",
  ];
  for (const last of lasts) for (const words of [`${paused}; ${last}`, `Home: Home is offline; ${paused}; ${last}`]) assert.deepEqual(await each(() => R.reasonSaid(words)), [words, words, words]);
  // Each on its own, and beside one that reads whole, is said as before.
  await inLocale("zh-CN", () => {
    assert.equal(R.reasonSaid(`Lab: Lab is paused by its operator (quota (org 1)); ${lasts[1]}`), "Lab：Lab 已被运营方暂停；E2B：中枢所在机器未安装 pill-sandbox-e2b");
    assert.equal(R.reasonSaid(`Lab: Lab is paused by its operator (quota (org 1)); ${lasts[2]}`), "Lab：Lab 已被运营方暂停；Cloud：无法运行其沙箱插件");
    assert.equal(R.reasonSaid("Lab is paused by its operator (quota (org 1); retry later)"), "Lab 已被运营方暂停");
  });
});

test("a name with a colon in it is said whole, and a list of reasons is still never read as one name", async () => {
  const R = await load("settings/targetReason.ts");
  const SAYS = {
    "this thread runs on Office: Mac mini and stays there": ["此会话固定在 Office: Mac mini 上运行", "此對話串固定在 Office: Mac mini 上執行"],
    "no Office: Lab sandbox is connected yet": ["尚未连接 Office: Lab 沙箱", "尚未連線到 Office: Lab 沙箱"],
    "no Office: Lab sandbox is connected for threads yet; jobs run in one made on demand": ["尚无可运行会话的 Office: Lab 沙箱，作业会按需新建沙箱运行", "尚無可執行對話串的 Office: Lab 沙箱，作業會視需要建立沙箱執行"],
  };
  for (const [words, said] of Object.entries(SAYS)) assert.deepEqual(await each(() => R.reasonSaid(words)), [words, ...said]);
  const lists = [
    "no Lab sandbox is connected yet; Cloud: no Cloud sandbox is connected yet",
    "no Lab: quota exceeded; Cloud: no Cloud sandbox is connected yet",
    "this thread runs on Studio and stays there; Lab: this thread runs on Lab and stays there",
    "Lab: quota exceeded; Cloud: no Cloud sandbox is connected yet",
  ];
  for (const words of lists) assert.deepEqual(await each(() => R.reasonSaid(words)), [words, words, words]);
});

test("an operator's own `; ` after a nested bracket is the last provider's, where nothing after it is named", async () => {
  const R = await load("settings/targetReason.ts");
  const paused = "Lab: Lab is paused by its operator (a (b); c)";
  assert.deepEqual(await each(() => R.reasonSaid(paused)), [paused, "Lab：Lab 已被运营方暂停", "Lab：Lab 已由營運方暫停"]);
  await inLocale("zh-CN", () => {
    assert.equal(R.reasonSaid("Lab: Lab is paused by its operator (a (b); c (d); e)"), "Lab：Lab 已被运营方暂停");
    assert.equal(R.reasonSaid(`Home: Home is offline; ${paused}`), "Home：Home 已离线；Lab：Lab 已被运营方暂停");
    // Named, it may be another provider's; and words after a reason with no bracket of its own are nobody's.
    for (const words of ["Lab: Lab is paused by its operator (a (b); c: d)", `${paused}; Cloud: quota exceeded`, `${paused}; quota exceeded`, "Lab: Lab is offline; c)"]) assert.equal(R.reasonSaid(words), words);
  });
});

test("an operator's own words that read as another reason, cut at their `; `, are never the provider's", async () => {
  const R = await load("settings/targetReason.ts");
  for (const own of ["host is offline; back at 5", "host is off; back at 5", "host is paused; back at 5", "is offline; back at 5", "host is offline; a is off; b"]) {
    const words = `Lab: Lab is paused by its operator (${own})`;
    assert.deepEqual(await each(() => R.reasonSaid(words)), [words, "Lab：Lab 已被运营方暂停", "Lab：Lab 已由營運方暫停"], own);
    assert.deepEqual(await each(() => R.reasonSaid(`${words}; Cloud: Cloud is off`)), [`${words}; Cloud: Cloud is off`, "Lab：Lab 已被运营方暂停；Cloud：Cloud 已关闭", "Lab：Lab 已由營運方暫停；Cloud：Cloud 已關閉"], own);
  }
  await inLocale("zh-CN", () => {
    // A path's as well.
    assert.equal(R.reasonSaid("Lab: its plugin cannot be run on the hub's machine (/opt/lab is off; old)"), "Lab：无法运行其沙箱插件");
    assert.equal(R.reasonSaid("Lab: its plugin cannot be run on the hub's machine (/opt/a is paused by its operator (b))"), "Lab：无法运行其沙箱插件");
  });
});

test("a provider with a colon in its name is said in a list, and no other words are taken for its name", async () => {
  const R = await load("settings/targetReason.ts");
  const SAYS = {
    "Office: Lab: its plugin cannot be run on the hub's machine (/opt/lab)": ["Office: Lab：无法运行其沙箱插件", "Office: Lab：無法執行其沙箱外掛程式"],
    "Office: Lab: Office: Lab is paused by its operator (create: quota; back at 5)": ["Office: Lab：Office: Lab 已被运营方暂停", "Office: Lab：Office: Lab 已由營運方暫停"],
    "A: B: C: A: B: C is paused by its operator (create: A: B: C is off)": ["A: B: C：A: B: C 已被运营方暂停", "A: B: C：A: B: C 已由營運方暫停"],
    "Office: E2B: pill-sandbox-e2b is not installed on the hub's machine (it is not on the hub's PATH)": ["Office: E2B：中枢所在机器未安装 pill-sandbox-e2b", "Office: E2B：中樞所在機器未安裝 pill-sandbox-e2b"],
  };
  const cloud = "Cloud: Cloud is paused by its operator (create: quota)";
  for (const [words, [cn, tw]] of Object.entries(SAYS)) {
    assert.deepEqual(await each(() => R.reasonSaid(words)), [words, cn, tw]);
    assert.deepEqual(await each(() => R.reasonSaid(`${words}; ${cloud}`)), [`${words}; ${cloud}`, `${cn}；Cloud：Cloud 已被运营方暂停`, `${tw}；Cloud：Cloud 已由營運方暫停`]);
    assert.deepEqual(await each(() => R.reasonSaid(`${cloud}; ${words}`)), [`${cloud}; ${words}`, `Cloud：Cloud 已被运营方暂停；${cn}`, `Cloud：Cloud 已由營運方暫停；${tw}`]);
  }
  const kept = [
    "Lab: quota exceeded: Cloud is offline",
    "Lab: quota exceeded: Cloud is paused by its operator (x)",
    "Office: Lab: quota exceeded; Cloud: Cloud is off",
    "Office: Lab: quota exceeded; Office: Cloud: its plugin cannot be run on the hub's machine (/opt/cloud)",
    "Office: Lab: Office: Lab is paused by its operator (a (b); c: d)",
  ];
  for (const words of kept) assert.deepEqual(await each(() => R.reasonSaid(words)), [words, words, words]);
});

test("an integration's line with space or a new line at its end is said, or shown as it is, and never throws", async () => {
  const A = await load("thread/actionLanguage.ts");
  const said = (text) => A.saidLabel({ kind: "action", text, state: "done", category: "integration", toolId: "integration_exec" });
  assert.deepEqual(await each(() => said("Searched GitHub")), ["Searched GitHub", "已在 GitHub 上搜索", "已在 GitHub 上搜尋"]);
  for (const end of [" ", "\n", " \n"]) assert.deepEqual((await each(() => said(`Searched GitHub${end}`))).slice(1), ["已在 GitHub 上搜索", "已在 GitHub 上搜尋"], JSON.stringify(end));
  // A verb alone, and words on two lines, are no line of the node's.
  for (const text of ["Searched ", "Searched  ", "Searched \n", "Searched GitHub\nand more", "Searched on "]) assert.deepEqual(await each(() => said(text)), [text, text, text], JSON.stringify(text));
});
