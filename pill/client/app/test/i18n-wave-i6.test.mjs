// Wave I6 (deliverables, files, Views, what is drawn in a frame, the platform's own surfaces) in Chinese: what the
// catalogs' own checks (`i18n-integrity.test.mjs`) cannot see. A word another program reads stays in English; logic holds
// in any language; a page that is not the app's document gets the app's words and fonts; and a body people or agents
// wrote says its own language.
//
//   node --test test/i18n-wave-i6.test.mjs      (in pill/client/app, after `npm ci`)

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { load, loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");

const { filled } = await load("i18n/spacing");
const NAMES = ["deliverables", "files", "filesScreen", "views", "viewRows", "viz", "platform", "common"];
const LOCALES = ["en", "zh-CN", "zh-TW"];
const words = Object.fromEntries(
  await Promise.all(
    LOCALES.map(async (locale) => [
      locale,
      Object.fromEntries(
        await Promise.all(
          NAMES.map(async (ns) => {
            const mod = await load(`i18n/catalogs/${locale}/${ns}`);
            return [ns, Object.values(mod).find((v) => v && typeof v === "object")];
          }),
        ),
      ),
    ]),
  ),
);

/** The language `t()` below speaks: the modules read it through a global, as each is compiled on its own. */
globalThis.__i6 = {
  locale: "zh-CN",
  t(key, params = {}, locale = this.locale) {
    const dot = key.indexOf(".");
    const said = words[locale][key.slice(0, dot)]?.[key.slice(dot + 1)];
    assert.ok(said !== undefined, `no words for ${key} in ${locale}`);
    return filled(said, Object.fromEntries(Object.entries(params).map(([k, v]) => [k, typeof v === "number" ? v.toLocaleString("en-US") : v])), locale !== "en");
  },
};
const speak = (locale) => void (globalThis.__i6.locale = locale);
const T = "const t = (k, p) => globalThis.__i6.t(k, p), tr = t, tIn = (locale, k, p) => globalThis.__i6.t(k, p, locale);";
const STORE = "const activeLocale = () => globalThis.__i6.locale;";
const NOW = "const localeNow = () => globalThis.__i6.locale;";
const SPOKEN = Object.fromEntries(["../i18n", "../../i18n"].flatMap((at) => [[`${at}/t`, T], [`${at}/store`, STORE], [`${at}/current`, NOW]]));
const said = (paths, stubs = {}) => loadMany(paths, { ...SPOKEN, ...stubs });
const HAN = /\p{Script=Han}/u;

test("a frame's own words: none in English, where the kit says them; in Chinese every one, `{label}` left for the Page's", async () => {
  const [{ frameWords }] = await said(["sidebar-pages/frameWords"]);
  speak("en");
  assert.equal(frameWords(), undefined);
  // The kit's defaults, as its source writes them, are the English catalog's.
  const kit = (file, type) => Object.fromEntries([...source(file).match(new RegExp(`const W: ${type} = \\{([^\\n]*), \\.\\.\\.words \\};`))[1].matchAll(/(\w+): "([^"]*)"/g)].map((m) => [m[1], m[2]]));
  const english = { ...kit("sidebar-pages/ui.ts", "UiWords"), ...kit("sidebar-pages/charts.ts", "ChartWords") };
  delete english.sans;
  delete english.mono;
  assert.equal(Object.keys(english).length, 13);
  for (const [key, value] of Object.entries(english)) assert.equal(words.en.views[`kit.${key}`], value, key);
  // Those of kit 3's helpers, a set of their own (`line` is a chart in one and a line of a file in the other).
  const kit3 = Object.fromEntries([...source("sidebar-pages/ui.ts").match(/const K: Kit3Words = \{([\s\S]*?)\.\.\.words,\n/)[1].matchAll(/(\w+): "([^"]*)"/g)].map((m) => [m[1], m[2]]));
  const named = [...source("sidebar-pages/ui.ts").match(/export interface Kit3Words \{([\s\S]*?)\n\}/)[1].matchAll(/^ {2}(\w+): string;/gm)].map((m) => m[1]);
  assert.deepEqual(Object.keys(kit3).sort(), named.sort());
  assert.equal(named.length, 20);
  for (const [key, value] of Object.entries(kit3)) assert.equal(words.en.views[`kit3.${key}`], value, key);
  for (const locale of ["zh-CN", "zh-TW"]) {
    speak(locale);
    const got = frameWords();
    assert.deepEqual([...Object.keys(got.ui), ...Object.keys(got.charts)].sort(), [...Object.keys(english), ...named, "mono", "sans"].sort());
    for (const key of Object.keys(english)) assert.match(got.charts[key] ?? got.ui[key], HAN, `${locale} ${key}`);
    for (const key of named) {
      assert.equal(got.ui[key], words[locale].views[`kit3.${key}`], `${locale} ${key}`);
      assert.match(got.ui[key], HAN, `${locale} ${key}`);
    }
    for (const key of ["searchIn", "resize"]) assert.ok(got.ui[key].includes("{label}"), `${locale} ${key}`);
  }
});

test("a page outside the app's document ends its fonts as the app's own sheet does", async () => {
  const [F] = await said(["viz/cjkFonts"]);
  const css = source("appearance/appearance.css");
  for (const [locale, lang] of [["zh-CN", "zh-Hans"], ["zh-TW", "zh-Hant"]]) {
    const rule = css.match(new RegExp(`:root:lang\\(${lang}\\) \\{([^}]*)\\}`))[1];
    const of = (name) => rule.match(new RegExp(`--${name}: ([^;]+);`))[1];
    assert.deepEqual(F.cjkTail(locale), { sans: of("u-tail"), mono: of("u-tail-mono") });
    assert.deepEqual(F.tailOfLang(lang), F.cjkTail(locale));
  }
  assert.equal(F.cjkTail("en"), null);
  for (const none of ["", "en", undefined]) assert.equal(F.tailOfLang(none), null);
});

test("a body says its own language, and nothing at all while the hub does not offer the app's languages", async () => {
  const at = (on) => said(["viz/bodyLang"], { "../i18n/offered": `const chineseOffered = () => ${on};` });
  const [[on], [off]] = [await at(true), await at(false)];
  speak("en");
  assert.equal(on.bodyLang("发布前请检查以下内容"), "zh-Hans");
  assert.equal(on.bodyLang("發佈前請檢查以下內容"), "zh-Hant");
  assert.equal(on.bodyLang("Check these before the release"), "");
  assert.equal(on.bodyLang(null), "");
  speak("zh-TW");
  assert.equal(on.bodyLang("你好"), "zh-Hant", "written alike in both: as the app is");
  for (const text of ["发布前请检查以下内容", "Release", "", null]) assert.equal(off.bodyLang(text), undefined, "no attribute: the page as it was");
  assert.equal(on.htmlWords("<style>p{color:red}</style><p>你好</p><script>let a = 1</script>").trim(), "你好");
  // Where bodies are drawn: Markdown, a plain file, a Word document, and what a note says.
  const drawn = [
    ["deliverables/adapters/CodeAndDocsAdapter.tsx", 'class="dla-md-body" lang={bodyLang(doc())}'],
    ["deliverables/adapters/CodeAndDocsAdapter.tsx", 'class="out dla-plain" lang={bodyLang(props.text)}'],
    ["deliverables/office/DocumentEditor.tsx", 'class="dlv-paper dlv-doc dlv-office-doc" lang={wordsLang()}'],
    ["deliverables/notes/NotesOverlay.tsx", 'class="dlv-note-body" lang={bodyLang(n.body)}'],
  ];
  for (const [file, how] of drawn) assert.ok(source(file).includes(how), `${file}: ${how}`);
});

test("widgets: the app's own words for a thread with no name and for Home, in its language", async () => {
  const [w] = await said(["platform/widgetSnapshot"]);
  const of = () =>
    w.buildWidgetSnapshot({ paired: true, now: 1_798_000_000_000, waiting: 0, asks: [], notices: 0, threads: [{ id: "thr_1", title: "", state: "running", running_since: 1_797_999_000_000 }], projects: [], askThreads: new Map(), projectOf: () => "", roles: new Map(), recentProject: null });
  const seen = {};
  for (const locale of LOCALES) {
    speak(locale);
    const s = of();
    seen[locale] = [s.running.threads[0].title, s.running.byProject[0].projectName];
  }
  assert.deepEqual(seen.en, ["New thread", "Home"]);
  for (const locale of ["zh-CN", "zh-TW"]) for (const word of seen[locale]) assert.match(word, HAN);
});

test("a hub's reason is told by what the hub says, never by the words shown for it", async () => {
  const [E] = await loadMany(["files/explorer"], { ...SPOKEN });
  const faults = ["no such file or directory", "permission denied", "the machine is not connected"].map((r) => E.readFault(r));
  assert.equal(new Set(faults).size, faults.length, faults.join());
  for (const locale of LOCALES) {
    speak(locale);
    assert.deepEqual(["no such file or directory", "permission denied", "the machine is not connected"].map((r) => E.readFault(r)), faults, locale);
    if (locale !== "en") for (const r of ["no such file or directory", "permission denied"]) assert.match(E.readError(r, "Studio"), HAN);
  }
});

test("a kind of file is found by its English name and shown in the app's language", async () => {
  const [P] = await said(["deliverables/library/plain"]);
  speak("en");
  for (const name of ["Text file", "Binary file", "Database", "STEP model"]) assert.equal(P.formatSaid(name), name);
  speak("zh-CN");
  assert.equal(P.formatOf("bin", new Uint8Array([0, 1, 2, 3])), "Binary file", "the name itself is not the app's words");
  assert.match(P.formatSaid("Binary file"), HAN);
  speak("zh-TW");
  assert.match(P.formatSaid("Text file"), /檔/);
});

test("a deploy's build time reads as each language writes a length", async () => {
  const [R] = await said(["deliverables/release/releaseTypes"]);
  const at = (locale) => (speak(locale), [42_000, 65_000, 3_720_000].map((ms) => R.formatDeployDuration(ms)));
  assert.deepEqual(at("en"), ["42s", "1m 05s", "1h 02m"]);
  for (const [locale, min] of [["zh-CN", "分钟"], ["zh-TW", "分鐘"]]) {
    const [s, m, h] = at(locale);
    assert.match(s, /^42 ?秒$/);
    assert.match(m, new RegExp(`^1 ?${min} ?5 ?秒$`));
    assert.match(h, new RegExp(`^1 ?小[时時] ?2 ?${min}$`));
  }
});

test("what a View asks to approve is said in the app's language, what an agent named as it is", async () => {
  const [A] = await said(["views/approvals"], { "../runs/words": 'const every = () => globalThis.__i6.t("views.approve.nowScheduled");' });
  const act = (name, more = {}) => ({ name, interpreter: "sh", target_node: "nod_1", dataset: "Signups", closure_sha256: "sha256:1", schedule_ms: null, secrets: [{ name: "analytics", from: "hub" }, { name: "deploy", from: "node" }], sign_ins: [{ name: "google", from: "page" }, { name: "github", from: "workspace" }], ...more });
  const v = { actions: ["sync-signups", "pull-prs", "ship"].map((n) => act(n)), approved: [], versions: [] };
  for (const locale of ["zh-CN", "zh-TW"]) {
    speak(locale);
    for (const who of ["you", "member", "owners", "removed", "left", "old"]) {
      const [one, more] = [[v.actions[0]], v.actions].map((waiting) => A.approvalLine(v, waiting, () => "Studio", () => who));
      assert.equal(one.title, "Sync signups");
      assert.ok(one.detail.filter((said) => said !== "Studio").every((said) => HAN.test(said)), `${locale} ${who}: ${one.detail}`);
      assert.match(more.title, /^3 [個个]/);
      assert.match(more.detail[0], /^Sync signups、Pull PRs，另有 1 [個个]$/);
      for (const f of A.approvalFacts(v, act("ship", { schedule_ms: 1 }), "Studio", who)) {
        assert.match(f.k, HAN, `${locale} ${who}`);
        if (typeof f.v !== "string") for (const g of f.v) assert.match(g.from, HAN, `${locale} ${g.name}`);
      }
    }
    const late = await A.approveShown([{ a: v.actions[0], of: v }], { stands: () => "changed", say: () => "Sync signups", approve: async () => ({ ok: true }) });
    assert.match(late.why, /^Sync signups [剛刚]/);
  }
  assert.doesNotMatch(source("views/ApprovalBar.tsx"), /aria-label="[A-Z]/, "nothing is found by its English label");
});

test("what goes to the hub or an agent stays in English", () => {
  for (const [file, kept] of [
    ["deliverables/notes/notesModel.ts", 'UPLOADED_REVISION_SUMMARY = "Uploaded revised file"'],
    ["deliverables/hubBridge.ts", '"Edited in Pill"'],
    ["deliverables/threadBrief.ts", 'kind: "Deliverable"'],
    ["views/model.ts", 'OFFER_MARK = "Built-in view | "'],
    ["deliverables/pullRequest/prTypes.ts", 'PR_DONE: Readonly<Record<PrAction, string>> = { appr'],
  ]) assert.ok(source(file).includes(kept), `${file}: ${kept}`);
});

/** What an agent is sent, one of each: every brief as `briefText` writes it, and a steer. */
const SENT = async () => {
  const quiet = { "../drafts": "const draftOf = () => '', keepDictated = () => {}, keepDraft = () => {}, newDraftKey = () => '';", "../dictation/signature": "const readDictationSignature = (text) => ({ text });" };
  const [D, V, W, T, N, B, K] = await said(["deliverables/threadBrief", "views/briefs", "views/discuss", "deliverables/types", "deliverables/notes/notesModel", "thread/brief", "views/kit3Offered"], quiet);
  // Every shape a new View may start from: a hub that offers kit 3 leads with the Workbench, and any other has a Timeline.
  const shapes = [true, false].flatMap((offered) => (K.kit3OfferedBy(() => offered), V.startersOffered()));
  const starters = [...new Map(shapes.map((s) => [s.id, s])).values()];
  assert.deepEqual(starters.map((s) => s.id), ["workbench", "tracker", "dashboard", "board", "calendar", "table", "timeline"]);
  const region = { kind: "geometry", x: 0.35, y: 0.61, w: 0.29, h: 0.06 };
  const places = [{ kind: "page", page_index: 1 }, { kind: "page", page_index: 1, rect: region }, { kind: "slide", slide_index: 0, shape_id: "s" }, { kind: "text", exact: "" }, { kind: "time", start_us: 0, end_us: 2e6 }, region, { ...region, w: 0, h: 0 }, { ...region, x: 0, y: 0, w: 1, h: 1 }, { kind: "model", world_pos: [0, 0, 0] }, { kind: "code", path: "a.ts", start_line: 3, end_line: 9 }, { kind: "code", start_line: 3, end_line: 3 }, { kind: "whole" }];
  const file = { project: null, deliverable: "del_1", name: "report.pdf", revision: { id: "rev_3", seq: 3 }, notice: { id: "ntc_1", title: "Q3" } };
  const held = { from: "rev_4", from_seq: 4, to: "rev_5", to_seq: 5, revisions: ["rev_5"] };
  const view = { id: "spg_1", slug: "habits", title: "", version: 4, project: null };
  return () => {
    const edits = [N.heldEditsSummary(held, []), N.heldEditsSummary(held, [{ id: "rev_5", summary: N.UPLOADED_REVISION_SUMMARY }]), N.heldEditsSummary(held, [{ id: "rev_5", change_set_summary: { headline: "3 cells edited" } }])];
    const briefs = [
      ...places.map((selection) => D.deliverableBrief({ ...file, selection })),
      ...edits.map((e) => D.deliverableBrief({ ...file, draftIds: ["a", "b"], queuedReplies: 1, edits: e })),
      D.deliverableBrief({ ...file, name: "", draftIds: ["a"], queuedReplies: 2 }),
      D.deliverableBrief({ ...file, edits: { fromRevision: "rev_2" } }),
      D.noticeFilesBrief({ project: null, notice: { id: "ntc_1", title: "Q3" }, files: [{ deliverable: "del_1", name: "", revision: { id: "rev_1", seq: 2 } }, { deliverable: "del_2", name: "b" }] }),
      D.noticeFilesBrief({ project: null, notice: { id: "ntc_1" }, files: [{ deliverable: "del_1", name: "a" }] }),
      D.fileBrief({ name: "a.ts", path: "/a.ts", node: "nod_1", machine: "Studio", selection: places[0] }),
      V.newViewBrief(null, null),
      ...starters.map((s) => V.newViewBrief("prj_1", null, s)),
      ...[view, { ...view, deliverable: "del_1" }, { ...view, wiki_page: "a", project: "prj_1" }].map((v) => V.editViewBrief(v, null, { selector: "body > p", quote: "" })),
      ...["timeout", "crash", "navigation", "silent"].map((kind) => V.fixViewBrief(view, null, kind, [])),
      W.viewDiscussion(view, { title: "Plan the week" }),
    ];
    return { starters, sent: [...briefs.map((b) => B.withBrief("Make it blue.", b)), ...places.map((p) => T.aboutPlace(p, "Make it blue."))], briefs };
  };
};

test("an agent is sent English whatever the app speaks: every brief whole, its facts too, and a steer's place", async () => {
  const say = await SENT();
  speak("en");
  const english = say().sent;
  assert.ok(english.includes("About Page 2, region: Make it blue."), "a steer about a place");
  assert.ok(english.some((m) => m.includes('Read the deliverable "report.pdf" at rev 3, starting at Page 2, then do what I ask.')));
  assert.ok(english.some((m) => m.includes("Your edits (rev 4 → 5)")) && english.some((m) => m.includes("- Holds: Items and owners")));
  for (const locale of ["zh-CN", "zh-TW"]) {
    speak(locale);
    const { sent, briefs, starters } = say();
    assert.deepEqual(sent, english, locale);
    // Each shape's name, what it holds and what it asks, as New view draws them.
    for (const s of starters) for (const k of ["title", "holds", "prompt"]) assert.match(s[k], HAN, `${locale} ${s.id} ${k}: ${s[k]}`);
    // What stays on the screen is the app's own: the composer's question, and a name given for want of one.
    for (const b of briefs) if (b.prompt) assert.match(b.prompt, HAN, `${locale}: ${b.prompt}`);
    assert.match(briefs.find((b) => b.kind === "New view").title, HAN);
  }
  // Both ends of a steer go through it: straight to the thread, and with a batch of notes.
  for (const file of ["deliverables/DeliverableView.tsx", "deliverables/DeliverableSurface.tsx"]) assert.match(source(file), /about \? aboutPlace\(about, /, file);
});

test("an action of a View is approved by what the hub says of it, never by the word shown", () => {
  const about = source("views/AboutSheet.tsx");
  assert.match(about, /const approved = \(a: ViewAction\) => !!a\.target_node && who\(a\) !== "removed" && !waiting\(\)\.has\(a\.name\);/);
  assert.match(about, /data-needs=\{approved\(a\) \? undefined : ""\}/);
  assert.doesNotMatch(about, /state\(a\) [!=]==/);
});

const DIRS = ["deliverables", "files", "views", "sidebar-pages", "viz", "craft", "platform"];
const under = (dir, kind) => readdirSync(resolve(SRC, dir), { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? under(`${dir}/${e.name}`, kind) : kind.test(e.name) ? [`${dir}/${e.name}`] : []));

test("nothing is found by its label or its title: they are the app's words, in its language", () => {
  // An attribute a reader is told, matched against anything written out or put in (`[aria-label="More"]`, `[title^="Rev "]`).
  const byWords = /\[(?:aria-label|aria-description|aria-roledescription|aria-valuetext|title|data-tip|placeholder|alt)\s*[~|^$*]?=[^\]]*\]/g;
  for (const slip of ['[aria-label="Fit width"]', '[data-tip="Filter"]', '.a:not([title^="Rev "])', '[aria-label="${want}"]']) assert.notEqual(slip.search(byWords), -1, slip);
  for (const kept of ["[aria-label]", '[data-does="fit-width"]', "[aria-pressed=true]"]) assert.equal(kept.search(byWords), -1, kept);
  const found = DIRS.flatMap((d) => under(d, /\.(?:tsx?|css)$/)).flatMap((f) => [...source(f).matchAll(byWords)].map((m) => `${f}: ${m[0]}`));
  assert.deepEqual(found, []);
  // Each hook a selector names is on what it looks for.
  for (const [looks, has, hook, on] of [
    ["deliverables/adapters/adapters.css", "deliverables/adapters/PdfAdapter.tsx", '[data-does="fit-width"]', 'does="fit-width"'],
    ["deliverables/deliverables.css", "deliverables/DeliverableSurface.tsx", ".dlv-rev[data-more]", 'class="dlv-rev dlv-rev-btn" data-more={revisionPlain('],
    ["deliverables/pdf/PdfEditToolbar.tsx", "deliverables/pdf/PdfEditToolbar.tsx", '[data-cluster="tools"] [aria-pressed="true"]', '<div class="pdfe-cluster" data-cluster="tools"'],
    ["deliverables/FileSteps.tsx", "deliverables/FileSteps.tsx", '[data-step="${dir}"]', 'class="dlv-icon-btn" data-step="1"'],
  ]) {
    assert.ok(source(looks).includes(hook), `${looks}: ${hook}`);
    assert.ok(source(has).includes(on), `${has}: ${on}`);
  }
});

test("the bar's revision is long where it says more than its number, as its words did", async () => {
  const [S] = await said(["deliverables/surfaceModel"]);
  speak("en");
  for (const [rev, head] of [[{ id: "a", seq: 3, state: "committed" }, "a"], [{ id: "a", seq: 3, state: "committed" }, undefined], [{ id: "a", seq: 3, state: "committed" }, "b"], [{ id: "a", seq: 3, state: "proposed" }, "b"], [{ id: "a", seq: 3, state: "proposed" }, undefined]]) {
    assert.equal(S.revisionPlain(rev, { head_revision: head }), S.revisionLabel(rev, { head_revision: head }, 5).startsWith("Rev "), JSON.stringify([rev, head]));
  }
});

test("an HTML page's words: not read while the languages are not offered, and one pass over any page", async () => {
  const at = async (on) => (await said(["viz/bodyLang"], { "../i18n/offered": `const chineseOffered = () => ${on};` }))[0];
  const [on, off] = [await at(true), await at(false)];
  speak("en");
  // Not one character of it is looked at.
  const page = new Proxy({}, { get: () => assert.fail("read while hidden") });
  assert.equal(off.htmlLang(page), undefined);
  assert.equal(on.htmlLang("<p>发布前请检查以下内容</p>"), "zh-Hans");
  assert.equal(on.htmlLang("<p>Check these first</p>"), "");
  const flat = (html) => on.htmlWords(html).replace(/\s+/g, " ").trim();
  assert.equal(flat("<STYLE media=all>p{}</STYLE >a<b>b</b><script>if (1 < 2) x</script\n>c"), "a b c");
  assert.equal(flat("<scripted>a</scripted> <style-x>b</style-x>"), "a b", "a tag whose name only starts so is a tag");
  assert.equal(flat("1 < 2 and more"), "1 < 2 and more", "a `<` nothing closes is words");
  assert.equal(flat("a<script>let b"), "a", "a script never closed is the rest of the page");
  // Each took seconds as two searches that went back (9 s at 80,000 `<`): a pass is a few milliseconds.
  const N = 200_000;
  for (const [name, html] of Object.entries({ open: "<".repeat(N), scripts: "<script>".repeat(N / 8), styles: "<style ".repeat(N / 7), ends: `<script>${"</script ".repeat(N / 9)}`, spaces: `<script>${`</script${" ".repeat(5000)}`.repeat(40)}`, tags: "<a>".repeat(N / 3) })) {
    const from = performance.now();
    on.htmlWords(html);
    const took = performance.now() - from;
    assert.ok(took < 500, `${name}: ${Math.round(took)} ms`);
  }
});

test("the kit puts a space between Chinese and a Page's Latin label, and none anywhere else", () => {
  const code = source("sidebar-pages/ui.ts").match(/ {2}const meets = [\s\S]*?\n {2}const named = [^\n]+/)[0];
  const named = new Function(`${ts.transpile(code)}; return named;`)();
  for (const [said, label, want] of [["Search {label}", "Orders", "Search Orders"], ["Search {label}", "订单", "Search 订单"], ["搜索{label}", "Orders", "搜索 Orders"], ["搜索{label}", "订单", "搜索订单"], ["调整{label}大小", "Q3", "调整 Q3 大小"], ["调整{label}大小", "列表", "调整列表大小"], ["Search", "Orders", "Search"]]) assert.equal(named(said, label), want);
});

test("a player's time bar is known in each language Video.js says it in, and never its volume", () => {
  const code = source("deliverables/adapters/MediaAdapter.tsx").match(/export function isTimeSlider[\s\S]*?\n\}/)[0].replace("export ", "");
  class Element { constructor(localName, attrs) { this.localName = localName; this.attrs = attrs; } getAttribute(k) { return this.attrs[k] ?? null; } }
  const is = new Function("Element", `${ts.transpile(code)}; return isTimeSlider;`)(Element);
  const locales = resolve(SRC, "../node_modules/@videojs/core/dist/dev/i18n/locales");
  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    const js = readFileSync(resolve(locales, `${locale}.js`), "utf8");
    const seek = js.match(/slider: \{ seek: "([^"]+)" \}/)[1];
    const volume = js.match(/volume: \{[\s\S]*?label: "([^"]+)"/)[1];
    assert.equal(is(new Element("div", { role: "slider", "aria-label": seek })), true, `${locale}: ${seek}`);
    assert.equal(is(new Element("div", { role: "slider", "aria-label": volume })), false, `${locale}: ${volume}`);
  }
  assert.equal(is(new Element("media-time-slider", {})), true);
  assert.equal(is(new Element("media-volume-slider", {})), false);
});

test("two words said as one line are joined as their language joins them", () => {
  // `${W.changes}, ${n}`, `${W.zoom}: ${v}`: a half-width mark between words the app says.
  const half = /`\$\{[^`{}]*(?:WORDS\.\w+|\bW\.\w+|Label\([^`{}]*\)|label)\}(?:, |: )\$\{|\}(?:, |: )\$\{[^`{}]*Label\(/;
  for (const slip of ["`${W.changes}, ${n}`", "`${DOCS_WORDS.zoom}: ${z()}`", "`${c.name}: ${checkStateLabel(c.state)}`"]) assert.match(slip, half);
  const found = under("deliverables", /\.tsx$/).flatMap((f) => source(f).split("\n").flatMap((line, i) => (half.test(line) ? [`${f}:${i + 1}`] : [])));
  assert.deepEqual(found, []);
  for (const [locale, pair, is] of [["en", "Changes, 3", "Zoom: 90%"], ["zh-CN", "Changes，3", "Zoom：90%"], ["zh-TW", "Changes，3", "Zoom：90%"]]) {
    speak(locale);
    assert.equal(globalThis.__i6.t("deliverables.list.pair", { a: "Changes", b: "3" }), pair);
    assert.equal(globalThis.__i6.t("deliverables.list.is", { name: "Zoom", value: "90%" }), is);
  }
});

// `t` writes a number it is given with its thousands apart (`1,234`), as a count the app always grouped is. A revision, a
// page or a place among many never was, so each is given as a string.
test("a revision, a page or a place past 999 reads in English as it always has: no comma", async () => {
  speak("en");
  const [S] = await said(["deliverables/office/sheetEditorModel"]);
  assert.equal(S.findWords(1233, 2219), "1234 of 2219");
  const [V] = await said(["deliverables/surfaceModel"]);
  assert.equal(V.revisionLabel({ id: "a", seq: 1234, state: "applied" }, {}), "Rev 1234");
  assert.equal(V.revisionChip({ id: "a", seq: 1234, state: "applied" }, { head_revision: "b" }, 2219), "Rev 1234 of 2219");
  const files = (dir) => readdirSync(resolve(SRC, dir), { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? files(`${dir}/${e.name}`) : /\.tsx?$/.test(e.name) ? [`${dir}/${e.name}`] : []));
  const raw = /\b(?:t|tr)\([^{}\n]*?\{[^{}\n]*?(?:(?<=[{,] )\w+: (?![A-Z_]+\.)(?:[\w.!?]|\(\))+(?:\.(?:seq|length|n|total|size)| [+-] 1|\(\) \|\| "[^"]*")(?=\s*[,}])|(?<=[{,] )(?:n|total|count|seq|page)(?=\s*[,}]))/g;
  for (const slip of ['t("a.b", { n: r.seq })', 't("a.b", { n })', 't("a.b", { at: s.at + 1, of: x })']) assert.notEqual(slip.search(raw), -1, slip);
  for (const kept of ['t("a.b", { n: String(r.seq) })', 't("a.b", { name: DOCS_WORDS.size, value: v() })', 't("a.b", { n: count(n) })']) assert.equal(kept.search(raw), -1, kept);
  const found = ["deliverables", "files", "views", "sidebar-pages", "viz", "craft", "platform"].flatMap(files).flatMap((f) => [...source(f).matchAll(raw)].map((m) => `${f}: ${m[0].slice(-90)}`));
  assert.deepEqual(found, []);
});
