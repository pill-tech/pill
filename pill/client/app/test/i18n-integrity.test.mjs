// The catalogs (src/i18n/catalogs), held whole: every language says every key of the English and no other, with the same
// placeholders, in its own region's words (`i18n-lint.mjs`); every file that says a word brings its English in; and none
// of the Chinese is on the first screen's path or in what a page in English fetches.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { APP, SRC, load } from "./appearance-lib.mjs";
import { NOT_IN, WHOLE_PHRASES, faults, keysHeld, keysSaid, placeholders, uncommented } from "./i18n-lint.mjs";
import { bootGraph } from "../tools/boot-graph.mjs";

const DIR = join(SRC, "i18n/catalogs");
const LOCALES = ["zh-CN", "zh-TW"];
const namespaces = (locale) => readdirSync(join(DIR, locale)).filter((f) => f !== "index.ts").map((f) => f.replace(/\.ts$/, "")).sort();
const NAMES = namespaces("en");
const { englishOf } = await load("i18n/english.ts");
const EN = Object.fromEntries(await Promise.all(NAMES.map(async (n) => [n, (await load(`i18n/catalogs/en/${n}.ts`))[n]])));
const ZH = Object.fromEntries(await Promise.all(LOCALES.map(async (l) => [l, (await load(`i18n/catalogs/${l}/index.ts`)).words])));
const { TIME_WORDS } = await load("i18n/timeWords.ts");
const { NATIVE_NAME } = await load("i18n/detect.ts");

test("a namespace is a file of its own name in every language, listed in each, and says its English under that name", () => {
  assert.ok(NAMES.length >= 31, NAMES.join());
  for (const n of NAMES) {
    assert.ok(EN[n], `catalogs/en/${n}.ts exports ${n}`);
    assert.equal(englishOf(n), EN[n], `catalogs/en/${n}.ts says english("${n}", …)`);
  }
  const listed = [...readFileSync(join(DIR, "en/index.ts"), "utf8").matchAll(/^ {2}(\w+): typeof \1;$/gm)].map((m) => m[1]).sort();
  assert.deepEqual(listed, NAMES, "catalogs/en/index.ts");
  for (const l of LOCALES) {
    assert.deepEqual(namespaces(l), NAMES, l);
    assert.deepEqual(Object.keys(ZH[l]).sort(), NAMES, `catalogs/${l}/index.ts`);
  }
});

test("every key is in every language, none is left over, none is empty, and each fills the same placeholders", () => {
  const wrong = [];
  for (const l of LOCALES)
    for (const n of NAMES) {
      for (const k of Object.keys(EN[n])) if (!(k in ZH[l][n])) wrong.push(`${l} ${n}.${k}: missing`);
      for (const [k, value] of Object.entries(ZH[l][n])) {
        if (!(k in EN[n])) wrong.push(`${l} ${n}.${k}: not a key of the English`);
        else if (typeof value !== "string" || !value.trim()) wrong.push(`${l} ${n}.${k}: empty`);
        else if (placeholders(value).join() !== placeholders(EN[n][k]).join()) wrong.push(`${l} ${n}.${k}: {${placeholders(value)}} for {${placeholders(EN[n][k])}}`);
      }
    }
  for (const n of NAMES) for (const [k, value] of Object.entries(EN[n])) {
    if (!value.trim()) wrong.push(`en ${n}.${k}: empty`);
    if (!/^[a-z][A-Za-z0-9]*(?:\.[a-z][A-Za-z0-9]*)*$/.test(k)) wrong.push(`en ${n}.${k}: a key is words joined by dots`);
  }
  assert.deepEqual(wrong, []);
});

