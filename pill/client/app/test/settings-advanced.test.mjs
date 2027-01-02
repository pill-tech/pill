// Settings' Advanced parts (`token_efficiency_settings_ui`): the numbers each choice offers and how one is said, a saved
// value no preset names kept, what the hub's rows read as with nothing set, a role's change, which harness has a prompt
// cache to set, and what the search of Settings finds and opens. The pages themselves on a real hub, in Chrome:
// settings-advanced-live.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const source = (path) => asEnglish(readFileSync(resolve(HERE, "../src", path), "utf8"));
const proto = (path) => readFileSync(resolve(HERE, "../../../crates/proto/src", path), "utf8");
/** `rows.rs` and the files of its modules (`rows/`), as one text. */
const protoRows = () => ["rows.rs", ...readdirSync(resolve(HERE, "../../../crates/proto/src/rows")).sort().map((f) => `rows/${f}`)].map(proto).join("\n");
const [A, F] = await loadMany(["settings/advancedWords", "settings/findSettings"]);
const C = await load("thread/promptCache", { "../kit/Toast": "const toast = () => 'said';", "../shell/sendSaid": "const sendSaid = (...a) => (globalThis.__sent = a);" });
const names = (presets, saved) => A.presetOptions(presets, saved).map((o) => o.name);

test("each choice of numbers: its presets with their unit, and what 0 means where it has a meaning", () => {
  assert.deepEqual(names(A.IDLE_LEAD, 30_000), ["15 s", "30 s", "1 min", "2 min", "3 min"]);
  assert.deepEqual(names(A.IDLE_LEAST, 30_000), ["10k tokens", "30k tokens", "50k tokens", "80k tokens", "120k tokens"]);
  assert.deepEqual(names(A.COALESCE, 180), ["30 s", "1 min", "3 min", "5 min", "10 min"]);
  assert.deepEqual(names(A.EMPTY_BACKOFF, 15), ["Off", "5 min", "15 min", "30 min", "1 h"]);
  assert.deepEqual(names(A.DEBOUNCE, 30), ["After 15 min", "After 30 min", "After 1 h", "After 2 h", "At next review"]);
  assert.deepEqual(names(A.WARM_OVER, 40_000), ["20k tokens", "40k tokens", "60k tokens", "80k tokens", "120k tokens"]);
  assert.deepEqual(names(A.ROTATE_REVIEW, 120_000), ["80k tokens", "120k tokens", "160k tokens", "200k tokens", "No limit"]);
  assert.deepEqual(names(A.ROTATE_ROLE, 0), ["Never", "120k tokens", "150k tokens", "200k tokens", "300k tokens"]);
});

test("a saved value no preset names is offered in its place by size, said exactly", () => {
  assert.deepEqual(names(A.IDLE_LEAD, 90_000), ["15 s", "30 s", "1 min", "1 min 30 s", "2 min", "3 min"]);
  assert.deepEqual(names(A.IDLE_LEAD, 10_500)[0], "10.5 s");
  assert.deepEqual(names(A.IDLE_LEAST, 12_345)[1], "12,345 tokens");
  assert.deepEqual(names(A.DEBOUNCE, 180), ["After 15 min", "After 30 min", "After 1 h", "After 2 h", "After 3 h", "At next review"]);
  assert.deepEqual(names(A.ROTATE_REVIEW, 1_000_000).slice(-2), ["1M tokens", "No limit"]);
  assert.equal(A.tokensWord(1_500_000), "1500k", "no whole million: never rounded");
  assert.deepEqual(A.presetOptions(A.COALESCE, 45)[1], { value: "45", name: "45 s" });
});

