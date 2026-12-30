// Words a screen put together from another package's, or from a constant, and so said in English whatever the app speaks
// (Wave I8A): the vault's, as `@pill/sync` says them (`settings/syncSaid.ts`); a picked model's state; a device's way to
// its hub; a picture not taken; facts and sentences joined with English marks.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { SRC, load } from "./appearance-lib.mjs";
import { inLocale } from "./i18n-switch.mjs";
import { load as bundled } from "./ts.mjs";

const ZH = Object.fromEntries(await Promise.all(["zh-CN", "zh-TW"].map(async (l) => [l, (await load(`i18n/catalogs/${l}/index.ts`)).words])));
const V = await load("../../sync/src/vault.ts");
const HAN = /\p{Script=Han}/u;

/** Every string of `@pill/sync`'s vault that is drawn, from its own tables. */
function drawnBySync() {
  const out = new Set();
  for (const table of [V.ACCESS_WORDS, V.KIND_NAMES, V.HEALTH_WORDS, V.SYNC_STATE_WORDS, V.SYNC_ERROR_WORDS, V.PROBE_WORDS]) for (const w of Object.values(table)) if (w) out.add(w);
  out.add(V.SYNC_UNREAD_WORDS);
  for (const f of Object.values(V.SCOPE_FIELDS)) for (const w of [f.name, f.hint]) if (w !== "Work/Cloud") out.add(w);
  for (const fields of Object.values(V.CREDENTIAL_FIELDS)) for (const f of fields) for (const w of [f.label, f.hint]) if (w) out.add(w);
  for (const p of Object.values(V.PROVIDER_INFO)) if (p.twoWay) out.add(p.twoWay);
  for (const w of ["Never", "On hold", "Soon", "When online", "Manual", "Daily", "Every 6h", "Pull only", "Two-way", "Deletes only", "Sync error", "Only syncs in the cloud", "Only syncs on a Mac", "Only syncs on a machine", "Self-hosted", "Cloud 24/7", "Name", "Issuer", "Username", "Card", "Account", "Websites", "Fields"]) out.add(w);
  return [...out];
}

test("every word the vault's package draws has one in each Chinese, and is as it was in English", async () => {
  const S = await load("settings/syncSaid.ts");
  const words = drawnBySync();
  assert.ok(words.length > 90, `${words.length} read`);
  for (const w of words) assert.equal(S.syncSaid(w), w, "in English, as that package wrote it");
  assert.deepEqual(words.filter((w) => !Object.hasOwn(S.SYNC_SAYS, w)), [], "each by its English in SYNC_SAYS");
  const said = Object.entries(S.SYNC_SAYS);
  for (const l of ["zh-CN", "zh-TW"]) {
    const own = (key) => ZH[l][key.slice(0, key.indexOf("."))][key.slice(key.indexOf(".") + 1)];
    assert.deepEqual(said.filter(([, key]) => !HAN.test(own(key) ?? "") ), [], l);
  }
  // Those that hold a value of their own: seen for what they are, and never a name a person gave.
  await inLocale("zh-CN", () => {
    const seen = (w) => S.syncSaid(w) !== w;
    for (const w of ["Only 2", "Never 1", "Behind 5h", "In 40m", "3 conflicts", "1 change not sent", "1 login can't be read", "3 logins can't be read", "12m ago", "2d ago", "Just now", "now", "Ready on Studio Mac", "Not a domain: x y", "Check ftp://x"]) assert.ok(seen(w), w);
    for (const w of ["Never mind", "Only this one", "Visa 4242", "sam@example.com", "GitHub", "Behind the wall", "Ready player"]) assert.ok(!seen(w), w);
    assert.equal(S.syncSaid("12m ago"), "12 分钟前");
    assert.equal(S.syncSaid("2d ago"), "2 天前");
    assert.deepEqual(words.filter((w) => !HAN.test(S.syncSaid(w))), [], "drawn in Chinese");
    assert.equal(S.syncedSaid("12 pulled, 3 removed"), "已拉取 12 个，已移除 3 个");
    // A source's website filter, as the package says it.
    const filter = V.websiteFilterWords({ vaults: [], allow_domains: ["a.example", "b.example"], deny_domains: ["c.example"] });
    assert.equal(filter, "Only 2, Never 1");
    assert.equal(S.syncedSaid(filter), "仅 2 个，排除 1 个");
  });
  assert.equal(S.syncedSaid("12 pulled, 3 removed"), "12 pulled, 3 removed");
});

