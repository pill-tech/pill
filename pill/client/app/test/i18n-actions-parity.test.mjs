// The action language in every language the app speaks (thread/actionWords.ts; glossary 5): each tool the hub has
// curated words for (`CURATED`, crates/hub/src/tools.rs), each kind of action, and each line the node writes itself
// (crates/node/src/action_label.rs, cua/actions.rs, engine.rs) is said in English, Simplified and Traditional Chinese.
// The lists are read from the Rust, so a tool or a line added there without its Chinese is red here. A transcript stays
// in English: what is drawn follows a switch, and nothing it is read for (its files, its tests, its file chip) is ever
// given the Chinese.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { APP, load } from "./appearance-lib.mjs";

const CRATES = join(APP, "../../crates");
const rust = (path) => readFileSync(join(CRATES, path), "utf8");

const { localeReadBy } = await load("i18n/current.ts");
const { loadCatalog } = await load("i18n/catalogs.ts");
const { actions: EN } = await load("i18n/catalogs/en/actions.ts");
const W = await load("thread/actionWords.ts");
const A = await load("thread/actionLanguage.ts");
const F = await load("thread/actionFile.ts");

const LOCALES = ["zh-CN", "zh-TW"];
let speaking = "en";
localeReadBy(() => speaking);
await Promise.all(LOCALES.map((l) => loadCatalog(l)));
const ZH = Object.fromEntries(await Promise.all(LOCALES.map(async (l) => [l, (await load(`i18n/catalogs/${l}/index.ts`)).words.actions])));
/** Runs `read` with the app speaking `locale`. */
const inLocale = (locale, read) => {
  speaking = locale;
  try {
    return read();
  } finally {
    speaking = "en";
  }
};
const HAN = /\p{Script=Han}/u;
const act = (text, more = {}) => ({ kind: "action", text, state: "done", ...more });

/** The hub's curated tools: `[id, label]`. */
const CURATED = (() => {
  const src = rust("hub/src/tools.rs");
  const from = src.indexOf("const CURATED: &[(&str, &str)] = &[");
  assert.ok(from > 0, "tools.rs has CURATED");
  return [...src.slice(from, src.indexOf("\n];", from)).matchAll(/^\s*\("([a-z0-9_]+)", "((?:[^"\\]|\\.)*)"\),$/gm)].map((m) => [m[1], m[2]]);
})();

test("every tool the hub has curated words for has its own in every language, and none is left over", () => {
  assert.ok(CURATED.length >= 380, `${CURATED.length} read`);
  const keys = CURATED.map(([id]) => `tool.${W.keyOf(id)}`);
  assert.equal(new Set(keys).size, CURATED.length, "no two tools share a key");
  for (const [id, label] of CURATED) assert.equal(EN[`tool.${W.keyOf(id)}`], label, `${id}: the English is the hub's own label`);
  for (const [locale, words] of [["en", EN], ...LOCALES.map((l) => [l, ZH[l]])]) {
    assert.deepEqual(keys.filter((k) => !words[k]?.trim()), [], `${locale}: tools with no words`);
    assert.deepEqual(Object.keys(words).filter((k) => k.startsWith("tool.") && !keys.includes(k)), [], `${locale}: words for no tool`);
  }
  for (const l of LOCALES) {
    for (const [id] of CURATED) {
      const words = ZH[l][`tool.${W.keyOf(id)}`];
      assert.match(words, HAN, `${l} ${id}`);
      // Its tense is put on as it is drawn, and a line has no end of its own.
      assert.doesNotMatch(words, /^(?:已|正在)|[。…，]$/, `${l} ${id}: ${words}`);
    }
  }
});

test("a curated tool's line is said in the app's language, running and done, by its id", () => {
  for (const l of LOCALES) inLocale(l, () => {
    for (const [id] of CURATED) {
      // Words no line of the node's own has: what is left to say it by is the tool.
      const line = (text) => A.saidLabel(act(text, { toolId: id, category: "other" }));
      const words = ZH[l][`tool.${W.keyOf(id)}`];
      assert.equal(line("Zapped the zeppelin today"), `已${words}`, `${l} ${id}`);
      // 在 is said once: `在留言板发帖` under way is `正在留言板发帖…`.
      assert.equal(line("Zapping the zeppelin today"), `正在${words.replace(/^在/, "")}…`, `${l} ${id}`);
    }
  });
});