test("the choices of words are the hub's own, each of them and no other", () => {
  const rows = protoRows();
  /** The variants of an enum of `rows.rs`, as it writes them (`snake_case`). */
  const variants = (name) => {
    const at = rows.indexOf(`pub enum ${name} {`);
    assert.ok(at > 0, name);
    assert.match(rows.slice(rows.lastIndexOf("\n\n", at), at), /#\[serde\(rename_all = "snake_case"\)\]/, name);
    const body = rows.slice(at, rows.indexOf("\n}", at));
    return [...body.matchAll(/^ {4}([A-Z]\w*)\b/gm)].map((m) => m[1].replace(/(?!^)([A-Z])/g, "_$1").toLowerCase());
  };
  const values = (options) => options.map((o) => o.value);
  assert.deepEqual(values(A.STALE_WAKES), variants("StaleIdleWakeMode"));
  assert.deepEqual(values(A.IDLE_MODES), variants("IdleCompactMode"));
  // A lifetime is written by hand (`5m`, `1h`): "" is none, sent as `clear` or null.
  const ttl = rows.slice(rows.indexOf("pub enum PromptCacheTtl {"), rows.indexOf("\n}", rows.indexOf("pub enum PromptCacheTtl {")));
  assert.deepEqual(values(A.CACHE_TTLS).filter(Boolean).sort(), [...ttl.matchAll(/rename = "([^"]+)"/g)].map((m) => m[1]).sort());
  assert.equal(A.checkInPolicyOf({ stale_work_idle_wakes: "off" }).stale, "overlap_only", "one the hub never writes");
});

test("nothing set reads as the hub's own defaults, and is not sent as if it were set", () => {
  assert.deepEqual(A.idleCompactOf(undefined), { mode: "off" });
  assert.deepEqual(A.idleCompactOf({ mode: "waiting", lead_ms: 90_000 }), { mode: "waiting", lead_ms: 90_000 });
  assert.deepEqual([A.IDLE_LEAD_DEFAULT, A.IDLE_LEAST_DEFAULT], [30_000, 30_000]);
  assert.deepEqual(A.checkInPolicyOf(undefined), { micro: true, coalesce: 180, route: true, backoff: 15, stale: "overlap_only" });
  assert.deepEqual(A.checkInPolicyOf({ micro_check_ins: false, event_coalesce_secs: 0, route_item_events_to_owner: false, empty_micro_backoff_mins: 0, stale_work_idle_wakes: "all" }), { micro: false, coalesce: 30, route: false, backoff: 0, stale: "all" });
  assert.deepEqual(A.reviewTuningOf(null), { debounce: 30, warm: true, warmOver: 40_000, rotate: 120_000 });
  assert.deepEqual(A.reviewTuningOf({ incremental_debounce_mins: 0, warm_compact: false, max_context_tokens: 0 }), { debounce: 0, warm: false, warmOver: 40_000, rotate: 0 });
  // The numbers are the hub's (rows.rs and its modules, wiki.rs), read here so one changed there is changed here.
  const rows = protoRows();
  const wiki = proto("wiki.rs");
  const is = (src, name, n) => assert.equal(Number(new RegExp(`const ${name}: \\w+ = ([\\d_]+);`).exec(src)?.[1].replace(/_/g, "")), n, name);
  is(rows, "DEFAULT_LEAD_MS", 30_000);
  is(rows, "DEFAULT_MIN_TOKENS", 30_000);
  is(rows, "DEFAULT_EVENT_COALESCE_SECS", 180);
  is(rows, "EVENT_COALESCE_SECS_LEAST", 30);
  is(rows, "DEFAULT_EMPTY_MICRO_BACKOFF_MINS", 15);
  is(wiki, "DEFAULT_WIKI_INCREMENTAL_DEBOUNCE_MINS", 30);
  is(wiki, "DEFAULT_WIKI_WARM_COMPACT_OVER", 40_000);
  is(wiki, "DEFAULT_WIKI_REVIEW_MAX_CONTEXT_TOKENS", 120_000);
});

test("a role's Advanced: said shut only where it is not as usual; its change names what is set and clears what is emptied", () => {
  assert.equal(A.roleAdvancedSays("", 0), "");
  assert.equal(A.roleAdvancedSays("1h", 150_000), "Cache 1h · Fresh over 150k");
  assert.equal(A.roleAdvancedSays("", 150_000), "Fresh over 150k");
  assert.equal(A.roleAdvancedSays("5m", 0), "Cache 5m");
  assert.deepEqual(A.roleAdvancedChange({}, "", 0), { set: {}, clear: [] });
  assert.deepEqual(A.roleAdvancedChange({}, "1h", 45_000), { set: { prompt_cache_ttl: "1h", auto_rotate_over: 45_000 }, clear: [] });
  assert.deepEqual(A.roleAdvancedChange({ prompt_cache_ttl: "1h", auto_rotate_over: 45_000 }, "1h", 45_000), { set: {}, clear: [] }, "what stays is not sent");
  assert.deepEqual(A.roleAdvancedChange({ prompt_cache_ttl: "1h", auto_rotate_over: 45_000 }, "", 0), { set: {}, clear: ["prompt_cache_ttl", "auto_rotate_over"] });
});

test("which harness a role or a thread runs on: its own pick, its model's row, else what comes after it", () => {
  const row = { harness: "claude-code", model: "claude-opus-5-6" };
  const index = { byKey: new Map(), byModel: new Map([[row.model, row]]) };
  const start = { model: "gpt-6-sol", harness: "codex" };
  const on = (...picks) => C.runsOnHarness(index, ...picks);
  assert.equal(on(C.pickOf({ harness: "claude-code", model: "" }), start), "claude-code");
  assert.equal(on(C.pickOf({ harness: "codex", model: "claude-opus-5-6" })), "codex", "its own harness over its model's");
  assert.equal(on(C.pickOf({ model: "claude-opus-5-6" }), start), "claude-code", "by its model's row");
  assert.equal(on(C.pickOf({}), C.pickOf(null), start), "codex", "nothing of its own: what new work starts on");
  assert.equal(on(C.pickOf(null), null), null);
  assert.equal(C.automaticWord(""), "Automatic");
  assert.equal(C.automaticWord("1h"), "Automatic (1 hour)");
  assert.equal(C.automaticWord("5m"), "Automatic (5 minutes)");
  C.setPromptCacheSaid("thr_1", "", "Automatic");
  assert.deepEqual(globalThis.__sent.slice(0, 2), ["thread.set_prompt_cache_ttl", { thread: "thr_1", prompt_cache_ttl: null }], "always said: null, never left out");
});

const system = [{ scope: "workspace", tab: "System", name: "Auto-compact idle threads" }];
const project = [{ scope: "project", tab: "Project", name: "Hive check-in" }, { scope: "project", tab: "Project", name: "Wiki" }];

test("the search finds Agents' Advanced rows only where the hub offers them and names the setting", () => {
  const found = (list, on) => F.agentsFinds(list, on).filter((f) => f.adv).map((f) => f.name);
  assert.deepEqual(found(system, true), ["Auto-compact idle threads", "Time before cache expires", "Minimum context"]);
  assert.deepEqual(found(system, false), [], "not offered");
  assert.deepEqual(found([], true), [], "a hub whose record does not name it");
  for (const f of F.agentsFinds(system, true)) assert.deepEqual([f.adv, f.path], [A.AGENTS_ADVANCED, []]);
  assert.ok(F.generalFinds(system).every((f) => !f.adv), "General has none");
  // A row drawn only while compaction is on lands on the choice that turns it on.
  assert.equal(F.agentsFinds(system, true).find((f) => f.name === "Minimum context").or, "Auto-compact idle threads");
});

test("the search finds a project's Advanced rows on its own page, each section's where it is drawn", () => {
  const all = F.projectFinds(project, "prj_1", true);
  assert.equal(all.length, 9);
  assert.ok(all.every((f) => f.path.length === 1 && f.path[0] === "prj_1"));
  assert.deepEqual([...new Set(all.map((f) => f.adv))], ["pj-hc-adv", "pj-wr-adv"]);
  assert.deepEqual(F.projectFinds(project, "prj_1", false), [], "not offered");
  assert.deepEqual(F.projectFinds(project, "", true), [], "no project in view");
  assert.deepEqual([...new Set(F.projectFinds(project.slice(1), "prj_1", true).map((f) => f.adv))], ["pj-wr-adv"]);
  const hits = (q) => all.filter((f) => F.wordsFound(`${f.name} ${f.words}`, q)).map((f) => f.name);
  // By what each was called, and by the hub's word for it.
  for (const [q, name] of [
    ["micro", "Check in on events"], ["coalescing", "Batch events for"], ["debounce events", "Batch events for"], ["item events", "Reuse the task's Hive thread"], ["coordinator", "Reuse the task's Hive thread"],
    ["backoff", "Pause after empty check-ins"], ["stale-work", "Wake idle threads for"], ["watch-path", "Refresh outdated pages"], ["refresh debounce", "Refresh outdated pages"],
    ["while warm", "Compact after review"], ["warm threshold", "Compact when over"], ["rotate", "Fresh discussion over"],
  ]) assert.deepEqual(hits(q), [name], q);
  // One drawn only with reviews on a schedule lands on the switch that is always there.
  assert.equal(all.find((f) => f.name === "Refresh outdated pages").or, "Compact after review");
  // Every find's name, and the row it falls back to, is a row the page draws by that very name.
  const drawn = source("settings/ProjectParts.tsx") + source("settings/Settings.tsx");
  for (const f of [...all, ...A.AGENTS_ADVANCED_FINDS]) for (const n of [f.name, f.or].filter(Boolean)) assert.ok(drawn.includes(`name="${n}"`), n);
});

test("every Advanced part waits for the hub's word", () => {
  const gate = 'hasFeature("token_efficiency_settings_ui")';
  const settings = source("settings/Settings.tsx");
  const parts = source("settings/ProjectParts.tsx");
  assert.match(settings, /<Show when=\{hasFeature\("token_efficiency_settings_ui"\) && drawn\(\)\.autoCompactIdle\}>\s*<AgentsAdvanced \/>/);
  assert.match(parts, /<Show when=\{hasFeature\("token_efficiency_settings_ui"\)\}>\s*<CheckInAdvanced /);
  assert.match(parts, /<Show when=\{hasFeature\("token_efficiency_settings_ui"\)\}>\s*<ReviewAdvanced /);
  for (const [src, tag] of [[settings, "<AgentsAdvanced"], [parts, "<CheckInAdvanced"], [parts, "<ReviewAdvanced"], [source("thread/Thread.tsx"), "<PromptCacheItems"]]) assert.equal(src.split(tag).length, 2, `${tag} is drawn in one place`);
  assert.ok(source("roles/Roles.tsx").includes(`const advanced = () => ${gate};`));
  assert.match(source("roles/Roles.tsx"), /<Show when=\{advanced\(\)\}>\s*<Advanced /);
  assert.ok(source("thread/Thread.tsx").includes(`const cacheOffered = () => ${gate} && !settled();`));
  assert.match(source("thread/Thread.tsx"), /<Show when=\{caches\(\)\}>\s*<PromptCacheItems /);
});

test("in Settings Advanced is a row among its section's; a role's page and sheet keep the pill", () => {
  for (const f of ["settings/Settings.tsx", "settings/ProjectParts.tsx"]) {
    assert.match(source(f), /<AdvancedRow /, f);
    assert.doesNotMatch(source(f), /<Advanced /, f);
  }
  for (const f of ["roles/Roles.tsx", "roles/RolePage.tsx"]) {
    assert.match(source(f), /<Advanced /, f);
    assert.doesNotMatch(source(f), /<AdvancedRow /, f);
  }
});

test("a find opens its Advanced part and looks for its row only as the move is made, never on a page that holds it back", () => {
  const settings = source("settings/Settings.tsx");
  const find = settings.slice(settings.indexOf("const openFind ="), settings.indexOf("const search = ("));
  const taken = find.slice(find.indexOf("open(area, f.path, () => {"), find.indexOf("    });\n"));
  for (const w of ["openAdvanced(f.adv ?? null);", "f.run?.();", "reveal(key, "]) {
    assert.ok(taken.includes(w), w);
    assert.equal(find.split(w).length, 2, `${w} once`);
  }
});

test("a value just sent: drawn until the row holds it, what the next change is built on at once, let go when refused", async () => {
  // Read as it is built: Solid's client build, as features.test.mjs has it.
  const solid = resolve(dirname(fileURLToPath(import.meta.resolve("solid-js"))), "solid.js");
  const { createRoot, createSignal, flush } = await import(solid);
  const { useSent } = await load("settings/Advanced", { "solid-js": `import { Show, createEffect, createSignal, untrack } from ${JSON.stringify(new URL(`file://${solid}`).href)};`, "../ui": "const Ic = null;" });
  createRoot((dispose) => {
    const [row, setRow] = createSignal({ rev: 5, v: "row" });
    const held = useSent(() => row().v, () => row().rev);
    const first = held.put("one");
    assert.equal(held.latest(), "one", "in the very moment it was sent");
    flush();
    assert.equal(held.value(), "one");
    const second = held.put("two");
    first(6);
    flush();
    assert.equal(held.value(), "two", "an earlier answer never takes the newest off");
    setRow({ rev: 6, v: "one" });
    flush();
    assert.equal(held.value(), "two", "nor its echo");
    second(7);
    flush();
    assert.equal(held.value(), "two", "answered, its row not here yet");
    setRow({ rev: 7, v: "two" });
    flush();
    setRow({ rev: 8, v: "elsewhere" });
    flush();
    assert.equal(held.value(), "elsewhere", "the row speaks again");
    assert.equal(held.latest(), "elsewhere");
    const refused = held.put("three");
    refused(null);
    flush();
    assert.deepEqual([held.value(), held.latest()], ["elsewhere", "elsewhere"], "refused: as it was");
    dispose();
  });
});