test("each Chinese is its own region's: its words, its script, its punctuation, its voice", () => {
  const wrong = [];
  for (const l of LOCALES) {
    for (const n of NAMES) for (const [k, value] of Object.entries(ZH[l][n])) for (const f of faults(l, value, EN[n][k] ?? "")) wrong.push(`${l} ${n}.${k} “${value}”: ${f}`);
    // Times are said by plain functions, outside the catalogs, and held to the same.
    for (const [k, value] of Object.entries(TIME_WORDS[l])) for (const f of faults(l, value, k)) wrong.push(`${l} time ${k} “${value}”: ${f}`);
  }
  assert.deepEqual(wrong, []);
  assert.deepEqual(Object.keys(TIME_WORDS["zh-CN"]), Object.keys(TIME_WORDS["zh-TW"]));
  for (const k of Object.keys(TIME_WORDS["zh-CN"])) assert.deepEqual(placeholders(TIME_WORDS["zh-CN"][k]), placeholders(TIME_WORDS["zh-TW"][k]), k);
  // A language by its own name is said in its own script whatever the page's.
  for (const l of LOCALES) assert.deepEqual(faults(l, NATIVE_NAME[l], ""), []);
});

test("the lint sees what it is there for, and nothing in what is right", () => {
  // Every word of both lists, where nothing is said round it.
  for (const l of LOCALES) for (const [bad] of NOT_IN[l]) assert.ok(faults(l, bad, "").some((f) => f.startsWith(bad)), `${l} ${bad}`);
  assert.ok(NOT_IN["zh-TW"].length >= 64 && NOT_IN["zh-CN"].length >= 43);
  const seen = (l, value, english = "") => faults(l, value, english).join("; ");
  for (const [l, value, why, english] of [
    ["zh-TW", "開啟文件", /檔案/, "Open file"],
    ["zh-TW", "用戶名稱", /用戶: 使用者/, "Username"],
    ["zh-TW", "这个", /other script/],
    ["zh-TW", "什么", /么/],
    ["zh-TW", "整体", /体/, "Overall"],
    ["zh-TW", "1 万", /万/, "10k"],
    ["zh-TW", "聲音与語言", /与/, "Voice and language"],
    ["zh-TW", "手机", /机/, "Phone"],
    ["zh-TW", "新增項目", /項目: 專案/, "New project"],
    ["zh-TW", "字體", /字型/, "Font"],
    // Simplified, in characters Big5 has.
    ["zh-TW", "在后台", /后台: 背景/, "In the background"],
    ["zh-TW", "云端沙箱", /云端: 雲端/, "Cloud sandbox"],
    ["zh-TW", "制作影片", /制作: 製作/, "Make a video"],
    ["zh-TW", "并行", /并行: 並行/, "In parallel"],
    ["zh-TW", "复制", /复制: 複製/, "Copy"],
    ["zh-TW", "回复", /回复: 回覆/, "Reply"],
    ["zh-CN", "這個", /other script/],
    ["zh-CN", "您的设备", /您/],
    ["zh-CN", "已成功保存", /成功/],
    ["zh-CN", "进行归档", /进行/],
    ["zh-CN", "稍等一下", /filler/],
    ["zh-CN", "已保存！", /！/],
    ["zh-CN", "加载中...", /…/],
    ["zh-CN", "加载中……", /…/],
    ["zh-CN", "加载中…。", /…/],
    ["zh-CN", '打开"设置"', /straight/],
    ["zh-CN", "打开「设置」", /quotes/],
    ["zh-TW", "開啟“設定”", /quotes/],
    ["zh-CN", "未保存,请重试", /half-width/],
    ["zh-CN", "语言:简体中文", /half-width/],
    ["zh-CN", "删除这个会话?", /half-width/],
    ["zh-CN", "打开 {name}", /placeholder/],
    ["zh-CN", "{n} 个文件", /placeholder/],
    ["zh-CN", "PR {n} 已合并", /placeholder/, "PR {n} merged"],
    ["zh-CN", "在GitHub上查看", /no space/],
    ["zh-CN", "重启 pill", /pill: Pill/],
    ["zh-CN", "新建 pr", /pr: PR/],
    ["zh-CN", "已用 token", /Token/],
    ["zh-CN", "打开 Github", /GitHub/],
  ]) assert.match(seen(l, value, english), why, `${l} ${value}`);
  for (const [l, value, english] of [
    ["zh-TW", "知識庫文件", "Wiki doc"],
    ["zh-TW", "開啟文件", "Open document"],
    // The glossary's own words, past the end of Big5's whole rows, or right for the one English word.
    ["zh-TW", "外觀", "Appearance"],
    ["zh-TW", "金鑰", "Key"],
    ["zh-TW", "操作瀏覽器", "Browser"],
    ["zh-TW", "項目", "Item"],
    ["zh-TW", "{n}個項目", "{n} items"],
    ["zh-TW", "字體大小", "Font size"],
    ["zh-TW", "用戶端密鑰", "Client secret"],
    // Latin words keep their own space beside a value; only between it and Chinese is there none.
    ["zh-CN", "PR {n}已合并", "PR {n} merged"],
    ["zh-TW", "{n} PRs", "{n} PRs"],
    ["zh-CN", "显示“正在连接…”", "Shows “Connecting…”"],
    ["zh-TW", "顯示「正在連線…」，再試一次", "Shows “Connecting…”"],
    ["zh-TW", "確保存在", ""],
    ["zh-TW", "進行中", "In progress"],
    ["zh-CN", "进行中", "In progress"],
    ["zh-CN", "删除“{name}”？", ""],
    ["zh-CN", "在 GitHub 上查看 3 个 PR", ""],
    ["zh-CN", "2026年12月27日", ""],
    ["zh-CN", "打开 pill.dev", ""],
    ["zh-CN", "22:00–07:00", ""],
    ["zh-TW", "未儲存，請再試一次。", "Not saved. Try again."],
    ["zh-CN", "关闭这些 PRs", ""],
  ]) assert.deepEqual(faults(l, value, english ?? ""), [], `${l} ${value}`);
  // An entry of the allow-list is there for a word it hides.
  for (const l of LOCALES) for (const phrase of WHOLE_PHRASES[l]) assert.ok(NOT_IN[l].some(([bad]) => phrase.includes(bad)), phrase);
});