test("each kind of action is summed up in every language, one 已 in front, joined by ，", () => {
  const listed = [...rust("proto/src/transcript.rs").match(/pub enum ActionCategory \{([\s\S]*?)\n\}/)[1].matchAll(/^ {4}([A-Z][a-z]+),$/gm)].map((m) => m[1].toLowerCase());
  assert.deepEqual([...A.ACTION_CATEGORIES].sort(), listed.sort(), "the kinds are the wire's");
  for (const c of [...listed, "tests", "drafted", "tried", "unsent", "emailDraft", "ask", "rest"]) for (const [l, words] of [["en", EN], ...Object.entries(ZH)]) assert.ok(words[`rollup.${c}`]?.trim(), `${l} rollup.${c}`);
  for (const c of listed) {
    assert.match(A.summarizeActions([act("x", { category: c })]), /^[A-Z]/, `en ${c}`);
    for (const l of LOCALES) {
      const one = inLocale(l, () => A.summarizeActions([act("x", { category: c })]));
      assert.match(one, /^已/, `${l} ${c}`);
      assert.match(one, HAN);
      assert.doesNotMatch(one, /[A-Za-z]|undefined|\{/, `${l} ${c}: ${one}`);
    }
  }
  const run = [act("Read 3 files", { category: "read" }), act("Read a.ts", { category: "read" }), act("Edited 2 files", { category: "edit" }), act("Ran node tests", { category: "run" })];
  assert.equal(A.summarizeActions(run), "Read 4 files, edited 2 files, ran tests");
  assert.equal(inLocale("zh-CN", () => A.summarizeActions(run)), "已读取 4 个文件，编辑 2 个文件，运行测试");
  assert.equal(inLocale("zh-TW", () => A.summarizeActions(run)), "已讀取 4 個檔案，編輯 2 個檔案，執行測試");
  const more = [...run, act("Posted to the board", { category: "board" }), act("Sent a message", { category: "message" }), { kind: "action", text: "+3 more steps", more: 3 }];
  assert.equal(A.summarizeActions(more), "Read 4 files, edited 2 files, ran tests, and 5 more");
  assert.equal(inLocale("zh-CN", () => A.summarizeActions(more)), "已读取 4 个文件，编辑 2 个文件，运行测试，另有 5 步");
  assert.equal(inLocale("zh-TW", () => A.summarizeActions(more)), "已讀取 4 個檔案，編輯 2 個檔案，執行測試，另有 5 個步驟");
  // One is written with its number.
  assert.equal(inLocale("zh-CN", () => A.summarizeActions([act("Read a.ts", { category: "read" })])), "已读取 1 个文件");
});

test("thoughts, plumbing and a script's further steps are said too", () => {
  const plumbing = act("Looked up tools", { visibility: "internal" });
  assert.equal(inLocale("zh-CN", () => A.summarizeWork([{ kind: "thought", text: "x" }]).line), "已思考");
  assert.equal(inLocale("zh-CN", () => A.summarizeWork([plumbing, plumbing]).line), "2 个内部步骤");
  assert.equal(inLocale("zh-TW", () => A.summarizeTraceSteps([{ kind: "call", visibility: "internal" }])), "1 個內部步驟");
  assert.equal(inLocale("zh-TW", () => A.summarizeTraceSteps([{ kind: "thinking" }])), "已思考");
  assert.equal(inLocale("zh-CN", () => A.saidLabel({ text: "+7 more steps", category: "other", more: 7 })), "另有 7 步");
  assert.equal(inLocale("zh-CN", () => A.summarizeWork([{ kind: "action", text: "+7 more steps", category: "other", more: 7 }]).line), "另有 7 步");
});

/** Every pair of a running and a done line the node writes with nothing of its own in it, and every done line beside them. */
const NODE_LINES = (() => {
  const label = rust("node/src/action_label.rs");
  const engine = rust("node/src/engine.rs");
  const cua = rust("node/src/cua/actions.rs");
  const cut = (src, from, to) => src.slice(src.indexOf(from), src.indexOf(to, src.indexOf(from)));
  const pairs = (src) => [...src.matchAll(/"([A-Z][^"{}]*ing\b[^"{}]*)"(?:\.to_owned\(\))?,\s*"([A-Z][^"{}]*)"/g)].map((m) => [m[1], m[2]]);
  return {
    pairs: [...pairs(label.slice(0, label.indexOf("mod tests {"))), ...pairs(cut(engine, "pub fn own_tool_action", "\n}\n"))],
    messages: [
      ...pairs([...label.slice(0, label.indexOf("mod tests {")).matchAll(/said\("[^"]*", "[^"]*", C::Message\)/g)].map((m) => m[0]).join("\n")),
      ...["fn mail(", "fn imessage(", "fn whatsapp("].flatMap((from) => pairs(cut(label, from, "\n}\n"))),
    ].map(([, done]) => done),
    unsent: [...cut(label, "const OUTWARD:", "\n];").matchAll(/"([A-Z][^"]*)"/g)].map((m) => m[1]),
    screen: [...cut(cua, "pub fn summary(", "/// Whether a `computer` call lets go").matchAll(/"([A-Z][a-z][^"{}]*)"/g)].map((m) => m[1]),
  };
})();
/** The start of a line that always goes on with something of its own: said with it, in the test after this one. */
const LEADS = new Set(
  ("Called|Checked|Commented on|Compared|Copied|Created|Deleted|Edited|Fetched|Listed|Moved|Opened|Pinged|Posted to|Powered off|Powered on|Purged|Read|Read wiki|Replied on board|Rolled back|Ran|Searched|" +
    "Searched Memory for|Searched board for|Searched threads for|Searched wiki for|Sent|Shut down|Signed in to|Signed out of|Updated|Updated wiki|Verified wiki|Watched|Wrote").split("|"),
);

test("every whole line the node writes is said in every language, in both tenses", () => {
  assert.ok(NODE_LINES.pairs.length > 300 && NODE_LINES.screen.length > 20, `${NODE_LINES.pairs.length}, ${NODE_LINES.screen.length} read`);
  assert.equal(NODE_LINES.unsent.length, 12, "what a channel's tools are said as where nothing went out");
  const missing = new Set();
  for (const l of LOCALES) inLocale(l, () => {
    for (const [active, done] of NODE_LINES.pairs) {
      if (LEADS.has(done)) continue;
      assert.equal(A.settleProgressiveLabel(active), done, "its running words settle to its done ones, which is what it is found by");
      const [live, past] = [A.saidLabel(act(active, { category: "other" })), A.saidLabel(act(done, { category: "other" }))];
      if (!/^正在.*…$/.test(live) || !/^已/.test(past) || !HAN.test(past)) missing.add(done);
    }
    // A message that did not go out is never said sent, as its tool's own words would say it (`已发送消息`).
    for (const done of NODE_LINES.unsent) if (!/^已(?:起草|尝试|跳过|草擬|嘗試|略過)/.test(A.saidLabel(act(done, { category: "message", toolId: "channel_send" })))) missing.add(done);
    for (const done of NODE_LINES.screen) if (!/^已/.test(A.saidLabel(act(done, { category: "browser" })))) missing.add(done);
  });
  assert.deepEqual([...missing], []);
});

test("a run's line counts none of the node's words for a message that did not go out as one sent", () => {
  for (const done of NODE_LINES.unsent) {
    const one = [act(done, { category: "message", toolId: "channel_send" })];
    assert.match(A.summarizeActions(one), /^(?:Drafted a message for approval|Tried to send a message|Did not send a message)$/, done);
    for (const l of LOCALES) assert.match(inLocale(l, () => A.summarizeActions(one)), /^已(?:起草|尝试|跳过|草擬|嘗試|略過)/, `${l} ${done}`);
  }
  const run = [act("Read a.ts", { category: "read" }), act("Drafted a message for approval", { category: "message" }), act("Sent a message", { category: "message" })];
  assert.equal(inLocale("zh-CN", () => A.summarizeActions(run)), "已读取 1 个文件，起草 1 条待批准的消息，发送 1 条消息");
  assert.equal(inLocale("zh-TW", () => A.summarizeActions(run)), "已讀取 1 個檔案，草擬 1 則待核准的訊息，傳送 1 則訊息");
});

test("of the node's own words about messages, a run's line counts as sent only those that say one went out", () => {
  const sent = NODE_LINES.messages.filter((done) => A.summarizeActions([act(done, { category: "message", toolId: "exec" })]) === "Sent a message");
  assert.deepEqual([...new Set(sent)].sort(), [
    "Messaged the assistant",
    "Reacted to a WhatsApp message",
    "Reacted to a message",
    "Reacted to an iMessage",
    "Sent a WhatsApp message",
    "Sent a card",
    "Sent a message",
    "Sent an email",
    "Sent an iMessage",
  ]);
  for (const done of ["Drafted an email", "Raised Inbox ask", "Checked email", "Made a card"]) assert.ok(NODE_LINES.messages.includes(done), `the node says ${done}`);
  const run = [act("Drafted an email", { category: "message" }), act("Raised Inbox ask", { category: "message" })];
  assert.equal(inLocale("zh-CN", () => A.summarizeActions(run)), "已起草 1 封邮件，提出 1 个收件箱请求");
  assert.equal(inLocale("zh-TW", () => A.summarizeActions(run)), "已草擬 1 封郵件，提出 1 項收件匣請求");
});

test("a line with something of its own in it keeps it, in the words round it", () => {
  for (const [text, cn, tw, more] of [
    ["Read blocks.ts", "已读取 blocks.ts", "已讀取 blocks.ts", { category: "read", toolId: "read_file" }],
    ["Reading blocks.ts", "正在读取 blocks.ts…", "正在讀取 blocks.ts…", { category: "read", toolId: "read_file" }],
    ["Read My notes.md", "已读取 My notes.md", "已讀取 My notes.md", { category: "read", toolId: "files_read_from_node" }],
    ["Edited 3 files", "已编辑 3 个文件", "已編輯 3 個檔案", { category: "edit", toolId: "apply_patch" }],
    ["Searched for 发布检查", "已搜索“发布检查”", "已搜尋「发布检查」", { category: "search" }],
    ["Searching the web for solid signals", "正在网上搜索“solid signals”…", "正在網路上搜尋「solid signals」…", { category: "web", toolId: "web_search" }],
    ["Fetched docs.rs", "已查看 docs.rs", "已查看 docs.rs", { category: "web" }],
    ["Read #waves/active", "已查看留言板频道 #waves/active", "已查看留言板頻道 #waves/active", { category: "board", toolId: "board_read" }],
    ["Posted to #handoffs", "已在留言板频道 #handoffs 发帖", "已在留言板頻道 #handoffs 發表貼文", { category: "board", toolId: "board_post" }],
    ["Replied on board #83436", "已回复留言板帖子 #83436", "已回覆留言板貼文 #83436", { category: "board", toolId: "board_reply" }],
    ["Read wiki rules", "已查阅知识库文档 rules", "已查閱知識庫文件 rules", { category: "wiki", toolId: "wiki_read" }],
    ["Flagged wiki rules as stale", "已将知识库文档 rules 标为过时", "已將知識庫文件 rules 標為過時", { category: "wiki" }],
    ['Filed task "Fix the dock"', "已新建任务“Fix the dock”", "已新增任務「Fix the dock」", { category: "task", toolId: "item_file" }],
    ['Started "Release" from a playbook', "已按操作手册开始“Release”", "已依操作手冊開始「Release」", { category: "task", toolId: "playbook_file" }],
    ["Checked tasks", "已查看任务", "已查看任務", { category: "search", toolId: "record_rows" }],
    ["Ran pill-hub tests", "已运行 pill-hub 测试", "已執行 pill-hub 測試", { category: "run", toolId: "exec" }],
    ["Running Rust tests in sandbox", "正在沙箱中运行 Rust 测试…", "正在沙箱中執行 Rust 測試…", { category: "run", toolId: "job_start" }],
    ['Clicked "Log in" in Safari', "已在 Safari 中点按“Log in”", "已在 Safari 中點按「Log in」", { category: "browser", toolId: "mcp:pill_cua:click" }],
    ["Typed 12 characters in Notes", "已在 Notes 中输入 12 个字符", "已在 Notes 中輸入 12 個字元", { category: "browser" }],
    ["Used Linear: list issues", "已使用 Linear：list issues", "已使用 Linear：list issues", { category: "integration", toolId: "mcp:linear:list_issues" }],
    ["Listed DNS records on Cloudflare", "已在 Cloudflare 上查看 DNS records", "已在 Cloudflare 上查看 DNS records", { category: "integration" }],
    ["Read help on GitHub", "已查阅 GitHub 的帮助", "已查閱 GitHub 的說明", { category: "integration", toolId: "integration_exec" }],
    ["Commented on issue on GitHub", "已在 GitHub 上评论 issue", "已在 GitHub 上留言於 issue", { category: "integration", toolId: "exec" }],
    ["Searched for ActionCategory", "已搜索“ActionCategory”", "已搜尋「ActionCategory」", { category: "search", toolId: "exec" }],
    ["Moved notes.md", "已移动 notes.md", "已移動 notes.md", { category: "edit", toolId: "files_move_on_node" }],
    ["Sent app.zip", "已发送 app.zip", "已傳送 app.zip", { category: "edit", toolId: "files_send_to_node" }],
    ["Sending app.zip", "正在发送 app.zip…", "正在傳送 app.zip…", { category: "edit", toolId: "files_send_to_node" }],
    ["Sent My notes.md", "已发送 My notes.md", "已傳送 My notes.md", { category: "edit", toolId: "files_send_to_node" }],
    ["Sent file", "已发送文件", "已傳送檔案", { category: "edit", toolId: "files_send_to_node" }],
    ["Sending file", "正在发送文件…", "正在傳送檔案…", { category: "edit", toolId: "files_send_to_node" }],
    ["Pressed Enter", "已按下 Enter", "已按下 Enter", { category: "browser", toolId: "mcp:pill_cua:press_key" }],
    ["Used frob widgets", "已使用 frob widgets", "已使用 frob widgets", { category: "other", toolId: "frob_widgets" }],
    ["Read 4 files and ran 3 commands", "已读取 4 个文件，运行 3 条命令", "已讀取 4 個檔案，執行 3 個指令", { category: "read" }],
    ["Agent: Map the module", "子智能体：Map the module", "子代理：Map the module", { category: "agent" }],
  ]) {
    const item = act(text, more);
    assert.equal(A.saidLabel(item), text, "in English, as it is kept");
    assert.equal(inLocale("zh-CN", () => A.saidLabel(item)), cn);
    assert.equal(inLocale("zh-TW", () => A.saidLabel(item)), tw);
  }
});

test("the agent's own words are shown as it wrote them, never half in each language", () => {
  for (const text of ["Checked whether the hub answers", "Ran the migration for the new table", "Created a fresh fixture in the tests", "核对发布说明", "Listed the zones we own on Cloudflare"])
    for (const category of ["run", "integration", "browser"]) for (const l of LOCALES) assert.equal(inLocale(l, () => A.saidLabel(act(text, { category, toolId: "exec" }))), text);
});

test("a tool whose line may be the agent's own: exact phrases, counts and one-word names alone are said", () => {
  const written = [
    "Searched for usages of bodyLang in the client",
    "Used the new helper to rename every file",
    "Created folder structure for the review and copied sources",
    "Moved on",
    "Sent the report",
    "Sent back",
    "Searched for noisy alerts",
    "Pressed on",
    "Checked out",
    "Ran all tests",
    "Read everything",
    "Started thread cleanup",
    "Read 4 files and moved on",
    "Researched other options",
    "Merged both pull requests on GitHub",
    "Checked who is logged in on Cloudflare",
  ];
  for (const toolId of ["exec", "Monitor", "integration_exec", "unknown", "frob_widgets", undefined])
    for (const category of ["run", "task", "other", "integration", "browser"])
      for (const l of LOCALES) for (const text of written) assert.equal(inLocale(l, () => A.saidLabel(act(text, { category, toolId }))), text, `${toolId} ${category}`);
  const cn = (text, more) => inLocale("zh-CN", () => A.saidLabel(act(text, { category: "run", toolId: "exec", ...more })));
  assert.equal(cn("Ran node tests"), "已运行 Node 测试");
  assert.equal(cn("Read 12 files"), "已读取 12 个文件");
  assert.equal(cn("Read blocks.ts"), "已读取 blocks.ts");
  assert.equal(cn("Used Hetzner Cloud", { category: "integration" }), "已使用 Hetzner Cloud");
  // The node writes every line of these itself, so what they name may be of any length.
  assert.equal(cn("Searched for usages of bodyLang in the client", { category: "search", toolId: "search" }), "已搜索“usages of bodyLang in the client”");
});

/** The node's table of what a command line does on an integration: each verb in both tenses, as `cli_verb` puts them. */
const CLI = (() => {
  const src = rust("node/src/action_label.rs");
  const list = (name) => [...src.match(new RegExp(`const ${name}: &\\[&str\\] = &\\[([\\s\\S]*?)\\];`))[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  const irregular = new Map([...src.match(/const IRREGULAR: [^=]+= &\[([\s\S]*?)\n\];/)[1].matchAll(/\("(\w+)", "(\w+)"\)/g)].map((m) => [m[1], m[2]]));
  const twice = list("DOUBLES");
  const vowel = (c) => "aeiou".includes(c);
  const doubles = (b) => twice.includes(b) || (b.length > 2 && !vowel(b.at(-1)) && !"wxy".includes(b.at(-1)) && vowel(b.at(-2)) && !vowel(b.at(-3)) && b.match(/[aeiou]+/g).length === 1);
  const active = (b) => (b.endsWith("ie") ? `${b.slice(0, -2)}ying` : b.length > 2 && /[^eyo]e$/.test(b) ? `${b.slice(0, -1)}ing` : doubles(b) ? `${b}${b.at(-1)}ing` : `${b}ing`);
  const past = (b) => irregular.get(b) ?? (b.endsWith("e") ? `${b}d` : /[^aeiou]y$/.test(b) ? `${b.slice(0, -1)}ied` : doubles(b) ? `${b}${b.at(-1)}ed` : `${b}ed`);
  const capital = (w) => w[0].toUpperCase() + w.slice(1);
  const arms = src.slice(src.indexOf("fn cli_verb("), src.indexOf("_ if CLI_VERBS.contains", src.indexOf("fn cli_verb(")));
  return {
    own: list("CLI_VERBS").map((b) => [capital(active(b)), capital(past(b))]),
    arms: [...arms.matchAll(/=> \("([^"]+)", "([^"]+)"\)/g)].map((m) => [m[1], m[2]]),
  };
})();

test("every line the node makes of an integration's command is said, whatever its verb", () => {
  assert.ok(CLI.own.length >= 89 && CLI.arms.length >= 19, `${CLI.own.length}, ${CLI.arms.length} read`);
  assert.deepEqual(CLI.own.filter(([, done]) => ["Merged", "Synced", "Stopped", "Retried", "Rebuilt", "Tagged"].includes(done)).map(([active]) => active).sort(), ["Merging", "Rebuilding", "Retrying", "Stopping", "Syncing", "Tagging"]);
  const phrases = new Map([["Using GitHub", "Used GitHub"], ["Using Hetzner Cloud", "Used Hetzner Cloud"], ["Calling API on GitHub", "Called API on GitHub"], ["Reading help on GitHub", "Read help on GitHub"], ["Pinging GitHub", "Pinged GitHub"], ["Running a command on GitHub", "Ran a command on GitHub"]]);
  for (const [active, done] of [...CLI.own, ...CLI.arms]) {
    // `Subcommand::phrase` with no kind of thing, then with one, with several words of them, and on names of two and of small letters.
    if (/^Sign/.test(done)) {
      phrases.set(`${active} GitHub`, `${done} GitHub`);
      continue;
    }
    const bare = done === "Read" ? " from GitHub" : ["Checked", "Searched", "Commented on"].includes(done) ? " GitHub" : " on GitHub";
    for (const rest of [bare, " pull requests on GitHub", " status on GitHub", " DB snapshot access logs on Hetzner Cloud", " alerts on incident.io"]) phrases.set(`${active}${rest}`, `${done}${rest}`);
  }
  const english = new Set();
  for (const l of LOCALES) inLocale(l, () => {
    for (const [active, done] of phrases) for (const toolId of ["integration_exec", "exec"]) {
      const line = (text) => A.saidLabel(act(text, { category: "integration", toolId }));
      if (!/^正在.*\p{Script=Han}.*…$/u.test(line(active))) english.add(active);
      if (!/^已.*\p{Script=Han}/u.test(line(done))) english.add(done);
    }
  });
  assert.deepEqual([...english], []);
  const cn = (text) => inLocale("zh-CN", () => A.saidLabel(act(text, { category: "integration", toolId: "integration_exec" })));
  assert.equal(cn("Merged pull requests on GitHub"), "已在 GitHub 上合并 pull requests");
  assert.equal(cn("Restarting servers on Hetzner"), "正在 Hetzner 上重启 servers…");
  assert.equal(cn("Read from Notion"), "已在 Notion 上读取");
  assert.equal(cn("Searched GitHub"), "已在 GitHub 上搜索");
  assert.equal(cn("Using Cloudflare"), "正在使用 Cloudflare…");
  for (const l of LOCALES) assert.deepEqual(Object.keys(EN).filter((k) => k.startsWith("cli.")).filter((k) => ![...CLI.own, ...CLI.arms].some(([, done]) => `cli.${W.keyOf(done)}` === k)), [], `${l}: a verb the node has not`);
});

test("a line of many ands is read in a time that grows with its length", () => {
  const long = Array.from({ length: 400 }, (_, i) => `Read ${i} files`).join(" and ");
  let asked = 0;
  inLocale("zh-CN", () => {
    // Each cut tried once: the halves are settled at most once a cut, never again inside one another.
    W.phraseSaid(long, { toolId: "exec", settle: (label) => (asked++, label) });
    assert.equal(A.saidLabel(act("Read a.ts and b.ts and c.ts and moved on", { toolId: "exec", category: "run" })), "Read a.ts and b.ts and c.ts and moved on");
  });
  assert.ok(asked <= 400, `${asked} halves read for 399 ands`);
});

test("a line from before the node named its tools is cleaned, then said", () => {
  assert.equal(inLocale("zh-CN", () => A.saidLabel(act("mcp__pill__board_tasks"))), "Board tasks", "a name alone says no tense: it stays as cleaned");
  assert.equal(inLocale("zh-CN", () => A.saidStep("Reading blocks.ts", "running")), "正在读取 blocks.ts…");
  assert.equal(A.saidStep("Reading blocks.ts", "running"), "Reading blocks.ts");
  assert.equal(inLocale("zh-CN", () => A.saidStep(null)), "");
});

test("what a line is read for reads the English alone, whatever the app speaks", () => {
  const items = [act("Read 6 files", { category: "read", toolId: "read_file" }), act("Ran node tests", { category: "run", toolId: "exec" })];
  const kept = structuredClone(items);
  for (const l of LOCALES) inLocale(l, () => {
    A.summarizeWork(items);
    items.forEach(A.saidLabel);
    assert.ok(A.isTestRun("Ran node tests") && !A.isTestRun(A.saidLabel(items[1])), "a Chinese line says nothing to it");
    const one = act("Read blocks.ts", { category: "read", toolId: "read_file" });
    assert.deepEqual(F.fileActionParts({ ...one, text: A.shownLabel(one) }), { verb: "Read", file: "blocks.ts", kind: "read" });
    assert.equal(A.effectiveCategory({ text: "Read blocks.ts" }), "read");
  });
  assert.deepEqual(items, kept, "and the transcript is as it was");
  // No caller hands a said line back to what reads one.
  const readers = "isTestRun|filesSaid|fileActionParts|effectiveCategory|inferLegacyCategory|settleProgressiveLabel|sameSaying|isBoilerplate|summarizeActions|givenOf";
  const handed = new RegExp(`\\b(?:${readers})\\((?:[^()]|\\([^()]*\\))*\\b(?:saidLabel|saidStep|saidVerb|saidJob)\\(`);
  assert.match("fileActionParts({ ...item, text: saidLabel(item) })", handed, "it would be seen");
  for (const f of ["thread/Thread.tsx", "thread/blocks.ts", "thread/SubagentCard.tsx", "thread/actionLanguage.ts"]) {
    const found = handed.exec(readFileSync(join(APP, "src", f), "utf8"));
    assert.equal(found?.[0], undefined, f);
  }
});

test("a file's line keeps its chip, its verb said round it", () => {
  assert.deepEqual(A.saidVerb("Read"), { verb: "Read", after: "" });
  assert.deepEqual(inLocale("zh-CN", () => A.saidVerb("Read")), { verb: "已读取", after: "" });
  assert.deepEqual(inLocale("zh-TW", () => A.saidVerb("Editing")), { verb: "正在編輯", after: "" });
  // Every verb `fileActionParts` splits a line at.
  const src = readFileSync(join(APP, "src/thread/actionFile.ts"), "utf8");
  const verbs = [...src.matchAll(/^const (?:READ|EDIT)_VERB = \/\^\(([^)]+)\)\$\/;$/gm)].flatMap((m) => m[1].split("|"));
  assert.ok(verbs.length > 16, verbs.join());
  for (const l of LOCALES) for (const verb of verbs) assert.match(inLocale(l, () => A.saidVerb(verb)).verb, verb.endsWith("ing") ? /^正在/ : /^已/, `${l} ${verb}`);
});

test("a background command's title is said where it says what a command does", () => {
  const src = readFileSync(join(APP, "src/thread/actionLanguage.ts"), "utf8");
  const body = src.slice(src.indexOf("function namedCommand("), src.indexOf("// ── An action's input"));
  const titles = [...new Set([...body.matchAll(/"([A-Z][A-Za-z-]+(?: [A-Za-z-]+)+)"/g)].map((m) => m[1]))];
  assert.ok(titles.length > 30, titles.join());
  for (const l of LOCALES) inLocale(l, () => {
    for (const title of [...titles, "Wait"]) assert.match(A.saidJob(title), HAN, `${l} ${title}`);
  });
  assert.equal(inLocale("zh-CN", () => A.saidJob(A.namedJobTitle("cargo test -p pill-hub"))), "运行 pill-hub 的 Rust 测试");
  assert.equal(inLocale("zh-TW", () => A.saidJob(A.namedJobTitle("cargo build -p pill-hub"))), "建置 pill-hub");
  assert.equal(A.saidJob("Run Rust tests for pill-hub"), "Run Rust tests for pill-hub");
  assert.equal(inLocale("zh-CN", () => A.saidJob("./custom.sh --fast")), "./custom.sh --fast", "a command is itself");
});

test("a switch says the same transcript again in the new language, and back", () => {
  const items = [act("Read 4 files", { category: "read" }), act("Posted to the board", { category: "board", toolId: "board_post" })];
  const said = () => [A.summarizeWork(items).line, ...items.map((i) => A.saidLabel(i))];
  const english = said();
  const cn = inLocale("zh-CN", said);
  assert.deepEqual(inLocale("zh-TW", said), ["已讀取 4 個檔案，更新留言板 1 次", "已讀取 4 個檔案", "已在留言板發表貼文"]);
  assert.deepEqual(cn, ["已读取 4 个文件，更新留言板 1 次", "已读取 4 个文件", "已在留言板发帖"]);
  assert.deepEqual(said(), english);
  assert.deepEqual(english, ["Read 4 files, updated the board", "Read 4 files", "Posted to the board"]);
});

test("no page in English loads any of it: nothing in the app imports the English action words", () => {
  const index = readFileSync(join(APP, "src/thread/actionWords.ts"), "utf8");
  assert.doesNotMatch(index, /^import "[^"]*catalogs\/en/m);
  assert.doesNotMatch(index, /from "[^"]*i18n\/t"/);
});

test("each word a thread's head says has its own in every language", async () => {
  const src = readFileSync(join(APP, "src/thread/blocks.ts"), "utf8");
  const said = [...src.slice(src.indexOf("export function headWord("), src.indexOf("\n}\n", src.indexOf("export function headWord("))).matchAll(/(?:return|\?|:) "([A-Z][^"]+)"/g)].map((m) => m[1]);
  assert.ok(said.length >= 12 && said.includes("Waiting for a model"), said.join());
  const table = src.slice(src.indexOf("const HEAD_SAYS = {"), src.indexOf("\n}", src.indexOf("const HEAD_SAYS = {")));
  assert.deepEqual([...new Set(said)].filter((w) => !table.includes(`"${w}": "thread`) && !table.includes(`  ${w}: "thread`)), []);
});
