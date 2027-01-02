// What the page fetches before its first screen, held to a budget (engineering/web-perf-findings): a launch waits on every
// file of it. Between two releases it went from 86 files to 148 and from 5.2 MB to 8.8 with nothing failing, each time a
// small helper was imported from a large screen's file. Here the source says at once which file brought what, and a
// build is measured whole.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import postcss from "postcss";
import { bootGraph, staticImports } from "../tools/boot-graph.mjs";
import { AFTER, CASCADE, cascade, chunkFileNames, quietSync, rankOf } from "../chunks.ts";
import { catalogFailed } from "../src/i18n/catalogs.ts";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const SRC = join(APP, "src");
const SYNC = resolve(APP, "../sync/src");
/**
 * Raw bytes of scripts and stylesheets together: 4.0 MB (it stood at 3.92 when this was set). Over it, find what came
 * along; a sheet only later screens are drawn by goes in `src/design/late.ts`.
 */
const BUDGET = 4_000_000;

/** The modules a source file imports when it is loaded: no type, no `import()`. */
function importsOf(file) {
  if (!/\.tsx?$/.test(file)) return [];
  const code = readFileSync(file, "utf8").replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
  const out = [];
  for (const m of code.matchAll(/^[ \t]*(import|export)\b(\s+type\b)?((?:\s+[\w$*]+(?:\s+as\s+\w+)?\s*,?)?\s*(?:\{([^{}]*)\})?\s*from)?\s*["']([^"'\n]+)["']/gm)) {
    if (m[2] || (m[1] === "export" && !m[3])) continue;
    const names = m[4]?.split(",").map((n) => n.trim()).filter(Boolean);
    if (names?.length && names.every((n) => n.startsWith("type "))) continue;
    out.push(m[5].split("?")[0]);
  }
  return out;
}
function resolved(from, spec) {
  if (spec === "@pill/sync") return join(SYNC, "index.ts");
  if (spec.startsWith("@pill/sync/")) return join(SYNC, `${spec.slice(11)}.ts`);
  if (!spec.startsWith(".")) return null;
  const at = resolve(dirname(from), spec);
  return [at, `${at}.ts`, `${at}.tsx`, join(at, "index.ts"), join(at, "index.tsx"), at.replace(/\.js$/, ".ts")].find((p) => existsSync(p) && /\.\w+$/.test(p)) ?? null;
}
/** Every source file the first screen loads, each with the one that brought it. */
function firstScreen() {
  const by = new Map([[join(SRC, "main.tsx"), null]]);
  for (const file of by.keys()) for (const spec of importsOf(file)) {
    const to = resolved(file, spec);
    if (to && !by.has(to)) by.set(to, file);
  }
  return by;
}
const boot = firstScreen();
const trail = (file) => {
  const out = [];
  for (let f = file; f; f = boot.get(f)) out.push(relative(SRC, f));
  return out.join(" <- ");
};