test("the vault's screens draw none of those words but through `syncSaid`", () => {
  const files = ["VaultAccess.tsx", "VaultAuthor.tsx", "VaultConflictSheet.tsx", "VaultEntry.tsx", "VaultList.tsx", "VaultSources.tsx", "VaultSourceWizard.tsx", "vaultItem.tsx", "vaultParts.tsx"];
  const bare = [];
  for (const f of files) {
    const text = readFileSync(join(SRC, "settings", f), "utf8").replace(/^import .*$/gm, "").replace(/import \{[^}]*\} from "[^"]+";/g, "");
    // Each that is drawn: one asked only whether it says anything (`!!websiteFilterWords(…)`) is not.
    for (const m of text.matchAll(/(?<!syncSaid\()(?<!syncedSaid\()\b(ACCESS_WORDS|KIND_NAMES|SYNC_STATE_WORDS)\[|(?<!syncSaid\()\bACCESS_WORDS\.\w+|(?<!syncSaid\()(?<!syncedSaid\()(?<!!!)\b(lastSyncWords|nextSyncWords|loginDirection|sourceErrorWords|readyWords|syncedWords|websiteFilterWords)\(/g)) {
      const line = text.slice(text.lastIndexOf("\n", m.index) + 1, text.indexOf("\n", m.index));
      if (!/sync(?:ed)?Said\((?:[^()]|\([^()]*\))*$/.test(text.slice(text.lastIndexOf("\n", m.index) + 1, m.index)) && !/syncSaid\(/.test(line) && !/words: `|\/\^Ready\/|hasOwn/.test(line)) bare.push(`${f}: ${line.trim().slice(0, 120)}`);
    }
  }
  assert.deepEqual(bare, []);
});

test("a row's state in the model picker is told by its English and drawn in the app's words", async () => {
  const P = await load("kit/modelPick.ts");
  for (const s of ["Down", "Limited", "Sign in again"]) assert.equal(P.stateSaid(s), s);
  assert.equal(P.stateSaid("constructor"), "constructor");
  assert.ok(P.stateIsFault("Down") && !P.stateIsFault("Limited"));
  const drawn = readFileSync(join(SRC, "kit/ModelPicker.tsx"), "utf8");
  assert.ok(!/>\{r\.state\}/.test(drawn), "never the English one as it is");
  await inLocale("zh-CN", () => assert.deepEqual(["Down", "Limited", "Sign in again"].map(P.stateSaid), ["不可用", "受限", "重新登录"]));
});

test("a speed the hub writes with a space is the picker's own word for it", async () => {
  const F = await load("asks/proposalFacts.ts");
  assert.equal(F.speedSays("Ultra Fast"), "Ultra Fast");
  assert.equal(F.speedSays("Fast"), "Fast");
  assert.equal(F.speedSays("Standard"), "Standard");
  await inLocale("zh-CN", () => assert.ok(["Ultra Fast", "Fast", "Standard"].every((w) => HAN.test(F.speedSays(w)))));
  assert.match(readFileSync(join(SRC, "asks/ProposalCard.tsx"), "utf8"), /key === "speed" \? speedSays\(value\)/);
});

test("counts of models are grouped as the language writes a number", async () => {
  const { t } = await load("i18n/t.ts");
  await load("i18n/catalogs/en/onboarding.ts");
  assert.deepEqual([t("onboarding.api.model", { n: 1 }), t("onboarding.api.models", { n: 1204 })], ["1 model", "1,204 models"]);
  assert.match(readFileSync(join(SRC, "onboarding/providers.ts"), "utf8"), /t\("onboarding\.api\.models", \{ n \}\)/, "a number, never its text");
  assert.match(readFileSync(join(SRC, "onboarding/ApiSources.tsx"), "utf8"), /t\("onboarding\.api\.countOn", \{ n: count\(\) \}\)/);
});

test("facts, sentences and brackets stand as each language writes them", async () => {
  const J = await load("i18n/join.ts");
  assert.deepEqual([J.bracketed("Weekly", "Opus"), J.factGap(), J.noteAfter("Off", ""), J.labelled("", "why")], ["Weekly (Opus)", ", ", "Off. ", ": why"]);
  await inLocale("zh-TW", () => {
    assert.deepEqual([J.bracketed("每週", "Opus"), J.factGap(), J.noteAfter("關", ""), J.labelled("", "why")], ["每週（Opus）", "，", "關。", "：why"]);
  });
});

test("a picture not taken, and a device's way to its hub, are said in words of the catalog", async () => {
  const H = await bundled("hubConfig", { "@pill/sync": 'import { directRoute, isE2eKey, isHubKey, kindOfFeed, rankOf, relayRoute, wayOf } from "../../sync/src/routes";' });
  assert.deepEqual({ ...H.KIND_NAME }, { local: "This computer", lan: "Local network", tailscale: "Tailscale", custom: "Your address", relay: "pill.link" });
  for (const l of ["zh-CN", "zh-TW"]) for (const k of ["way.local", "way.lan", "way.custom"]) assert.match(ZH[l].shell[k], HAN);
  for (const [f, call] of [["shell/IconPicker.tsx", /refuse\(pictureWhy\(/], ["views/IconChoice.tsx", /pictureWhy\(e\.message\)/], ["assistant/AssistantAvatar.tsx", /pictureWhy\(e\.message\)/]]) assert.match(readFileSync(join(SRC, f), "utf8"), call, f);
});

test("a field its owner named is as they wrote it where a restore takes it away, though Pill has that word too", async () => {
  const S = await load("settings/syncSaid.ts");
  const was = { kind: "custom", label: null, meta: {} };
  const now = { kind: "custom", label: "Router", meta: { field_keys: ["Password", "Name"] } };
  assert.deepEqual(V.versionRemoves(was, now), ["Name", "Password", "Name"]);
  await inLocale("zh-CN", () => assert.deepEqual(V.versionRemoves(was, now, S.syncSaid), ["名称", "Password", "Name"]));
  assert.match(readFileSync(join(SRC, "settings/VaultAuthor.tsx"), "utf8"), /versionRemoves\(at\(\), props\.entry, syncSaid\)/);
});

test("where a run goes is said alike in the composer, Settings and a role: its group, a machine's Isolated VM, one no longer there", async () => {
  const T = await load("thread/targetSaid.ts");
  const said = () => ["Sandbox providers", "Isolated VMs on machines", "Machines (direct)"].map(T.groupSaid).concat(["Studio, Isolated VM", "No longer available", "Home Sandbox → boat.dev"].map(T.targetSaid));
  assert.deepEqual(said(), ["Sandbox providers", "Isolated VMs on machines", "Machines (direct)", "Studio, Isolated VM", "No longer available", "Home Sandbox → boat.dev"]);
  await inLocale("zh-TW", () => assert.deepEqual(said(), ["沙箱供應商", "機器上的隔離 VM", "機器（直接執行）", "Studio，隔離 VM", "已無法使用", "Home Sandbox → boat.dev"]));
  // Every screen that draws one says it through these.
  const src = (f) => readFileSync(join(SRC, f), "utf8");
  const picker = src("settings/PlaceTargetPicker.tsx");
  for (const call of ["groupSaid(g.name)", "targetSaid(t.label)", "targetSaid(unlisted()!)", "reasonSaid(chosen()!.reason!)", "targetSaid(at)"]) assert.ok(picker.includes(call), call);
  assert.match(src("settings/IsolatedVms.tsx"), /targetSaid\(named\);\s*return targetSaid\(unlistedTarget\(/);
  assert.match(src("roles/where.ts"), /at: targetSaid\(compactTarget\(label\)\)/);
  assert.match(src("thread/Picker.tsx"), /import \{ groupSaid, targetSaid \} from "\.\/targetSaid"/);
});

test("why a target takes no run now: each reason the hub gives, by its words in the hub's own source", async () => {
  const R = await load("settings/targetReason.ts");
  const SAYS = {
    "the hub is paused": "中枢已暂停",
    "Studio is offline": "Studio 已离线",
    "Studio is paused": "Studio 已暂停",
    "Studio is off": "Studio 已关闭",
    "no Lab sandbox is connected yet": "尚未连接 Lab 沙箱",
    "no Lab sandbox is connected for threads yet; jobs run in one made on demand": "尚无可运行会话的 Lab 沙箱，作业会按需新建沙箱运行",
    "none of its sandbox providers runs threads": "其沙箱提供商都不能运行会话",
    "Lab is paused by its operator (maintenance)": "Lab 已被运营方暂停",
    "its plugin cannot be run on the hub's machine (/opt/lab)": "无法运行其沙箱插件",
    "pill-sandbox-e2b is not installed on the hub's machine (it is not on the hub's PATH)": "中枢所在机器未安装 pill-sandbox-e2b",
    "this thread runs on Studio and stays there": "此会话固定在 Studio 上运行",
    "a thread inside an Isolated VM cannot move out or start tasks outside an Isolated VM: ask your project's Hive": "隔离 VM 中的会话不能移出",
    "Lab: its plugin cannot be run on the hub's machine (/opt/lab); Cloud: Cloud is paused by its operator (quota)": "Lab：无法运行其沙箱插件；Cloud：Cloud 已被运营方暂停",
    "E2B: pill-sandbox-e2b is not installed on the hub's machine (it is not on the hub's PATH); Lab: its plugin cannot be run on the hub's machine (/opt/lab)": "E2B：中枢所在机器未安装 pill-sandbox-e2b；Lab：无法运行其沙箱插件",
    "Lab: Lab is paused by its operator (quota; back at 5); Cloud: Cloud is paused by its operator (quota)": "Lab：Lab 已被运营方暂停；Cloud：Cloud 已被运营方暂停",
    "Lab: its plugin cannot be run on the hub's machine (/opt/lab)": "Lab：无法运行其沙箱插件",
  };
  for (const words of Object.keys(SAYS)) assert.equal(R.reasonSaid(words), words, "in English, as the hub wrote it");
  await inLocale("zh-CN", () => {
    for (const [words, said] of Object.entries(SAYS)) assert.equal(R.reasonSaid(words), said);
    assert.equal(R.reasonSaid("quota exceeded for org 12"), "quota exceeded for org 12", "a plugin's own words stand");
    for (const half of ["Lab: quota exceeded; Cloud: Cloud is paused by its operator (quota)", "Lab: its plugin cannot be run on the hub's machine (/opt/lab); Cloud: quota exceeded"]) assert.equal(R.reasonSaid(half), half, "never half in one language");
    // An operator's words that hold the same ones again: the name is the target's own, and the rest is left out whole.
    for (const nested of ["Lab is paused by its operator (create: is paused by its operator (x))", "Lab is paused by its operator (create: Cloud is paused by its operator (x))", "Lab is paused by its operator (a; b: Cloud is paused by its operator (x))"]) assert.equal(R.reasonSaid(nested), "Lab 已被运营方暂停", nested);
    assert.equal(R.reasonSaid("Lab: Lab is paused by its operator (create: Cloud is paused by its operator (x))"), "Lab：Lab 已被运营方暂停");
  });
  // Worded otherwise there, it would be English here: told by this.
  const hub = ["proto/src/targets.rs", "hub/src/targets.rs", "hub/src/sandboxes.rs"].map((f) => readFileSync(join(SRC, "../../../crates", f), "utf8")).join("\n");
  for (const words of ['"the hub is paused"', '"{} is offline"', '"{} is paused"', '"{} is off"', '"no {} sandbox is connected yet"', '"no {} sandbox is connected for threads yet; jobs run in one made on demand"', '"none of its sandbox providers runs threads"', '"{} is paused by its operator ({why})"', '"this thread runs on {name} and stays there"', '"a thread inside an Isolated VM cannot move out', `"its plugin cannot be run on the hub's machine ({})"`, `"{program} is not installed on the hub's machine (it is not on the hub's PATH)"`]) assert.ok(hub.includes(words), words);
});

test("why a machine runs no Isolated VM: each sentence of the node's, as its source has it", async () => {
  const R = await load("settings/targetReason.ts");
  const { settingsInline: en } = await load("i18n/catalogs/en/settingsInline.ts");
  const whys = Object.entries(en).filter(([k]) => k.startsWith("vmWhy.")).map(([, words]) => words);
  const node = ["driver", "darwin", "krun", "linux", "image", "mod"].map((f) => readFileSync(join(SRC, "../../../crates/node/src/vm", `${f}.rs`), "utf8")).join("\n");
  // What this build cannot do on the machine's own system, which the node's drivers pass on.
  const platform = readFileSync(join(SRC, "../../../crates/platform/src/vm.rs"), "utf8");
  assert.ok(whys.length >= 22, String(whys.length));
  for (const words of whys) assert.ok(node.includes(JSON.stringify(words)) || platform.includes(JSON.stringify(words)), words);
  const ceilings = [...platform.matchAll(/reason: Some\("([^"]+)"/g)].map((m) => m[1]);
  assert.ok(ceilings.length >= 1);
  for (const words of ceilings) assert.ok(whys.includes(words), words);
  // Every reason the node names as a constant and says when it looks is one of them.
  for (const [, words] of node.matchAll(/^pub const (?:NOT_ANSWERING|CANNOT_HERE|NO_HARDWARE|NOT_ALLOWED|NO_SHARING|NO_RUNTIME|NO_WHP|NO_CONFINEMENT|NOT_INSTALLED|OTHER_ARCH|INCOMPLETE|NO_BZIMAGE|DOWNLOADING_\w+|\w+_NOT_DOWNLOADED|NO_GUEST_HARNESS|HARNESS_NOT_SET_UP): &str = "([^"]+)";$/gm)) assert.ok(whys.includes(words), words);
  for (const words of whys) assert.equal(R.reasonSaid(words), words, "in English, as the node wrote it");
  for (const l of ["zh-CN", "zh-TW"]) await inLocale(l, () => whys.forEach((words) => assert.match(R.reasonSaid(words), HAN, words)));
  assert.match(readFileSync(join(SRC, "settings/IsolatedVms.tsx"), "utf8"), /return v\(\)\.reason \? reasonSaid\(v\(\)\.reason!\)/);
});

test("a pull request card's buttons, and the marks round what a screen says, are the app's language's", async () => {
  const src = (f) => readFileSync(join(SRC, f), "utf8");
  assert.deepEqual([...src("deliverables/pullRequest/PullRequestCard.tsx").matchAll(/<TileBox[^>]*?\blist=("[^"]*"|\{t\("[\w.]+"\)\})/g)].map((m) => m[1]), ['{t("deliverables.pr.changedFiles")}', '{t("deliverables.pr.checkRuns")}', '{t("deliverables.pr.reviewers")}']);
  for (const [f, bare] of [["files/Files.tsx", /machine\(\)\)\}\.`/], ["settings/Updates.tsx", /\(\$\{counts/], ["deliverables/pdf/PdfEditToolbar.tsx", /applyRedactions\} \(/], ["settings/VaultList.tsx", /label\}, \$\{state/], ["settings/ProjectParts.tsx", /\}, \$\{(?:m\(\)\.word|props\.value)/], ["settings/Channels.tsx", /label\}: \$\{/], ["settings/Auth.tsx", /\$\{label\}: /]]) assert.doesNotMatch(src(f), bare, f);
  const J = await load("i18n/join.ts");
  const S = await load("shell/refusals.ts");
  assert.deepEqual([J.fullStop("Not saved"), J.fullStop("Can't read 报告"), S.asSentence("Folder not found")], [".", ".", "Folder not found."]);
  await inLocale("zh-CN", () => assert.deepEqual([J.fullStop("无法读取 a.pdf"), J.fullStop("quota exceeded"), S.asSentence("未找到文件夹"), S.asSentence("请重试。")], ["。", ".", "未找到文件夹。", "请重试。"]));
});

test("a text's width where it cannot be measured: a Chinese character is two Latin letters, and a Latin word as it was", async () => {
  const W = await load("i18n/spacing.ts");
  assert.equal(W.ems("We ship Fridays"), "We ship Fridays".length * 0.54);
  assert.equal(W.ems("每周五发布"), 5 * 1.08);
  // An emoji is as wide as a Chinese character, as `.length` had it before: a line of them is never set too large to fit.
  assert.deepEqual(["🎉🎉🎉🎉", "⭐⏰", "🇨🇳", "Ship 🚀", "Pill™ ©®"].map(W.letters), [8, 4, 4, 7, 8]);
  assert.equal(W.cutTo("🎉".repeat(20), 22), "🎉".repeat(11));
  assert.deepEqual([W.cutTo("Prices include tax now", 22), W.cutTo("价格都含税请记住这件事情吧", 22), W.cutTo("GitHub 上的发布检查清单都要看", 22)], ["Prices include tax now", "价格都含税请记住这件事", "GitHub 上的发布检查清"]);
  for (const [f, of] of [["onboarding/flow/Backdrop.tsx", /ems\(b\.says\)/], ["kit/Crumbs.tsx", /letters\(c\.label\) \* 6/], ["usage/UsageChart.tsx", /letters\(label\(\)\) \* 3\.[45]/]]) assert.match(readFileSync(join(SRC, f), "utf8"), of, f);
});
