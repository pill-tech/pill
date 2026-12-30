// The native shell's words in its three languages, English, Simplified and Traditional Chinese (wiki
// `architecture/i18n-chinese-localization`, Wave I7B), read from the tables and the sources themselves:
//
//   - Every table reads (XML, `.strings`), and holds the same keys, with the same placeholders, in each language.
//   - Every word the code asks for is in the tables, every word in them is asked for, and none is left in the code.
//   - The Chinese keeps the glossary (§6 spacing and punctuation, §7 voice, §8 each region's own words and characters), and
//     iOS and Android say one thing one way.
//   - A build has Chinese only when it asks for it (PILL_I18N_CHINESE=1), and the build scripts ask for it unless told not to.
//
//   node --test scripts/native-i18n.test.mjs      (in pill/mobile)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";

const MOBILE = resolve(import.meta.dirname, "..");
const read = (rel) => readFileSync(join(MOBILE, rel), "utf8");
const files = (dir, ext) =>
  readdirSync(join(MOBILE, dir), { recursive: true, withFileTypes: true })
    .filter((e) => e.isFile() && e.name.endsWith(ext) && !/[\\/](\.build|build|node_modules|Tests)([\\/]|$)/.test(e.parentPath))
    .map((e) => join(e.parentPath, e.name).slice(MOBILE.length + 1))
    .sort();

// ------------------------------------------------------------------------------------------------- the readers