/** Screens, sheets and data the first screen never draws: a helper one of them holds belongs in a module of its own. */
const LATER = [
  "asks/AskCard.tsx", "asks/askFoot.ts", "asks/askMedia.ts", "asks/DismissAsk.tsx", "asks/NoticeView.tsx", "asks/cardApproval.ts", "asks/outwardDraft.ts", "asks/prPreflight.ts", "asks/preflightApproval.ts",
  "asks/refusal.ts", "asks/secretLease.ts", "asks/secretNames.ts", "asks/secretWords.ts", "assistant/data.ts", "assistant/logic.ts", "attach/EntityHover.tsx", "attach/RefPicker.tsx", "attach/Sent.tsx", "chat/files.ts", "chat/group.ts", "craft/LaunchLayer.tsx", "craft/ReviewBar.tsx", "deliverables/library/bounds.ts", "deliverables/notes/noteAttachRegistry.tsx",
  "craft/ShipLayer.tsx", "deliverables/DeliverableOverlay.tsx", "deliverables/DeliverablePage.tsx", "deliverables/DeliverableView.tsx", "deliverables/adapters/index.ts",
  "deliverables/boot.ts", "deliverables/pullRequest/prTypes.ts", "deliverables/sharedSurface.tsx", "files/GoTo.tsx", "files/explorer.ts", "files/filesReads.ts",
  "hive/collisions.ts", "hive/provenance.ts", "home/GettingStartedCard.tsx", "home/SignIn.tsx", "kit/ContextMenuHost.tsx", "kit/permission.ts", "kit/toastFootPlace.ts", "onboarding/Onboarding.tsx",
  "onboarding/live.ts", "outcome/OutcomeFigures.tsx", "outcome/OutcomeLedger.tsx", "outcome/figures.ts", "outcome/order.ts", "outcome/useCounts.ts", "outcome/useFigures.ts", "outcome/useOutcomeOrder.ts", "project/NewProject.tsx", "project/NowBand.tsx", "project/ProjectOverview.tsx", "project/nowLists.ts", "review/Review.tsx", "roles/RolesScreen.tsx", "runs/Runs.tsx", "runs/words.ts", "search/Search.tsx", "settings/Auth.tsx", "settings/authModel.ts", "settings/CaptureStatus.tsx",
  "settings/Devices.tsx", "settings/Form.tsx", "settings/Integrations.tsx", "settings/Overlay.tsx", "settings/Places.tsx", "settings/Reach.tsx", "settings/Settings.tsx", "settings/VaultAdd.tsx", "settings/vaultParts.tsx", "settings/integrations/api.ts", "settings/integrations/icons.gen.ts",
  "settings/integrations/roster.gen.ts", "settings/integrations/integrationSaid.ts", "settings/integrations/said/zh-CN.ts", "settings/integrations/said/zh-TW.ts", "settings/PlaceTargetPicker.tsx", "settings/targetReason.ts", "shell/AppImagePrompt.tsx", "shell/appImageShell.ts", "shell/desktopAppImage.ts", "shell/DesktopCountdown.tsx", "shell/HealthPanel.tsx", "shell/checks.ts", "shell/desktopCountdownClock.ts", "shell/fix.ts", "shell/whatsNewLogic.ts", "onboarding/data.ts", "onboarding/state.ts", "shell/MiniActivityPill.tsx", "shell/MoreSheet.tsx", "shell/SplitWorkspace.tsx", "shell/WhatsNew.tsx", "thread/DeliverableCard.tsx", "thread/Thread.tsx",
  "i18n/catalogs/en/asks.ts", "i18n/catalogs/en/assistant.ts", "i18n/catalogs/en/onboarding.ts", "i18n/catalogs/en/outcomes.ts", "i18n/catalogs/en/panels.ts", "i18n/catalogs/en/secretForm.ts",
  "i18n/catalogs/en/settings.ts", "i18n/catalogs/en/settingsInline.ts", "i18n/catalogs/en/appearance.ts",
  "i18n/catalogs/en/deliverables.ts", "i18n/catalogs/en/filesScreen.ts", "i18n/catalogs/en/views.ts", "i18n/catalogs/en/viz.ts", "i18n/catalogs/en/thread.ts", "i18n/catalogs/en/jobs.ts",
  "runs/target.ts", "thread/CuaPreview.tsx", "thread/LiveSessionPreview.tsx", "thread/slash/SnippetModal.tsx", "thread/actionLanguage.ts", "thread/blocks.ts", "wiki/words.ts", "wiki/HiveReviewModal.tsx", "wiki/Wiki.tsx", "wiki/WikiMove.tsx",
];

test("nothing the first screen imports brings a later screen with it", () => {
  assert.ok(boot.size > 300 && boot.has(join(SRC, "App.tsx")) && boot.has(join(SRC, "thread/Composer.tsx")), `the walk reads the imports: ${boot.size} files`);
  for (const file of LATER) {
    assert.ok(existsSync(join(SRC, file)), `${file} is gone: name what took its place`);
    assert.ok(!boot.has(join(SRC, file)), `on the first screen's path: ${trail(join(SRC, file))}`);
  }
});