const FILES = readdirSync(SRC, { recursive: true }).map((f) => String(f).replaceAll("\\", "/")).filter((f) => /\.tsx?$/.test(f) && !f.startsWith("i18n/catalogs/"));
const code = (f) => uncommented(readFileSync(join(SRC, f), "utf8"));
const isKey = (key) => {
  const n = key.slice(0, key.indexOf("."));
  return key.slice(n.length + 1) in (EN[n] ?? {});
};

test("the keys a file says are seen however they are said", () => {
  const known = new Set(["shell.a", "shell.b", "shell.c", "home.x"]);
  const said = (text) => keysSaid(text, (k) => known.has(k)).sort();
  assert.deepEqual(said('t("shell.new")'), ["shell.new"], "in a call, a key or not");
  assert.deepEqual(said('t(x ? "shell.a" : "shell.new")'), ["shell.a", "shell.new"]);
  assert.deepEqual(said('t(\n  open()\n    ? "shell.a"\n    : kind === "home.x" ? "shell.b" : "shell.d",\n  { n: f("a.b", 1) },\n)'), ["shell.a", "shell.b", "shell.d"], "over lines, and neither what is compared nor what fills it");
  assert.deepEqual(said('tIn(locale(a, b), on ? "shell.a" : "shell.new", { n })'), ["shell.a", "shell.new"]);
  assert.deepEqual(said("t(`shell.${name}`)"), ["shell.${name}"]);
  assert.deepEqual(said('const SAYS = { open: "shell.a", shut: "shell.c" }; t(SAYS[state]); go("files.open")'), ["shell.a", "shell.c"], "in a table");
  assert.deepEqual(said('set("a.b"); emit("c.d")'), []);
  const held = (text) => keysHeld(text, (k) => known.has(k)).sort();
  assert.deepEqual(held('export const SAYS: Record<State, Key> = { open: "shell.a", shut: on ? "shell.b" : "shell.new" }; const L = ["shell.c"];'), ["shell.a", "shell.b", "shell.c"], "a table with no t beside it");
  assert.deepEqual(held('const at = (kind: Kind): Key => ("home.x");'), ["home.x"], "what a function answers");
  assert.deepEqual(held('send("shell.a", {}); void hub().call(\n  "shell.b",\n); if (k === "shell.c") go();'), [], "a command's name, and what is compared");
});