/** An Android `<resources>` file's strings. Throws on anything but comments and whole `<string>`s, or a name said twice. */
export function readXml(text) {
  const body = /^<\?xml version=['"]1\.0['"] encoding=['"]utf-8['"]\?>\s*(?:<!--(?:(?!--)[\s\S])*-->\s*)*<resources>([\s\S]*)<\/resources>\s*$/.exec(text)?.[1];
  if (body === undefined) throw new Error("not a <resources> file");
  const out = new Map();
  const rest = body.replace(/<!--((?:(?!--)[\s\S])*)-->/g, "").replace(/<string name="(\w+)"( translatable="false")?>([^<]*)<\/string>/g, (_, name, fixed, raw) => {
    if (/&(?!(amp|lt|gt|quot|apos|#\d+);)/.test(raw)) throw new Error(`${name}: a bare &`);
    if (out.has(name)) throw new Error(`${name}: said twice`);
    const quoted = /^"(.*)"$/s.exec(raw);
    if (!quoted && raw !== raw.trim()) throw new Error(`${name}: space at an end Android drops (quote it)`);
    const inner = quoted ? quoted[1] : raw;
    if (/(^|[^\\])['"]/.test(inner)) throw new Error(`${name}: a quote not escaped`);
    out.set(name, { value: inner.replace(/\\(['"\\])/g, "$1").replaceAll("&amp;", "&"), fixed: !!fixed });
    return "";
  });
  if (rest.trim()) throw new Error(`not a whole string: ${rest.trim().slice(0, 80)}`);
  return out;
}

/** A `.strings` table. Throws on anything but comments and `"key" = "value";`, or a key said twice. */
export function readStrings(text) {
  const out = new Map();
  const token = /\s+|\/\*[\s\S]*?\*\/|"((?:[^"\\\n]|\\["\\n])*)"\s*=\s*"((?:[^"\\\n]|\\["\\n])*)"\s*;/y;
  const plain = (s) => s.replace(/\\(["\\n])/g, (_, c) => (c === "n" ? "\n" : c));
  for (let at = 0; at < text.length; at = token.lastIndex) {
    token.lastIndex = at;
    const m = token.exec(text);
    if (!m) throw new Error(`not a pair: ${text.slice(at, at + 80)}`);
    if (m[1] === undefined) continue;
    const key = plain(m[1]);
    if (out.has(key)) throw new Error(`${key}: said twice`);
    out.set(key, plain(m[2]));
  }
  return out;
}

const androidTable = (dir) => new Map(["strings.xml", "widget_strings.xml"].flatMap((f) => [...readXml(read(`${dir}/${f}`))]));
const values = (t) => new Map([...t].filter(([, v]) => !v.fixed).map(([k, v]) => [k, v.value]));
const RES = "android/app/src/main/res/values";
const ZH_RES = "android/app/src/chinese/res";
const ANDROID = { en: values(androidTable(RES)), hans: values(androidTable(`${ZH_RES}/values-zh-rCN`)), hant: values(androidTable(`${ZH_RES}/values-zh-rTW`)) };
const LPROJ = { en: "en", hans: "zh-Hans", hant: "zh-Hant" };
const ios = (dir, table) => Object.fromEntries(Object.entries(LPROJ).map(([l, name]) => [l, readStrings(read(`${dir}/${name}.lproj/${table}.strings`))]));
const IOS = ios("ios/Localization", "Localizable");
const INFO = ios("ios/App/App", "InfoPlist");
const SIRI = ios("ios/App/App", "AppShortcuts");
const TABLES = { Android: ANDROID, iOS: IOS, InfoPlist: INFO, AppShortcuts: SIRI };

const PLACEHOLDER = /%(?:\d+\$)?[@sd]|\$\{applicationName\}/g;
const NAME = "\ufffc";

// ------------------------------------------------------------------------------------------------- parity

test("the readers refuse what the platforms would", () => {
  const xml = (s) => `<?xml version="1.0" encoding="utf-8"?>\n<resources>${s}</resources>`;
  for (const bad of ['<string name="a">it\'s</string>', '<string name="a">x</strin>', '<string name="a">x</string><string name="a">y</string>', '<string name="a"> x</string>', '<string name="a">a & b</string>', "<!-- a -- b -->"]) {
    assert.throws(() => readXml(xml(bad)), undefined, bad);
  }
  assert.equal(readXml(xml('<string name="a">" in %1$s"</string>')).get("a").value, " in %1$s");
  for (const bad of ['"a" = "b"', '"a" = "b"; "a" = "c";', '"a" = "b"c";', "a = b;"]) assert.throws(() => readStrings(bad), undefined, bad);
  assert.deepEqual([...readStrings('/* x */\n"a \\"b\\"" = "c";\n')], [['a "b"', "c"]]);
});

for (const [name, t] of Object.entries(TABLES)) {
  test(`${name}: the same keys and placeholders in all three languages`, () => {
    assert.ok(t.en.size >= 5);
    for (const l of ["hans", "hant"]) {
      assert.deepEqual([...t[l].keys()].sort(), [...t.en.keys()].sort(), l);
      for (const [key, en] of t.en) {
        const zh = t[l].get(key);
        assert.ok(zh.trim(), `${l} ${key}: empty`);
        assert.deepEqual((zh.match(PLACEHOLDER) ?? []).sort(), (en.match(PLACEHOLDER) ?? []).sort(), `${l} ${key}: its placeholders`);
      }
    }
    // `Say.fill` puts in text alone.
    for (const [key, en] of t.en) assert.doesNotMatch(en, /%(\d+\$)?[df]|%l/, key);
  });
}

test("the names that are not words are left alone", () => {
  const all = androidTable(RES);
  for (const [k, v] of [["app_name", "Pill"], ["title_activity_main", "Pill"], ["package_name", "dev.pill.app"], ["custom_url_scheme", "dev.pill.app"]]) {
    assert.deepEqual(all.get(k), { value: v, fixed: true }, k);
  }
  for (const f of files("ios", "Info.plist").filter((f) => !f.includes("CapApp"))) assert.match(read(f), /<key>CFBundleDisplayName<\/key>\s*<string>Pill<\/string>/, f);
  for (const l of Object.keys(LPROJ)) assert.ok(!INFO[l].has("CFBundleDisplayName") && !INFO[l].has("CFBundleName"), l);
});

// ------------------------------------------------------------------------------------------------- the code and the tables

const swiftFiles = () => files("ios", ".swift").filter((f) => !/Debug\/|Fixtures|SceneDelegate|Package\.swift/.test(f));
const kotlinFiles = () => files("android/app/src/main", ".kt").filter((f) => !/WidgetDebug|WidgetFixtures/.test(f));
const LITERAL = String.raw`"((?:[^"\\]|\\.)*)"`;
const unescape = (s) => s.replace(/\\(["'\\])/g, "$1");
/** Swift without its comments: `//` at a line's start or after a space (never a link's). */
const uncommented = (src) => src.replace(/(^|\s)\/\/.*$/gm, "$1");

test("iOS: every word the code asks for is in the table, in its English, and every one there is asked for", () => {
  const asked = new Map();
  for (const f of swiftFiles()) {
    const src = uncommented(read(f));
    for (const m of src.matchAll(new RegExp(String.raw`NSLocalizedString\(${LITERAL}(?:, value: ${LITERAL})?, comment: ${LITERAL}\)`, "g"))) asked.set(unescape(m[1]), m[2] === undefined ? unescape(m[1]) : unescape(m[2]));
    // Every lookup is by a literal this can read, but the sign-in page's, whose words are the desktop's.
    const dynamic = [...src.matchAll(/NSLocalizedString\((?!")([\w.]+)/g)].map((m) => m[1]);
    assert.deepEqual(dynamic, f.endsWith("/OauthCapture.swift") ? ["english.title", "english.line"] : [], f);
    // SwiftUI and App Intents look their own literals up.
    for (const re of [String.raw`\bText\(${LITERAL}\)`, String.raw`\.accessibilityLabel\(${LITERAL}\)`, String.raw`\.configurationDisplayName\(${LITERAL}\)`, String.raw`\.description\(${LITERAL}\)`, String.raw`LocalizedStringResource = ${LITERAL}`, String.raw`IntentDescription\(${LITERAL}\)`, String.raw`@Parameter\(title: ${LITERAL}\)`, String.raw`TypeDisplayRepresentation = ${LITERAL}`, String.raw`shortTitle: ${LITERAL}`]) {
      for (const m of src.matchAll(new RegExp(re, "g"))) {
        assert.doesNotMatch(m[1], /\\\(/, `${f}: ${m[0]} puts a value in a word itself: Say.fill`);
        asked.set(unescape(m[1]), unescape(m[1]));
      }
    }
  }
  for (const m of read("ios/PillCore/Sources/PillCore/OauthCapture.swift").matchAll(/"((?:Sign-in|You can close)[^"]*)"/g)) asked.set(m[1], m[1]);
  assert.deepEqual([...IOS.en.keys()].sort(), [...asked.keys()].sort());
  for (const [key, english] of asked) assert.equal(IOS.en.get(key), english, key);
});

test("iOS: the reasons and what Siri hears are Info.plist's and the code's", () => {
  const plist = read("ios/App/App/Info.plist");
  const reasons = [...plist.matchAll(/<key>(NS\w+UsageDescription)<\/key>\s*<string>([^<]*)<\/string>/g)].map((m) => [m[1], m[2]]);
  assert.deepEqual([...INFO.en].sort(), reasons.sort());
  const intents = read("ios/App/App/AppIntents/PillIntents.swift");
  const phrases = [...intents.matchAll(/"([^"\n]*\\\(\.applicationName\)[^"\n]*)"/g)].map((m) => m[1].replace("\\(.applicationName)", "${applicationName}"));
  assert.deepEqual([...SIRI.en.keys()].sort(), phrases.sort());
  for (const [k, v] of SIRI.en) assert.equal(v, k);
});

test("Android: every word the code asks for is in the table, and every one there is asked for", () => {
  const asked = new Set();
  for (const f of kotlinFiles()) for (const m of read(f).matchAll(/\bR\.string\.(\w+)/g)) asked.add(m[1]);
  for (const f of files("android/app/src/main", ".xml")) for (const m of read(f).matchAll(/@string\/(\w+)/g)) asked.add(m[1]);
  const all = new Set(androidTable(RES).keys());
  for (const name of asked) assert.ok(all.has(name), name);
  // The last two are Capacitor's.
  assert.deepEqual([...all].filter((n) => !asked.has(n)), ["package_name", "custom_url_scheme"]);
});

test("no English is left in the code where a person would read it", () => {
  const word = String.raw`"(?=[^"]*[a-z]{2})(?!Pill"|dev\.pill\.)[^"$\\]*"`;
  const shown = {
    ".kt": [String.raw`\b(?:hint|contentDescription|cta\.text) = ${word}`, String.raw`\b(?:label|capsule|Words|Chip|Token|token)\(${word}`, String.raw`\.set(?:ContentTitle|ContentText|Title|Subtitle|Label|NegativeButtonText)\(${word}`, String.raw`\bwords = ${word}`, String.raw`stateDescription\([^)]*${word}`, String.raw`(?:\?:|ifEmpty \{) "[A-Z]`, String.raw`, "(?!Pill")[A-Z][a-z]+(?:[ -][a-z]+)*"[,)]`, String.raw`Toast\.makeText\([^,]*, ${word}`],
    ".swift": [String.raw`\b(?:text|word|token|label): ${word}`, String.raw`\bUI(?:Action|Command|AlertController)\(title: ${word}`, String.raw`\bcontent\.(?:title|body|subtitle) = ${word}`, String.raw`\.title = ${word}`, String.raw`textInput\w+: ${word}`, String.raw`(?:\?|:|\?\?) "(?!Pill")[A-Z][a-z]+(?: [a-z]+)*"(?! *[:,\]])`, String.raw`(?:argument|return): ?"[A-Z]`],
  };
  const bad = [];
  for (const f of [...kotlinFiles(), ...swiftFiles()]) {
    // What the page is told when a call fails (`reject`) is for the web client, which says it in its own words; a word
    // looked up, by `NSLocalizedString` or by App Intents itself, is not left in the code.
    const src = uncommented(read(f)).replace(/^\s*\/?\*.*$/gm, "").replace(/^.*\bcall\.reject\(.*$/gm, "")
      .replace(new RegExp(String.raw`NSLocalizedString\(${LITERAL}(?:, value: ${LITERAL})?, comment: ${LITERAL}\)|@Parameter\(title: ${LITERAL}\)`, "g"), "");
    for (const re of shown[f.endsWith(".kt") ? ".kt" : ".swift"]) for (const m of src.matchAll(new RegExp(re, "g"))) bad.push(`${f}: ${m[0]}`);
  }
  // Read by nobody: an HTTP status, and a project of the Debug build's preview.
  const known = [/CleartextGuardClient\.kt: , "Forbidden",$/, /ShareTargetActivity\.kt: , "Mobile"\)$/];
  assert.deepEqual(bad.filter((b) => !known.some((k) => k.test(b))), []);
});

// ------------------------------------------------------------------------------------------------- the glossary

const HAN = "\\u3400-\\u9fff\\uf900-\\ufaff";
/** The characters a legacy set holds: GB 2312's hanzi are the simplified ones, Big5's first level the traditional in use. */
function charset(label, leads, trails) {
  const decoder = new TextDecoder(label);
  const out = new Set();
  for (let a = leads[0]; a <= leads[1]; a++) for (const [from, to] of trails) for (let b = from; b <= to; b++) out.add(decoder.decode(new Uint8Array([a, b])));
  return out;
}
const SIMPLIFIED = charset("gbk", [0xb0, 0xf7], [[0xa1, 0xfe]]);
const TRADITIONAL = charset("big5", [0xa4, 0xc6], [[0x40, 0x7e], [0xa1, 0xfe]]);

/** §8: never in Taiwan's Chinese, and what is said instead. */
const NOT_HANT = "軟件 軟體, 網絡 網路, 信息 資訊, 默認 預設, 保存 儲存, 搜索 搜尋, 登錄 登入, 運行 執行, 代碼 程式碼, 命令 指令, 鏈接 連結, 設備 裝置, 緩存 快取, 刷新 重新整理, 創建 建立, 集成 整合, 歸檔 封存, 屏幕 螢幕, 鼠標 滑鼠, 菜單 選單, 窗口 視窗, 用戶 使用者, 賬號 帳號, 服務器 伺服器, 數據 資料, 實時 即時, 優化 最佳化, 兼容 相容, 配置 設定, 支持 支援, 視頻 影片, 音頻 音訊, 粘貼 貼上, 剪貼板 剪貼簿, 加載 載入, 激活 啟用, 全屏 全螢幕, 後台 背景, 內存 記憶體, 硬盤 硬碟, 調試 偵錯, 模板 範本, 二維碼 QR Code, 高級 進階, 自定義 自訂, 撤銷 復原, 批量 批次, 導入 匯入, 導出 匯出, 圖標 圖示, 拖拽 拖曳, 字體 字型, 界面 介面, 智能 智慧, 發送 傳送, 項目 專案";
/** §8: never in the Mainland's Chinese, and what is said instead. */
const NOT_HANS = "软体 软件, 网路 网络, 资讯 信息, 讯息 消息, 预设 默认, 储存 保存, 搜寻 搜索, 登入 登录, 程式 程序, 连结 链接, 装置 设备, 快取 缓存, 档案 文件, 资料夹 文件夹, 专案 项目, 设定 设置, 萤幕 屏幕, 滑鼠 鼠标, 选单 菜单, 视窗 窗口, 帐号 账号, 伺服器 服务器, 资料库 数据库, 相容 兼容, 支援 支持, 影片 视频, 贴上 粘贴, 载入 加载, 记忆体 内存, 范本 模板, 进阶 高级, 自订 自定义, 复原 撤销, 汇入 导入, 汇出 导出, 图示 图标, 拖曳 拖拽, 字型 字体, 介面 界面, 封存 归档, 收件匣 收件箱, 核准 批准";
const terms = (list) => list.split(", ").map((pair) => [pair.slice(0, pair.indexOf(" ")), pair.slice(pair.indexOf(" ") + 1)]);
const REGION = { hans: terms(NOT_HANS), hant: terms(NOT_HANT) };
const CHARS = { hans: SIMPLIFIED, hant: TRADITIONAL };
/** Always in English, in this casing (§1). */
const NAMES = ["Pill", "Siri", "Wi-Fi", "Hive", "Redpill", "Git", "PR", "MCP", "CLI", "API", "SSH", "OAuth", "QR", "URL", "PDF", "ID"];

/** What the glossary refuses in one Chinese string; `english`, its English. */
export function faults(l, zh, english, { spoken = false } = {}) {
  const out = [];
  const no = (re, why) => new RegExp(re, "u").test(said) && out.push(why);
  const said = zh.replace(PLACEHOLDER, NAME);
  for (const c of said.match(new RegExp(`[${HAN}]`, "gu")) ?? []) if (!CHARS[l].has(c)) out.push(`${c} is not this script's`);
  for (const [bad, good] of REGION[l]) if (said.includes(bad)) out.push(`${bad}: ${good}`);
  if (l === "hant" && said.includes("文件") && !/\bdoc(ument)?s?\b/i.test(english)) out.push("文件: 檔案");
  no("您", "您: 你");
  no("！|!", "an exclamation");
  no("成功|进行(?!中)|進行(?!中)|一下|哦|啦|——|～", "not the voice");
  no(l === "hans" ? "[\"'「」『』]" : "[\"'“”‘’]", l === "hans" ? "quotes are “”" : "quotes are 「」");
  no(`[${HAN}][,:;?.()]|[,:;?()][${HAN}]`, "half-width punctuation beside a Chinese character");
  no("[，。：；？（）、“”「」] | [，。：；？（）、“”「」]", "a space beside full-width punctuation");
  no(`[${HAN}][A-Za-z0-9+]|[A-Za-z0-9+][${HAN}]`, "no space between Chinese and Latin");
  no(`[${HAN}] +[${HAN}]|  |^ | $`, "a space between Chinese characters, or at an end");
  // `Say.fill` adds the space a value needs; what Siri hears is put in by iOS, which adds none.
  if (spoken) no(`[${HAN}]${NAME}|${NAME}[${HAN}]`, "no space beside the app's name");
  else no(`[${HAN}] ${NAME}|${NAME} [${HAN}]`, "a space beside a placeholder");
  if (/\.$/.test(english) !== /。$/.test(said)) out.push("a sentence ends with 。 and a label with nothing");
  for (const name of NAMES) {
    const count = (s) => (s.match(new RegExp(`(?<![A-Za-z])${name}(?![A-Za-z])`, "g")) ?? []).length;
    if (count(english) && !count(said)) out.push(`${name} stays`);
    if (new RegExp(`(?<![A-Za-z])${name}(?![A-Za-z])`, "i").test(said) && !count(said)) out.push(`${name}: its casing`);
  }
  return out;
}

test("the lint itself catches what it is for", () => {
  const cn = (zh, en = "x", o) => faults("hans", zh, en, o).length;
  const tw = (zh, en = "x", o) => faults("hant", zh, en, o).length;
  for (const zh of ["項目", "专案", "您好", "已保存！", "保存成功", "到Pill", "到 %@", "搜索 %@ 个项目", "你好,世界", "Pill ，好", "打开pill", "已保存。", "档案", "储存草稿", "等待中 "]) assert.ok(cn(zh) > 0, zh);
  for (const zh of ["项目", "項目", "保存草稿", "發送", "信息", "文件", "到 %1$s", "“專案”", "軟件", "设置"]) assert.ok(tw(zh) > 0, zh);
  assert.ok(cn("打开", "Open Pill") > 0 && cn("登录 Pill 后再分享", "Sign in to Pill.") > 0 && cn("向${applicationName}提问", "x", { spoken: true }) > 0);
  for (const zh of ["到%@", "搜索%@个项目", "1 个项目", "助手消息（安静）", "登录 Pill"]) assert.equal(cn(zh), 0, zh);
  assert.equal(tw("知識庫文件", "Wiki doc"), 0);
  assert.equal(tw("儲存草稿到%1$s"), 0);
});

for (const [name, t] of Object.entries(TABLES)) {
  test(`${name}: the Chinese keeps the glossary`, () => {
    const bad = [];
    for (const l of ["hans", "hant"]) {
      for (const [key, zh] of t[l]) {
        // Marks between names, and a language's own name.
        if (["name_separator", "name.separator", "sentence.separator"].includes(key)) continue;
        if (/^html[._]lang$/.test(key)) {
          assert.equal(zh, LPROJ[l]);
          continue;
        }
        for (const why of faults(l, zh, t.en.get(key), { spoken: name === "AppShortcuts" })) bad.push(`${l} ${key} "${zh}": ${why}`);
      }
    }
    assert.deepEqual(bad, []);
  });
}

test("iOS and Android say one thing one way", () => {
  const plain = (s) => s.replace(/%(?:\d+\$)?[@s]/g, "%@");
  for (const l of ["hans", "hant"]) {
    const android = new Map();
    for (const [key, en] of ANDROID.en) android.set(plain(en), (android.get(plain(en)) ?? new Set()).add(plain(ANDROID[l].get(key))));
    let shared = 0;
    for (const [key, en] of IOS.en) {
      const theirs = android.get(plain(en));
      if (!theirs) continue;
      shared++;
      assert.ok(theirs.has(IOS[l].get(key)), `${l} "${en}": iOS "${IOS[l].get(key)}", Android "${[...theirs].join('", "')}"`);
    }
    assert.ok(shared >= 50, `${shared} said on both`);
  }
});

test("the desktop's shell says the same things the same way", () => {
  // `T`'s words in the desktop's i18n.rs, each with its English and both Chineses; the sign-in page's English is a constant's.
  const words = [...read("../desktop/src/i18n.rs").matchAll(/^    (\w+): (?:"([^"]*)"|crate::oauth_capture::(\w+)\.(\d)), "([^"]*)", "([^"]*)";$/gm)];
  assert.ok(words.length >= 45, `${words.length} read`);
  const page = Object.fromEntries([...read("../desktop/src/oauth_capture.rs").matchAll(/const (RECEIVED|CANCELLED|FAILED): \(&str, &str\) = \("([^"]*)", "([^"]*)"\);/g)].map((m) => [m[1], [m[2], m[3]]]));
  const plain = (s) => s.replace(/%(?:\d+\$)?[@s]|\{n\}/g, "%@").toLowerCase();
  let shared = 0;
  for (const [, key, literal, constant, at, hans, hant] of words) {
    // A tooltip's parts are joined as clauses are, names on a phone as a list.
    if (key === "TooltipJoin") continue;
    const en = literal ?? page[constant][at];
    for (const [name, t] of [["Android", ANDROID], ["iOS", IOS]]) {
      const theirs = [...t.en].filter(([, said]) => plain(said) === plain(en)).map(([k]) => k);
      if (!theirs.length) continue;
      shared++;
      for (const [l, ours] of [["hans", hans], ["hant", hant]]) {
        assert.ok(theirs.some((k) => plain(t[l].get(k)) === plain(ours)), `${key}, "${en}": the desktop's "${ours}", ${name}'s "${theirs.map((k) => t[l].get(k)).join('", "')}"`);
      }
    }
  }
  assert.ok(shared >= 16, `${shared} said on both`);
});

// ------------------------------------------------------------------------------------------------- the builds

test("Android: Chinese is in a build only when it asks for it, and Hong Kong and Macao read Taiwan's", () => {
  const gradle = read("android/app/build.gradle.kts");
  assert.match(gradle, /val chinese: Boolean = setting\("PILL_I18N_CHINESE", "pillI18nChinese"\) == "1"/);
  assert.match(gradle, /if \(chinese\) sourceSets\.getByName\("main"\)\.res\.directories\.add\("src\/chinese\/res"\)/);
  assert.equal(gradle.match(/src\/chinese\/res"/g).length, 1);
  for (const set of ["main", "play", "foss"]) {
    const res = join(MOBILE, `android/app/src/${set}/res`);
    if (existsSync(res)) assert.deepEqual(readdirSync(res).filter((d) => /^values-(b\+)?zh/.test(d)), [], set);
  }
  // Android matches a language by its script (ResTable_config::match, on 8 and up as here): a phone set to zh-Hant-HK or
  // zh-Hant-MO takes zh-rTW's table, and one set to zh-Hans-SG zh-rCN's. A values-zh, or one for Hong Kong alone, would
  // come first and have to be kept whole.
  assert.deepEqual(readdirSync(join(MOBILE, ZH_RES)).sort(), ["values-zh-rCN", "values-zh-rTW", "xml"]);
  for (const d of ["values-zh-rCN", "values-zh-rTW"]) assert.deepEqual(readdirSync(join(MOBILE, ZH_RES, d)).sort(), ["strings.xml", "widget_strings.xml"], d);
  assert.ok(Number(/minSdkVersion = (\d+)/.exec(read("android/variables.gradle"))[1]) >= 26);
});

test("Android 13's settings offer Pill's own languages, in a build with Chinese alone", () => {
  const gradle = read("android/app/build.gradle.kts");
  assert.match(gradle, /^if \(chinese\) androidComponents\.onVariants \{ variant -> variant\.sources\.manifests\.addStaticManifestFile\("src\/chinese\/AndroidManifest\.xml"\) \}$/m);
  // Gradle's own list would be of every library's languages too, and it refuses one written by hand beside it.
  assert.doesNotMatch(gradle, /generateLocaleConfig/);
  assert.deepEqual(readdirSync(join(MOBILE, "android/app/src/chinese")).sort(), ["AndroidManifest.xml", "res"]);
  const bare = (rel) => read(rel).replace(/<!--[\s\S]*?-->/g, "").replace(/\s+/g, " ");
  const over = bare("android/app/src/chinese/AndroidManifest.xml");
  assert.match(over, /<application android:localeConfig="@xml\/locales_config" tools:targetApi="33" \/> <\/manifest>/);
  assert.equal(over.match(/<(?!\?|\/)/g).length, 2, "nothing else is laid over");
  assert.deepEqual(readdirSync(join(MOBILE, ZH_RES, "xml")), ["locales_config.xml"]);
  assert.deepEqual([...bare(`${ZH_RES}/xml/locales_config.xml`).matchAll(/<locale android:name="([^"]*)" \/>/g)].map((m) => m[1]), Object.values(LPROJ));
  for (const set of ["main", "play", "foss"]) {
    const manifest = `android/app/src/${set}/AndroidManifest.xml`;
    if (existsSync(join(MOBILE, manifest))) assert.doesNotMatch(read(manifest), /localeConfig/, set);
    assert.ok(!existsSync(join(MOBILE, `android/app/src/${set}/res/xml/locales_config.xml`)), set);
  }
});

test("Android: a widget is drawn again when the phone's language changes", () => {
  const manifest = read("android/app/src/main/AndroidManifest.xml");
  for (const w of ["InboxWidgetReceiver", "RunningThreadsWidgetReceiver", "QuickCaptureWidgetReceiver"]) {
    const at = manifest.indexOf(`android:name=".widgets.${w}"`);
    assert.match(manifest.slice(at, manifest.indexOf("</receiver>", at)), /<action android:name="android\.intent\.action\.LOCALE_CHANGED" \/>/, w);
  }
});

/** A little YAML: maps, lists and scalars by indent, as project.yml is written. Throws on a tab, a bad indent, or a key said twice. */
export function readYaml(text) {
  const lines = text.split("\n").map((raw, n) => ({ n: n + 1, raw })).filter(({ raw }) => raw.trim() && !/^\s*#/.test(raw)).map(({ n, raw }) => {
    if (/^\s*\t/.test(raw)) throw new Error(`line ${n}: a tab`);
    return { n, indent: raw.search(/\S/), text: raw.trim().replace(/\s+#.*$/, "") };
  });
  let i = 0;
  const scalar = (s, n) => {
    const quoted = /^"(.*)"$/.exec(s);
    if (quoted) return quoted[1];
    if (/^["*&!%@`|>]/.test(s) || /: /.test(s)) throw new Error(`line ${n}: quote ${s}`);
    return s === "{}" ? {} : s;
  };
  const block = (indent) => {
    const list = lines[i].text.startsWith("- ");
    const out = list ? [] : {};
    while (i < lines.length && lines[i].indent === indent) {
      const line = lines[i];
      if (line.text.startsWith("- ") !== list) throw new Error(`line ${line.n}: a list and a map`);
      if (list) {
        const item = line.text.slice(2);
        if (/^[\w-]+:( |$)/.test(item)) {
          lines[i] = { n: line.n, indent: indent + 2, text: item };
          out.push(block(indent + 2));
        } else {
          out.push(scalar(item, line.n));
          i++;
        }
        continue;
      }
      const m = /^([\w.-]+):(?: (.*))?$/.exec(line.text);
      if (!m) throw new Error(`line ${line.n}: ${line.text}`);
      if (m[1] in out) throw new Error(`line ${line.n}: ${m[1]} said twice`);
      i++;
      if (m[2] !== undefined) out[m[1]] = scalar(m[2], line.n);
      else out[m[1]] = i < lines.length && (lines[i].indent > indent || (lines[i].indent === indent && lines[i].text.startsWith("- "))) ? block(lines[i].indent) : null;
    }
    if (i < lines.length && lines[i].indent > indent) throw new Error(`line ${lines[i].n}: indented too far`);
    return out;
  };
  const out = block(0);
  if (i < lines.length) throw new Error(`line ${lines[i].n}: ${lines[i].text}`);
  return out;
}

test("the build scripts ask for Chinese unless told not to, and say so to what they run", () => {
  for (const script of ["build-ios-ipa.sh", "build-android.sh"]) {
    const lines = read(`scripts/${script}`).split("\n").filter((l) => !l.startsWith("#") && l.includes("PILL_I18N_CHINESE"));
    assert.equal(lines.length, 1, script);
    for (const [given, want] of [[undefined, "1"], ["", "1"], ["1", "1"], ["0", "0"]]) {
      const env = { PATH: process.env.PATH, ...(given === undefined ? {} : { PILL_I18N_CHINESE: given }) };
      assert.equal(execFileSync("bash", ["-euc", `${lines[0]}\nbash -c 'printf %s "$PILL_I18N_CHINESE"'`], { env, encoding: "utf8" }), want, `${script}, given ${given}`);
    }
  }
});

test("iOS: every target carries the one table, and Chinese is in a build only when it asks for it", () => {
  const project = readYaml(read("ios/project.yml"));
  assert.equal(project.options.developmentLanguage, "en");
  assert.deepEqual(Object.keys(project.targets), ["App", "PillNotificationService", "PillShareExtension", "PillWidgets"]);
  for (const [name, target] of Object.entries(project.targets)) assert.equal(target.sources.filter((s) => s.path === "../Localization").length, 1, name);
  // XcodeGen's known regions are these folders'.
  for (const dir of ["ios/Localization", "ios/App/App"]) {
    assert.deepEqual(readdirSync(join(MOBILE, dir)).filter((d) => d.endsWith(".lproj") && d !== "Base.lproj").sort(), ["en.lproj", "zh-Hans.lproj", "zh-Hant.lproj"], dir);
  }
  const base = project.settings.base;
  const chinese = "*/zh-Hans.lproj/* */zh-Hant.lproj/*";
  assert.equal(base.EXCLUDED_SOURCE_FILE_NAMES, chinese);
  assert.equal(base.INCLUDED_SOURCE_FILE_NAMES, "$(PILL_CHINESE_$(PILL_CHINESE))");
  assert.equal(base.PILL_CHINESE, "${PILL_I18N_CHINESE}");
  assert.deepEqual(Object.keys(base).filter((k) => /^PILL_CHINESE_/.test(k)), ["PILL_CHINESE_1"]);
  assert.equal(base.PILL_CHINESE_1, chinese);
});