test("every lazy part of the app is asked for ahead: none draws an empty place the first time it is opened", () => {
  // Each `later()` keeps its own word on whether it is here: one nobody asks for is a step late even with its chunk in.
  const app = readFileSync(join(SRC, "App.tsx"), "utf8");
  const ahead = new Set([...app.matchAll(/^const (?:SOON|LATER) = \[([^\]]*)\]/gm)].flatMap((m) => m[1].split(",").map((n) => n.trim())));
  // A new workspace's first steps come only where there is nothing yet; the review bar is a review build's own;
  // the applications menu's card is Pill's own AppImage's.
  const OWN = new Set(["GettingStartedCard", "ReviewBar", "AppImagePrompt", "AppImageNotice"]);
  const lazy = readdirSync(SRC, { recursive: true }).map(String).filter((f) => f.endsWith(".tsx") && f !== join("kit", "later.tsx")).flatMap((f) => [...readFileSync(join(SRC, f), "utf8").matchAll(/^(?:export )?const (\w+) = (?:later|host)\(\(\) => import\(/gm)].map((m) => [m[1], f]));
  assert.ok(lazy.length > 40, `${lazy.length} read`);
  assert.deepEqual(lazy.filter(([name]) => !ahead.has(name) && !OWN.has(name)), []);
});

test("a module of the sync library does nothing as it is read, as the build is told (`quietSync`)", () => {
  const says = quietSync().transform;
  assert.ok(says.filter.id.test(join(SYNC, "vault.ts")) && !says.filter.id.test(join(SYNC, "worker.ts")) && !says.filter.id.test(join(SRC, "sync.ts")));
  const files = readdirSync(SYNC, { recursive: true }).map(String).filter((f) => f.endsWith(".ts") && f !== "worker.ts");
  assert.ok(files.length > 25);
  // What stands at the left edge and is no declaration, nor the end of one, is run on import. Filling the module's own table is nothing to anyone else.
  const OWN = new Set(["for (const c of COLLECTIONS) for (const k of KINDS[c]) COLLECTION_OF.set(k, c);"]);
  const runs = files.flatMap((f) => readFileSync(join(SYNC, f), "utf8").replace(/\/\*[\s\S]*?\*\//g, "").split("\n").filter((l) => /^[\w$([`!+-]/.test(l) && !/^(import|export|const|let|var|type|interface|function|async function|class|abstract class|declare|enum)\b/.test(l) && !OWN.has(l)).map((l) => `${f}: ${l}`));
  assert.deepEqual(runs, []);
});

test("Settings stays off the thread pane's path too: a page opened at a thread waits for that pane alone", () => {
  const seen = new Set([join(SRC, "shell/SplitWorkspace.tsx")]);
  for (const file of seen) for (const spec of importsOf(file)) {
    const to = resolved(file, spec);
    if (to) seen.add(to);
  }
  assert.ok(seen.has(join(SRC, "thread/Thread.tsx")));
  for (const file of ["settings/Settings.tsx", "settings/Places.tsx", "settings/areaPage.tsx", "i18n/catalogs/en/settings.ts"]) assert.ok(!seen.has(join(SRC, file)), file);
});

test("the sheets' order: each named once and there, ranked by its file's name, unnamed ones after them all", () => {
  const named = CASCADE.flatMap((r) => (r.sheets === "BASE" ? [] : r.sheets));
  assert.equal(new Set(named).size, named.length, "a sheet stands in one place");
  for (const s of named) assert.ok(existsSync(join(SRC, s)) || existsSync(fileURLToPath(import.meta.resolve(s))), `${s} is gone: take its line out of chunks.ts`);
  // Every sheet the app's source brings in has a place said for it: main.tsx's own in its order, any other in a run or
  // among those after them all. One left out would come last of all and win every tie, as Markdown's `overflow-wrap` did.
  // xterm's comes with the Terminal alone, ahead of that screen's own.
  const brought = readdirSync(SRC, { recursive: true }).map(String).filter((f) => /\.tsx?$/.test(f)).flatMap((f) =>
    [...readFileSync(join(SRC, f), "utf8").matchAll(/^\s*import "([^"]+\.css)";/gm)].map(([, s]) => ({ from: f, sheet: s.startsWith(".") ? relative(SRC, resolve(SRC, dirname(f), s)) : s })));
  const own = new Set(brought.filter((b) => b.from === "main.tsx").map((b) => b.sheet));
  assert.ok(own.size > 70 && brought.some((b) => !b.sheet.includes("design/") && b.sheet.startsWith("@")), `${own.size} of main.tsx's, a package's among the rest`);
  assert.deepEqual([...new Set(brought.map((b) => b.sheet))].filter((s) => !own.has(s) && !named.includes(s) && !AFTER.includes(s) && s !== "@xterm/xterm/css/xterm.css"), [], "a line in chunks.ts for each: in CASCADE where it must stand, or in AFTER");
  assert.deepEqual(AFTER.filter((s) => named.includes(s) || own.has(s) || !brought.some((b) => b.sheet === s)), [], "in one place alone, and still there");
  // main.tsx's sheets are parted where one left the first load, and stand on both sides of it in main.tsx's own order.
  const main = brought.filter((b) => b.from === "main.tsx").map((b) => b.sheet);
  const rank = (s) => CASCADE.findIndex((r) => (r.sheets === "BASE" ? !named.includes(s) : r.sheets.includes(s)));
  const base = CASCADE.findIndex((r) => r.sheets === "BASE");
  assert.deepEqual(main.filter((s) => rank(s) >= base).map(rank).filter((r, i, all) => i && r < all[i - 1]), []);
  assert.equal(CASCADE.filter((r) => r.sheets === "BASE").length, 1);
  assert.equal(rankOf("/assets/s01-kit-AbCd1234.css"), 1);
  assert.equal(rankOf("https://x.test/app/assets/s11-base-Ab-d_234.css"), 11);
  assert.equal(rankOf("/assets/NeedsYou-AbCd1234.css"), 100);
});

test("a sheet kept off the first load draws nothing on the first screen: each rule asks for a class nothing there names", () => {
  const late = [...readFileSync(join(SRC, "design/late.ts"), "utf8").matchAll(/^import "\.\/([^"]+\.css)";/gm)].map((m) => `design/${m[1]}`);
  assert.ok(late.length > 8, late.join());
  assert.deepEqual(late.filter((s) => !CASCADE.some((r) => r.sheets !== "BASE" && r.sheets.includes(s))), [], "each has its place in the order");
  assert.deepEqual(late.filter((s) => boot.has(join(SRC, s))).map((s) => trail(join(SRC, s))), [], "imported on the first screen's path too: its whole run comes with it");
  // Every word the first screen's modules say, and what a name put together there starts with (`rl-${kind}`).
  const said = [...boot.keys()].filter((f) => /\.tsx?$/.test(f)).map((f) => readFileSync(f, "utf8").replace(/\/\*[\s\S]*?\*\/|^\s*\/\/.*$|\s\/\/ .*$/gm, " ")).join("\n");
  const words = new Set(said.match(/[A-Za-z_][\w-]*/g));
  const starts = [...new Set([...said.matchAll(/([A-Za-z_][\w-]*-)\$\{/g)].map((m) => m[1]))];
  // The thread's ask card (`.th .ask`): its class is a word said everywhere, so what draws one is read instead. None of them
  // is on the first screen's path, and every one comes through `later`, which waits for these sheets.
  const CARD = /:where\(\.th \.ask\)/;
  const drawsCard = (code) => /\bclass=(?:"(?:[^"]*\s)?ask(?:\s[^"]*)?"|\{\{[^}]*\bask:|\{`(?:[^`]*\s)?ask[\s`$])/.test(code);
  const cards = readdirSync(SRC, { recursive: true }).map(String).filter((f) => f.endsWith(".tsx") && drawsCard(readFileSync(join(SRC, f), "utf8")));
  assert.deepEqual(cards.sort(), ["asks/AskCard.tsx", "asks/AskView.tsx", "asks/Questions.tsx"].map((f) => join(f)), "what draws an ask card: a new one is named here once it is off the first screen's path");
  assert.deepEqual(cards.filter((f) => boot.has(join(SRC, f))).map((f) => trail(join(SRC, f))), [], "an ask card on the first screen: design/ask.css goes back among main.tsx's");
  const known = (c) => words.has(c) || starts.some((p) => c.startsWith(p));
  const page = readFileSync(join(APP, "index.html"), "utf8");
  const parts = (sel) => {
    const out = [""];
    let depth = 0;
    for (const ch of sel) {
      if (ch === "(" || ch === "[") depth++;
      if (ch === ")" || ch === "]") depth--;
      if (ch === "," && !depth) out.push("");
      else out[out.length - 1] += ch;
    }
    return out;
  };
  const could = (sel) => {
    let flat = "";
    for (let i = 0; i < sel.length; ) {
      const m = /^:(is|where|not|has)\(/.exec(sel.slice(i));
      if (!m) {
        flat += sel[i++];
        continue;
      }
      let end = i + m[0].length;
      for (let depth = 1; depth; end++) depth += sel[end] === "(" ? 1 : sel[end] === ")" ? -1 : 0;
      if (m[1] !== "not" && !parts(sel.slice(i + m[0].length, end - 1)).some(could)) return false;
      i = end;
    }
    // A `data-` name nothing there says, nor sets as `dataset.its…`, is on nothing it draws.
    if ([...flat.matchAll(/\[(data-[\w-]+)/g)].some(([, name]) => !known(name) && !words.has(name.slice(5).replace(/-(\w)/g, (_, ch) => ch.toUpperCase())) && !page.includes(name))) return false;
    return (flat.replace(/\[[^\]]*\]/g, "").match(/\.[A-Za-z_][\w-]*/g) ?? []).every((c) => known(c.slice(1)));
  };
  // Said there, and drawn by a later screen alone: the page's own tokens for what a late sheet draws; an area's heading;
  // names the first screen only looks for (what its motion leaves alone, a word of the assistant's); and a run's words in
  // a thread, whose names start as the key of one in a chat does (`run-${id}`).
  const FINE = /^html(\[[^\]]+\])?$|^#upd-h|^\.vf-in|^textarea\.vf-in|^\.um-int-tabs|^\.ntc$|:is\(\.vt-lk, \.vf-card\[data-mode\]|^\.th .*\.run-say/;
  // One said of its `@scope`'s own element asks for what the scope does.
  const saidOf = (r) => {
    const scope = r.parent.type === "atrule" && r.parent.name === "media" ? r.parent.parent : r.parent;
    return (scope.name === "scope" ? r.selector.replaceAll(":scope", `:is${scope.params}`) : r.selector).replace(/\s+/g, " ");
  };
  const drawn = (r) => parts(saidOf(r)).some((p) => !CARD.test(p) && could(p));
  // A rule nested in another draws only where that one does: `&` is what the rule round it matches.
  const round = (r) => (!r.parent || r.parent.type === "root" ? [] : [...(r.parent.type === "rule" ? [r.parent] : []), ...round(r.parent)]);
  const met = [], limited = [];
  for (const sheet of late) {
    const css = postcss.parse(readFileSync(join(SRC, sheet), "utf8"));
    // Where a scope ends is not read here: what its rules are said of would be misread, so none may have an end.
    css.walkAtRules("scope", (at) => void (/(?:^|\))\s*to\s*\(/i.test(at.params) && limited.push(`${sheet}: @scope ${at.params}`)));
    css.walkRules((r) => {
      if (r.parent.type === "atrule" && /keyframes/.test(r.parent.name)) return;
      const sel = saidOf(r);
      if (!FINE.test(sel) && [r, ...round(r)].every(drawn)) met.push(`${sheet}: ${sel}`);
    });
  }
  assert.deepEqual(limited, [], "a late sheet's `@scope (…) to (…)`: say it with no end, or keep it in a sheet of main.tsx's");
  assert.deepEqual(met, [], "drawn on the first screen: its rule belongs in a sheet of main.tsx's");
});

test("a sheet that comes late is put in at its rank, by the code the page runs", () => {
  const { handler } = cascade().transform;
  const fail = { error: (m) => { throw new Error(m); } };
  assert.equal(handler.call(fail, "x", "/src/a.ts"), null, "that helper alone");
  assert.throws(() => handler.call(fail, "document.body.append(link)", "\0vite/preload-helper.js"), /would lose its place/, "a Vite that puts sheets in another way fails the build");
  const { code } = handler.call(fail, "document.head.appendChild(link);", "\0vite/preload-helper.js");
  const head = [];
  const link = (href, rel = "stylesheet") => ({ href, rel, before(l) { head.splice(head.indexOf(this), 0, l); } });
  const document = { head: { appendChild: (l) => head.push(l) }, querySelectorAll: () => head.filter((l) => l.rel === "stylesheet") };
  const put = (l) => new Function("link", "document", code)(l, document);
  head.push(link("/assets/s01-kit-aaaaaaaa.css"), link("/assets/s11-base-aaaaaaaa.css"), link("/assets/s17-last-aaaaaaaa.css"));
  for (const h of ["/assets/Board-aaaaaaaa.css", "/assets/s16-thread-aaaaaaaa.css", "/assets/s04-settings-aaaaaaaa.css", "/assets/NeedsYou-aaaaaaaa.css"]) put(link(h));
  put(link("/assets/boot-aaaaaaaa.js", "modulepreload"));
  assert.deepEqual(head.map((l) => /assets\/(\w+)/.exec(l.href)[1]), ["s01", "s04", "s11", "s16", "s17", "Board", "NeedsYou", "boot"]);
});

test("index.html links the sheets by rank, whatever order the scripts name them in", () => {
  const tag = (n) => `<link rel="stylesheet" crossorigin href="/assets/${n}-aaaaaaaa.css">`;
  const out = cascade().transformIndexHtml.handler(`<head>${tag("s11-base")}${tag("index")}<style>x</style>${tag("s01-kit")}</head>`);
  assert.equal(out, `<head>${tag("s01-kit")}${tag("s11-base")}<style>x</style>${tag("index")}</head>`);
});

test("a built script's static imports, never its dynamic ones", () => {
  assert.deepEqual(staticImports('import{a as b}from"./vendor-x.js";import"./side-y.js";import c,{d}from"./boot-z.js";export{e}from"./re-w.js";const l=()=>import("./later-v.js");'), ["./vendor-x.js", "./side-y.js", "./boot-z.js", "./re-w.js"]);
});

test("built: the first screen's files and bytes are within budget, its sheets in order", (t) => {
  const dist = join(APP, "dist");
  if (!existsSync(join(dist, "index.html"))) return t.skip("no dist");
  const got = bootGraph(dist);
  const said = `${got.files} files, js ${Math.round(got.jsRaw / 1000)} KB, css ${Math.round(got.cssRaw / 1000)} KB (node tools/boot-graph.mjs --modules says what is in them)`;
  assert.ok(got.files <= 40, said);
  assert.ok(got.jsRaw + got.cssRaw <= BUDGET, said);
  const ranks = got.css.map((f) => rankOf(`/${f.file}`));
  assert.deepEqual(ranks, [...ranks].sort((a, b) => a - b), got.css.map((f) => f.file).join(", "));
  // Every sheet of a run is in it, whichever screen it comes with: one file a run.
  const runs = readdirSync(join(dist, "assets")).filter((f) => /^s\d\d-.*\.css$/.test(f));
  assert.equal(runs.length, CASCADE.length, runs.join(", "));
});

const notLoaded = (file) => new TypeError(`Failed to fetch dynamically imported module: https://app.pill.link/assets/${file}`);

test("the file in front of a Chinese is named as its words are, and no other is", () => {
  const named = (facadeModuleId) => chunkFileNames({ facadeModuleId });
  assert.equal(named(join(SRC, "i18n/catalogs/zh-CN/index.ts")), "assets/i18n-zh-CN-[hash].js");
  assert.equal(named("C:\\app\\src\\i18n\\catalogs\\zh-TW\\index.ts"), "assets/i18n-zh-TW-[hash].js");
  assert.equal(named(join(SRC, "settings/integrations/said/zh-TW.ts")), "assets/i18n-zh-TW-integrations-[hash].js");
  for (const other of [null, undefined, join(SRC, "settings/Settings.tsx"), join(APP, "node_modules/player/i18n/zh-CN.js")]) assert.equal(named(other), "assets/[name]-[hash].js");
});

test("built: whichever file of a Chinese does not load, it is known for one, so the page is not loaded again", (t) => {
  const assets = join(APP, "dist/assets");
  if (!existsSync(assets)) return t.skip("no dist");
  const files = readdirSync(assets).filter((f) => f.endsWith(".js"));
  const words = files.filter((f) => /^i18n-zh-/.test(f));
  for (const l of ["zh-CN", "zh-TW"]) for (const of of [`i18n-${l}-`, `i18n-${l}-integrations-`]) assert.ok(words.some((f) => f.startsWith(of)), of);
  // A browser names the file `import()` asked for, whichever of those behind it did not come.
  const asked = new Set(files.flatMap((f) => [...readFileSync(join(assets, f), "utf8").matchAll(/\bimport\([`"']\.\/([^`"']+\.js)[`"']\)/g)].map((m) => m[1])));
  const leads = [...asked].filter((f) => words.includes(f) || staticImports(readFileSync(join(assets, f), "utf8")).some((s) => words.includes(s.slice(2))));
  assert.ok(leads.length >= 4, leads.join(", "));
  assert.deepEqual(leads.filter((f) => !catalogFailed(notLoaded(f))), []);
});