test("a file that says a namespace's words imports them, and every key it says is one", () => {
  const wrong = [];
  let said = 0;
  for (const f of FILES) {
    const text = code(f);
    if (f.startsWith("i18n/")) continue;
    // One with no `t` of its own may hold keys for a file that has it, and that file sees none of them: it brings their words.
    for (const key of /from "[./]+\/(?:i18n\/)?t"/.test(text) ? keysSaid(text, isKey) : keysHeld(text, isKey)) {
      said++;
      const [n] = key.split(".");
      if (!NAMES.includes(n)) wrong.push(`${f}: ${key} is in no namespace`);
      // `common` comes with `t` itself.
      else if (n !== "common" && !new RegExp(`^import "[./]+/i18n/catalogs/en/${n}";$`, "m").test(text)) wrong.push(`${f}: says ${key}, so it imports i18n/catalogs/en/${n}`);
      if (!key.includes("${") && !(key.slice(n.length + 1) in (EN[n] ?? {}))) wrong.push(`${f}: ${key} is no key`);
    }
  }
  assert.deepEqual(wrong, []);
  assert.ok(said >= 5, `${said} read`);
});

test("the Chinese is asked for by import() alone, so no page in English has any", () => {
  const eager = [];
  for (const f of FILES) {
    const text = code(f);
    for (const m of text.matchAll(/(?:from\s*|import\s+)["']([^"']*catalogs\/zh-[^"']*)["']/g)) if (!/^\s*import type/.test(text.slice(text.lastIndexOf("\n", m.index) + 1))) eager.push(`${f}: ${m[1]}`);
  }
  assert.deepEqual(eager, []);
  assert.deepEqual([...code("i18n/catalogs.ts").matchAll(/import\("([^"]+)"\)/g)].map((m) => m[1]), LOCALES.map((l) => `./catalogs/${l}/index`));
});

test("built: each Chinese is one chunk, and one of the integrations' names, off the first load and preloaded by nothing", (t) => {
  const dist = join(APP, "dist");
  if (!existsSync(join(dist, "index.html"))) return t.skip("no dist");
  const assets = readdirSync(join(dist, "assets")).filter((f) => f.endsWith(".js"));
  const boot = new Set(bootGraph(dist).js.map((f) => f.file));
  const html = readFileSync(join(dist, "index.html"), "utf8");
  for (const [l, words] of [["zh-CN", ZH["zh-CN"].settings["language.unchanged"]], ["zh-TW", ZH["zh-TW"].settings["language.unchanged"]]]) {
    const named = assets.filter((f) => f.startsWith(`i18n-${l}-`));
    // A file of one line in front of either, by the same name (`chunkFileNames`, chunks.ts): it holds none of the words.
    const front = named.filter((f) => /^export\{[^{}]*\}from"\.\/i18n-zh-[\w-]+\.js";?\s*$/.test(readFileSync(join(dist, "assets", f), "utf8")));
    for (const f of front) assert.ok(!boot.has(`assets/${f}`) && !html.includes(f), `${f} is on the first load`);
    const own = named.filter((f) => !front.includes(f));
    const chunk = own.filter((f) => !f.startsWith(`i18n-${l}-integrations-`));
    // Those of the built-in integrations, read with their catalog alone (settings/integrations/integrationSaid.ts).
    const names = own.filter((f) => !chunk.includes(f));
    assert.equal(names.length, 1, `${l}: ${names}`);
    assert.ok(readFileSync(join(dist, "assets", names[0]), "utf8").includes(l === "zh-CN" ? "日历与联系人" : "行事曆與聯絡人"));
    assert.ok(!boot.has(`assets/${names[0]}`) && !html.includes(names[0]), `${names[0]} is on the first load`);
    assert.equal(chunk.length, 1, `${l}: ${chunk}`);
    assert.ok(readFileSync(join(dist, "assets", chunk[0]), "utf8").includes(words), `${chunk[0]} holds its words`);
    assert.ok(!boot.has(`assets/${chunk[0]}`) && !html.includes(chunk[0]), `${chunk[0]} is on the first load`);
    const others = assets.filter((f) => f !== chunk[0] && readFileSync(join(dist, "assets", f), "utf8").includes(words));
    assert.deepEqual(others, [], `${l}'s words are in no other script`);
  }
});
