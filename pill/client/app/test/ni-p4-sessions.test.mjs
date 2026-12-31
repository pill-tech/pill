// NI-P4 (waves/active #32330, Lane A): a metered integration session's chrome pill, live preview and screenshot strip.
// The rules are pure (`thread/liveSession.ts`) and read here as they are; the parts that draw them are held to their
// words and their wiring by their source; the wire (`@pill/sync`) by its frames. Runs with no page and no hub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(HERE, "../src");
const PILL = resolve(HERE, "../../..");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));
/** The live session's store and its preview, read as one: what a check says of it holds in both. */
const liveSource = () => `${source("thread/sessionStore.ts")}\n${source("thread/LiveSessionPreview.tsx")}`;
const sync = (path) => readFileSync(resolve(PILL, "client/sync", path), "utf8");
const code = (text) => text.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:])\/\/.*$/gm, "$1");

const L = await load("thread/liveSession");

const UI = ["shell/SessionChromePill.tsx", "shell/session-chrome-pill.css", "thread/LiveSessionPreview.tsx", "thread/sessionStore.ts", "thread/SessionScreenshotStrip.tsx", "thread/session-strip.css", "thread/liveSession.ts", "demo/sessionFixtures.ts"];
const MIN = 60_000;
const NOW = 1_797_700_000_000;
const s = (id, kind, more = {}) => ({ id, kind, state: "active", started_at: NOW - 6 * MIN, ...more });

// ── The strict non-goal ──────────────────────────────────────────────────────────────────────────────────────────────

test("zero AppDrop anywhere in Run Cloud's plugin or NI-P4's UI", () => {
  const files = UI.map((p) => resolve(SRC, p));
  files.push(resolve(SRC, "thread/CuaPreview.tsx"), resolve(SRC, "thread/cua-preview.css"));
  const plugin = resolve(PILL, "plugins/integrations/run-cloud");
  const walk = (dir) => (existsSync(dir) ? readdirSync(dir).flatMap((f) => (statSync(join(dir, f)).isDirectory() ? walk(join(dir, f)) : [join(dir, f)])) : []);
  files.push(...walk(plugin));
  const skill = resolve(PILL, "skills/run-cloud");
  files.push(...walk(skill));
  for (const f of files) assert.doesNotMatch(readFileSync(f, "utf8"), /app\s*-?\s*drop/i, f);
});

// ── The wire ─────────────────────────────────────────────────────────────────────────────────────────────────────────

test("the sync package knows the session rows, the live frame, the frames read and the stop kept off the disk", () => {
  const frames = sync("src/frames.ts");
  assert.match(frames, /open: \[[^\]]*"integration_session"[,\]]/, "an Open collection kind, never a fourth collection");
  assert.match(frames, /export const COLLECTIONS: readonly Collection\[\] = \["core", "open", "threads"\];/);
  assert.match(frames, /integration_pip: \["session_id", "thread_id", "kind", "seq", "timestamp_ms", "mime_type", "width", "height", "data_base64", "last_action_label", "url"\]/);
  assert.match(frames, /integration_session_frames: \["req", "session_id", "frames", "live_url", "live_url_seq"\]/);
  assert.match(frames, /integration_session_live_url: \["session_id", "thread_id", "seq", "live_url"\]/);
  assert.match(frames, /what: "integration_session_frames"; session_id: string; limit\?: number/);
  assert.match(frames, /"search_kind", "session_id", "refresh_live_url"[,\]]/, "the get's fields name the session, and the ask for a fresh live view");
  assert.match(sync("src/engine.ts"), /case "integration_pip":[\s\S]*?this\.post\(\{ op: "integration_pip", frame: pip \}\)/);
  assert.match(sync("src/engine.ts"), /case "integration_session_frames":/);
  assert.match(sync("src/client.ts"), /onIntegrationPip\(fn: \(frame: IntegrationPipFrameEvent\) => void\): \(\) => void/);
  assert.match(sync("src/client.ts"), /integrationSessionFrames\(session_id: string, limit\?: number, opts: \{ refresh_live_url\?: boolean \} = \{\}\)/);
  assert.match(sync("src/disk.ts"), /const KEPT_OFF: readonly string\[\] = \[[^\]]*\n  "integration\.session_stop",\n[^\]]*\];/, "never written to the outbox");
  assert.match(sync("src/index.ts"), /IntegrationSessionRow/);
  const app = source("sync.ts");
  for (const fn of ["onIntegrationPip", "readIntegrationSessionFrames", "stopIntegrationSession"]) assert.match(app, new RegExp(`export (async )?function ${fn}\\(`), fn);
  assert.match(app, /send\("integration\.session_stop", \{ session_id \}\)/);
  // One example of each frame, both ways, as the hub writes it (`client.rs`), read back by `frames.test.ts`.
  for (const f of ["client-get-integration_session_frames.json", "hub-integration_pip.json", "hub-integration_session_frames.json", "hub-integration_session_live_url.json"]) {
    const text = sync(`frames/${f}`);
    assert.ok(text.endsWith("}\n"), `${f} ends as the hub writes it`);
    JSON.parse(text);
  }
});

// ── The chrome's words: data, never prose ────────────────────────────────────────────────────────────────────────────

test("the chrome says the kind and a tabular timer: iOS Sim 6m, Cloud Browser 4m; never a vault (dec_01MABF7QFWH76ANC4TTM7CNTP8)", () => {
  const one = (row) => L.chromeSummary([row], NOW);
  assert.deepEqual(pick(one(s("a", "run_cloud_ios"))), { name: "iOS Sim", timer: "6m", action: "Stop" }, "one alone: never `1 iOS Sim`");
  assert.deepEqual(pick(one(s("a", "run_cloud_android"))), { name: "Android Sim", timer: "6m", action: "Stop" });
  assert.deepEqual(pick(one(s("b", "browser_use_cloud", { started_at: NOW - 4 * MIN - 5_000 }))), { name: "Cloud Browser", timer: "4m", action: "Stop" });
  // A vault is never on the chrome pill (it locks itself per its secret lease): alone, no pill; with others, not counted.
  assert.equal(one(s("v", "vault_unlock", { started_at: NOW - 18 * MIN, expires_at: NOW + 42 * MIN + 30_000 })), null, "a vault alone: no pill");
  const withVault = L.chromeSummary([s("a", "run_cloud_ios"), s("v", "vault_unlock", { started_at: NOW - 30 * MIN, expires_at: NOW + 42 * MIN })], NOW);
  assert.deepEqual([withVault.count, withVault.name, withVault.timer, withVault.single?.id], [1, "iOS Sim", "6m", "a"], "an iOS Sim and a vault: the iOS Sim alone");
  const many = L.chromeSummary([s("a", "run_cloud_ios"), s("b", "browser_use_cloud", { started_at: NOW - 4 * MIN }), s("d", "run_cloud_android", { started_at: NOW - 3 * MIN })], NOW);
  assert.deepEqual(pick(many), { name: "3 Live", timer: "6m", action: null }, "several: the oldest one's timer, the actions in the list");
  assert.deepEqual(L.chromeSessions([s("a", "run_cloud_ios"), s("v", "vault_unlock"), s("u", "future_kind"), s("b", "browser_use_cloud")]).map((x) => x.id), ["a", "u", "b"], "the paid cloud sessions and a newer kind, never a vault");
  assert.equal(L.isChromeSession({ kind: "vault_unlock" }), false);
  assert.equal(L.chromeSummary([], NOW), null, "nothing live, no pill");
  for (const [ms, w] of [[0, "0m"], [59_999, "0m"], [6 * MIN, "6m"], [59 * MIN, "59m"], [60 * MIN, "1h"], [64 * MIN, "1h 4m"], [-5, "0m"], [NaN, "0m"]]) assert.equal(L.spanWords(ms), w, String(ms));
  // Every word is a token: no sentence, no mid-dot, no status word the chrome does not need.
  const words = [L.KIND_NAME.run_cloud_ios, L.KIND_NAME.run_cloud_android, L.KIND_NAME.browser_use_cloud, L.KIND_NAME.vault_unlock, L.actionWord("vault_unlock"), L.actionWord("run_cloud_ios"), L.pendingWord("vault_unlock"), L.pendingWord("browser_use_cloud")];
  assert.deepEqual(words, ["iOS Sim", "Android Sim", "Cloud Browser", "Vault", "Lock", "Stop", "Locking", "Stopping"]);
  for (const w of words) assert.doesNotMatch(w, /[.·•]|\b(is|are|running|session)\b/i, w);
  assert.equal(L.kindName("future_kind"), "Session", "a newer kind is named plainly, never dropped");
});
const pick = (x) => ({ name: x.name, timer: x.timer, action: x.action });

test("several are named by what they are together, each with its kind's outline icon; Lock all only when all are vaults", () => {
  const k = (...kinds) => kinds.map((kind, i) => s(`s${i}`, kind));
  const name = (...kinds) => L.summaryName(k(...kinds));
  assert.equal(name("run_cloud_ios"), "iOS Sim");
  assert.equal(name("run_cloud_android"), "Android Sim");
  assert.equal(name("browser_use_cloud"), "Cloud Browser");
  assert.equal(name("vault_unlock"), "Vault");
  assert.equal(name("future_kind"), "Session");
  assert.equal(name("run_cloud_ios", "run_cloud_ios"), "2 iOS Sims");
  assert.equal(name("run_cloud_android", "run_cloud_android", "run_cloud_android"), "3 Android Sims");
  assert.equal(name("run_cloud_ios", "run_cloud_android"), "2 Devices", "phones of both kinds");
  assert.equal(name("browser_use_cloud", "browser_use_cloud"), "2 Browsers");
  assert.equal(name("vault_unlock", "vault_unlock"), "2 Vaults");
  assert.equal(name("run_cloud_ios", "browser_use_cloud", "vault_unlock"), "3 Live", "a mix");
  assert.equal(name("run_cloud_ios", "run_cloud_ios", "run_cloud_android", "browser_use_cloud", "vault_unlock"), "5 Live");
  assert.equal(name("future_kind", "future_kind"), "2 Live", "a kind this client does not know has no plural of its own");
  assert.equal(L.summaryName([]), "");
  const many = L.chromeSummary(k("run_cloud_ios", "run_cloud_ios"), NOW);
  assert.deepEqual([many.name, many.icon, many.bulk, many.bulkPending], ["2 iOS Sims", "i-phone", "Stop all", "Stopping"]);
  // Icons: a phone, a globe, a lock, a cloud; several of one sort keep it, a mix is the layers.
  assert.deepEqual(["run_cloud_ios", "run_cloud_android", "browser_use_cloud", "vault_unlock", "future_kind"].map(L.sessionKindIcon), ["i-phone", "i-phone", "i-globe", "i-lock", "i-cloud"]);
  assert.equal(L.summaryIcon(k("run_cloud_ios", "run_cloud_android")), "i-phone", "all devices");
  assert.equal(L.summaryIcon(k("browser_use_cloud", "browser_use_cloud")), "i-globe");
  assert.equal(L.summaryIcon(k("vault_unlock", "vault_unlock")), "i-lock");
  assert.equal(L.summaryIcon(k("run_cloud_ios", "vault_unlock")), "i-layers");
  assert.equal(L.summaryIcon(k("future_kind", "future_kind")), "i-layers");
  assert.equal(L.summaryIcon(k("future_kind")), "i-cloud");
  assert.deepEqual(L.bulkWords(k("vault_unlock", "vault_unlock")), { action: "Lock all", pending: "Locking" });
  assert.deepEqual(L.bulkWords(k("vault_unlock", "run_cloud_ios")), { action: "Stop all", pending: "Stopping" });
  // A row: its label, its kind's word and icon for the second line.
  const [row] = L.popRows([s("a", "browser_use_cloud", { label: "Checkout flow, US proxy" })], NOW);
  assert.deepEqual([row.name, row.kindWord, row.icon, row.timer], ["Checkout flow, US proxy", "Cloud Browser", "i-globe", "6m"]);
  // Every kind's icon is in the sprite, drawn by the icon system (one line, one pill).
  const sprite = source("design/sprite.svg");
  for (const i of ["i-phone", "i-globe", "i-lock", "i-cloud", "i-layers"]) assert.ok(sprite.includes(`<symbol id="${i}" viewBox="0 0 24 24">`), i);
  // The stand-in has every scenario the sign-off sheet draws.
  const fx = source("demo/sessionFixtures.ts");
  assert.match(fx, /export const SCENARIOS = \["ios", "android", "browser", "vault", "unknown", "multi", "two", "ipad", "two_ios", "multi_devices_4", "ios_vault", "ios_browser", "win", "mac", "linux", "linux_169", "sbx_android", "win_connecting", "win_reconnecting", "win_frames", "win_control", "win_shared", "win_ios", "two_win", "none"\] as const;/);
});

test("one quiet capsule, the whole of it one target: no Stop on its face (kept in the thread), inset focus, no View buttons, rows whose body opens the thread", () => {
  const p = code(source("shell/SessionChromePill.tsx"));
  const css = code(source("shell/session-chrome-pill.css"));
  // No outer `.btn` pill anywhere in the chrome pill, and no View button per row.
  assert.doesNotMatch(p, /class="btn\b|\bbtn scp|scp-v\b|>\s*View\s*</);
  assert.match(p, /<Ic i=\{summary\(\)!\.icon\} class="ic scp-i" \/>/, "the kind's icon leads");
  assert.match(p, /<Ic i="i-down" class="ic scp-chev" \/>/, "a chevron on the list's trigger");
  // The owner (#38702): no Stop on the pill in any place; it is kept in the thread, and in the list of several.
  assert.doesNotMatch(p, /scp-x\b|stopSession\(one\(\)\)/);
  assert.match(p, /<div class="scp" data-at=\{props\.at\} role="group" aria-label="Live sessions">\s*<Show\s+when=\{s\(\)\.count > 1 \|\| !s\(\)\.single\?\.thread_id\}[^]*?<\/Popover>\s*<\/Show>\s*<\/div>/, "the body alone in the capsule");
  assert.match(p, /<Show when=\{s\(\)\.count > 1\}>\s*<div class="scp-foot">/, "one alone (no thread) has no Stop all");
  // A row's body is a button of its own beside its action (never nested), or a plain box when it has no thread.
  assert.match(p, /<Show when=\{r\(\)\.thread\} fallback=\{<div class="scp-go scp-static">\{meta\(\)\}<\/div>\}>\s*<button type="button" class="scp-go"/);
  assert.match(p, /class="scp-row-x"/);
  assert.match(p, /<span class="scp-k">\{r\(\)\.kindWord\}<\/span>\s*<span class="scp-t num">\{r\(\)\.timer\}<\/span>/, "kind then timer, a gap between, no dot");
  assert.match(p, /\{s\(\)\.pending \? s\(\)\.bulkPending : s\(\)\.bulk\}/, "Stop all or Lock all");
  // The capsule: a flat tone step (the control's ground, no hairline round it), the tap's height, round; nothing lifted
  // in flow (#51430, anti-boxy rule).
  assert.match(css, /\.scp\{[^}]*height:var\(--u-tap,32px\);overflow:hidden;border:0;border-radius:var\(--u-r-pill,999px\);background:var\(--u-control-g,var\(--control-g\)\)/);
  assert.doesNotMatch(css, /\.scp(\[data-at="head"\] \.scp-b::before)?\{[^}]*border:1px/, "never a hairline round the capsule, drawn or not");
  assert.doesNotMatch(css.match(/\.scp\{[^}]*\}/)[0], /box-shadow/);
  assert.doesNotMatch(css.replace(/scp-row-x/g, ""), /scp-x/, "no action on the capsule's face");
  assert.match(css, /\.scp-b:focus-visible\{outline:2px solid var\(--u-text,var\(--text\)\);outline-offset:-2px\}/, "inset: the capsule's overflow never clips a focus ring");
  assert.match(css, /\.scp-go:focus-visible,\.scp-row-x:focus-visible,\.scp-all:focus-visible\{[^}]*outline-offset:-2px\}/);
  assert.doesNotMatch(css.match(/\.scp-t\{[^}]*\}/)[0], /border/, "no hairline between the name and the timer");
  assert.match(css, /\.scp-f\{[^}]*background:transparent;color:var\(--u-fault,var\(--fault\)\)/, "Failed is one word in the fault's colour");
  assert.match(css, /\.th>\.scp\[data-at="thread"\]\{[^}]*border:0;border-bottom:1px solid var\(--u-rule,var\(--line\)\);border-radius:0/, "a flat strip under a phone's thread head");
  assert.match(css, /\.scp-list\{[^}]*max-height:min\(320px,50dvh\);[^}]*overflow-y:auto;overscroll-behavior:contain/);
  assert.match(css, /@media \(prefers-reduced-motion:reduce\)\{\.scp \.scp-chev\{transition:none\}\}/);
});

test("Step 4 (#38702): a muted Stopping in the timer's place; no vault on the chrome pill; a header's capsule clear of a 44px bar", () => {
  const p = code(source("shell/SessionChromePill.tsx"));
  const css = code(source("shell/session-chrome-pill.css"));
  // Stopping: the owner's choice, said where the timer was, the capsule still a live target; read out too.
  assert.match(p, /<Show when=\{summary\(\)!\.pending\} fallback=\{<span class="scp-t num">\{summary\(\)!\.timer\}<\/span>\}>\s*<span class="scp-t scp-p">\{onItsWay\(summary\(\)!\)\}<\/span>/);
  assert.match(p, /return saidTogether\(s\.name, s\.pending \? onItsWay\(s\) : s\.timer, failed\);/);
  assert.match(p, /const onItsWay = \(s: NonNullable<ReturnType<typeof summary>>\) => \(s\.single \? pendingWord\(s\.single\.kind\) : s\.bulkPending\);/);
  assert.ok(p.indexOf("const onItsWay") < p.indexOf("const spoken"), "declared before what reads it");
  assert.doesNotMatch(css, /\.scp[^{]*\[aria-busy|\.scp\{[^}]*opacity/, "the capsule never dimmed while it stops");
  // No vault: both the slots and the header's host say the chrome's sessions alone.
  assert.match(p, /const live = createMemo\(\(\) => chromeSessions\(props\.at === "thread" && props\.thread \? all\(\)\.filter\(\(s\) => s\.thread_id !== props\.thread\) : all\(\)\)/);
  assert.match(p, /export function SessionChromeHost\(\): JSX\.Element \{\s*const all = useLiveSessions\(\);\s*(?:\/\/[^\n]*)?\s*const live = createMemo\(\(\) => chromeSessions\(all\(\)\)/);
  assert.doesNotMatch(p, /\bLock\b|Lock all|Vault/, "no Lock on the chrome pill's face or list words");
  const fx = source("demo/sessionFixtures.ts");
  const scenario = (name) => fx.slice(fx.indexOf(`case "${name}":`), fx.indexOf("break;", fx.indexOf(`case "${name}":`)));
  for (const name of ["multi", "multi_devices_4"]) assert.doesNotMatch(scenario(name), /vault\(/, `${name}: the paid cloud sessions alone`);
  assert.match(scenario("multi_devices_4"), /browser2\(other\);/, "5 Live: two browsers");
  // A header: the desktop's capsule the header's own 32, a finger's press the bar's 44 with the capsule drawn 32 inside.
  assert.match(css, /\.scp\[data-at="head"\]\{height:var\(--u-tap,32px\)\}/);
  assert.match(css, /@media \(pointer:coarse\)\{\s*\.scp\[data-at="head"\]\{height:var\(--u-tap,44px\);border:0;background:transparent;overflow:visible\}/);
  assert.match(css, /\.scp\[data-at="head"\] \.scp-b::before\{content:"";position:absolute;inset:6px 0;border:0;border-radius:var\(--u-r-pill,999px\);background:var\(--u-control-g,var\(--control-g\)\);pointer-events:none;z-index:0\}/);
  assert.match(css, /\.scp\[data-at="head"\] \.scp-b:focus-visible::before\{outline:2px solid var\(--u-text,var\(--text\)\);outline-offset:-2px\}/);
  // Review 1 M2, M3, M4.
  const hover = css.indexOf(".scp-pop :is(.scp-row-x,.scp-all):hover{");
  const off = css.indexOf('.scp-pop :is(.scp-row-x,.scp-all)[aria-disabled="true"]:hover{background:transparent;color:var(--u-text-2,var(--text-2))}');
  assert.ok(hover >= 0 && off > hover, "an action on its way takes no hover, after the hover so it wins");
  assert.match(css, /\.bd \.upop\.scp-pop\{border:0\}/, "lifted by its shadow alone");
  assert.match(css, /\.scp-foot\{[^}]*padding-block:6px 2px;padding-inline:8px 4px;/, "logical padding");
});

test("the sidebar's Health is one icon inline beside the member: red on a fault, its words in its title and label, and Low bandwidth alone said beside it", () => {
  const side = source("shell/Sidebar.tsx");
  const foot = side.slice(side.indexOf("export function Foot()"));
  // The one state that can hold for hours (design/low-bandwidth-mode, 4): in the mark's own button, never a row above the member.
  assert.equal((foot.match(/fw2/g) ?? []).length, 1);
  assert.match(foot, /<Show when=\{low\(\)\}>\{\(said\) => <span class="fw2">\{said\(\)\}<\/span>\}<\/Show>\s*<Ic i=\{updating\(\)/);
  assert.match(foot, /title=\{!well\(\) \? faultText\(\) : note\(\) \? note\(\)! : "All well"\}/);
  assert.match(foot, /aria-label=\{!well\(\) \? `Health: \$\{faultText\(\)\}` : note\(\) \? `Health: \$\{note\(\)!\}` : "Health: all well"\}/);
  assert.match(foot, /<Ic i=\{updating\(\) \? "i-dl" : "i-pulse"\} class=\{!well\(\) \? "ic fi" : undefined\} \/>/);
  const health = code(source("shell/health.css"));
  assert.match(health, /\.scr \.sft \.hm>\.ic\.fi\{fill:none\}/, "the pulse an outline, never a filled wedge");
  assert.match(health, /\.scr \.sft \.hm\.bad>\.fi,\.scr \.sft \.hm\.bad:hover>\.fi,\.scr \.sft \.hm\.bad\[aria-expanded=true\]>\.fi\{color:var\(--u-fault,var\(--fault\)\)\}/, "red, under a hover and open too");
  for (const f of ["design/board9c.css", "design/board9a.css", "design/screens.css", "shell/sync.css"]) assert.doesNotMatch(source(f), /fw2/, f);
  assert.match(source("App.tsx"), /bindSyncChrome\(\{ side, overlay: searching, footSays: \(\) => false \}\);/, "the header says the sync, once");
});

test("a press shows Stopping or Locking at once, and a stopping row stays shown until the hub lets it go", () => {
  const pending = new Set(["a"]);
  assert.equal(L.chromeSummary([s("a", "run_cloud_ios")], NOW, pending).pending, true);
  assert.equal(L.chromeSummary([s("a", "run_cloud_ios", { state: "stopping" })], NOW).pending, true);
  assert.deepEqual(L.popRows([s("a", "run_cloud_ios"), s("v", "vault_unlock", { thread_id: "thr_1" }), s("b", "browser_use_cloud", { thread_id: "thr_1" })], NOW, pending).map((r) => [r.name, r.action, r.pending, r.thread]), [["iOS Sim", "Stop", true, null], ["Cloud Browser", "Stop", false, "thr_1"]], "a vault never in the list");
  const rows = [s("a", "run_cloud_ios"), s("b", "browser_use_cloud", { state: "stopping" }), s("c", "browser_use_cloud", { state: "stopped" }), s("d", "run_cloud_ios", { state: "reaped" }), s("e", "vault_unlock", { state: "teardown_failed" }), s("a", "run_cloud_ios")];
  assert.deepEqual(L.liveSessions(rows).map((r) => r.id), ["a", "b", "e"], "active, stopping and a failed stop, each once");
  assert.deepEqual(L.threadScreens([s("a", "run_cloud_ios", { thread_id: "t" }), s("v", "vault_unlock", { thread_id: "t" }), s("b", "browser_use_cloud", { thread_id: "u" })], "t").map((r) => r.id), ["a"], "a vault has no screen");
});

// ── Safety: https:// only, pictures of three types ───────────────────────────────────────────────────────────────────

test("only an https:// live view is linked; a frame draws only a PNG, JPEG or WebP", () => {
  assert.equal(L.safeLiveUrl("https://cloud.browser-use.com/live/7d1e"), "https://cloud.browser-use.com/live/7d1e");
  for (const bad of ["http://run.cloud/live", "javascript:alert(1)", "data:text/html,hi", "ws://127.0.0.1:9222/devtools", "wss://cdp.example.com", "https://user:pw@host.example", "", null, 7, "https://", " ftp://x"]) assert.equal(L.safeLiveUrl(bad), null, String(bad));
  assert.equal(L.safeLiveUrl("HTTPS://Example.com/a"), "https://example.com/a");
  assert.equal(L.frameSrc({ mime_type: "image/png", data_base64: "iVBORw0KGgo=" }), "data:image/png;base64,iVBORw0KGgo=");
  assert.equal(L.frameSrc({ mime_type: "image/svg+xml", data_base64: "PHN2Zz4=" }), null, "no SVG (it could carry script)");
  assert.equal(L.frameSrc({ mime_type: "image/png", data_base64: "a\"><script>" }), null);
  const f = L.shownFrame({ session_id: "ise_1", kind: "browser_use_cloud", seq: 3, timestamp_ms: NOW, mime_type: "image/webp", width: 1280, height: 800, data_base64: "UklGRg==", last_action_label: "Clicked \"Pricing\"", url: "http://insecure.example" });
  assert.equal(f.url, "", "a frame's page is kept only when https://");
  const tsx = code(liveSource());
  // The one frame: a provider's own viewer (`liveEmbedUrl`: Browser Use's, Run Cloud's), never anything else.
  for (const f of tsx.match(/<iframe[\s\S]*?\/>/g) ?? []) assert.match(f, /class="lsp-frame" src=\{src\}/, f);
  assert.match(tsx, /return liveEmbedUrl\(whole, opts\);/);
  assert.match(tsx, /target="_blank" rel="noopener noreferrer"/);
  assert.match(tsx, /safeLiveUrl\(current\(\)\?\.live_url\)/);
});

test("the newest frame wins: another session's or an older seq is dropped; the strip keeps the newest 40 by seq", () => {
  const fr = (seq, session = "ise_1") => ({ session_id: session, kind: "run_cloud_ios", seq, timestamp_ms: NOW + seq, mime_type: "image/png", width: 390, height: 844, data_base64: "iVBORw0KGgo=" });
  const a = L.nextPip(null, fr(5), "ise_1");
  assert.equal(a.seq, 5);
  assert.equal(L.nextPip(a, fr(5), "ise_1"), null);
  assert.equal(L.nextPip(a, fr(4), "ise_1"), null);
  assert.equal(L.nextPip(a, fr(9, "ise_2"), "ise_1"), null);
  assert.equal(L.nextPip(a, fr(6), "ise_1").seq, 6);
  const many = Array.from({ length: 50 }, (_, i) => L.shownFrame(fr(i + 1)));
  const merged = L.mergeFrames(many.slice(0, 30), many.slice(20));
  assert.equal(merged.length, L.STRIP_MOST);
  assert.deepEqual([merged[0].seq, merged.at(-1).seq], [11, 50]);
  assert.equal(L.frameNo(1), "#01", "by seq, so a frame's number never shifts as the window rolls");
  assert.equal(L.frameNo(12), "#12");
  assert.equal(L.frameNo(140), "#140");
  assert.equal(L.clockOf(Date.UTC(2026, 11, 19, 14, 2, 7), "UTC"), "14:02:07");
  assert.equal(L.clockOf(0), "");
  assert.deepEqual([L.stepSelection(3, 10, "ArrowUp"), L.stepSelection(3, 10, "ArrowDown"), L.stepSelection(0, 10, "ArrowUp"), L.stepSelection(9, 10, "ArrowDown"), L.stepSelection(-1, 10, "ArrowUp"), L.stepSelection(4, 10, "Home"), L.stepSelection(4, 10, "End"), L.stepSelection(0, 0, "ArrowDown")], [2, 4, 0, 9, 8, 0, 9, -1]);
});

// ── The Tile's drag ──────────────────────────────────────────────────────────────────────────────────────────────────

test("a dragged Tile is held inside its pane with 8px on every side, and Dock puts it back", () => {
  const pane = { left: 300, top: 0, width: 1140, height: 900 };
  const tile = { left: 1200, top: 60, width: 216, height: 262 };
  assert.equal(L.DRAG_EDGE, 8);
  assert.deepEqual(L.clampDrag({ x: -100, y: 40 }, tile, pane), { x: -100, y: 40 }, "inside: as asked");
  assert.deepEqual(L.clampDrag({ x: 500, y: 0 }, tile, pane), { x: 1440 - 8 - 1416, y: 0 }, "held 8px from the end edge");
  assert.deepEqual(L.clampDrag({ x: -5000, y: -5000 }, tile, pane), { x: 308 - 1200, y: 8 - 60 }, "held 8px from the start and top");
  assert.deepEqual(L.clampDrag({ x: 0, y: 5000 }, tile, pane), { x: 0, y: 900 - 8 - 322 }, "held 8px from the foot");
  assert.deepEqual(L.clampDrag({ x: 40, y: 40 }, { left: 0, top: 0, width: 400, height: 400 }, { left: 0, top: 0, width: 300, height: 300 }), { x: 8, y: 8 }, "a pane smaller than the Tile keeps it at the start");
  assert.deepEqual(L.clampDrag({ x: NaN, y: Infinity }, tile, pane), { x: 0, y: 0 });
  assert.ok(Object.is(L.clampDrag({ x: -0.2, y: -0.4 }, tile, pane).x, 0), "never -0");
  assert.equal(L.dragStarted(2, 2), false, "a click is never a drag");
  assert.equal(L.dragStarted(4, 0), true);
  assert.equal(L.docked({ x: 0, y: 0 }), true);
  assert.equal(L.docked({ x: 1, y: 0 }), false);
  // Shared by both floats, and fine pointers only.
  const cua = source("thread/CuaPreview.tsx");
  assert.match(cua, /export function useTileDrag\(/);
  assert.match(cua, /e\.pointerType === "touch"/, "never a finger");
  assert.match(cua, /clampDrag\(want, b\.box, b\.bounds, DRAG_EDGE\)/);
  assert.match(cua, /onDblClick=\{\(\) => drag\.dock\(\)\}/);
  assert.match(cua, /aria-label="Dock preview"/);
  assert.match(cua, /"inset-inline-end": `\$\{tileEnd\(gutter\(\) \?\? 0\)\}px`, \.\.\.drag\.style\(\)/);
  const live = liveSource();
  assert.match(live, /import \{ stepSaid, useTileDrag \} from "\.\/CuaPreview";/);
  assert.match(live, /onDblClick=\{\(\) => drag\.dock\(\)\}/);
});

// ── The live preview: computer use's grammar ─────────────────────────────────────────────────────────────────────────

test("the live preview draws computer use's forms, its enlarged view, Screenshots (N), Open live view and Stop", () => {
  const t = liveSource();
  for (const cls of ['class="cua cua-pv lsp"', 'class="cua cua-bar lsp"', 'class="cua cua-fold lsp"', 'class="cua-big lsp-big"']) assert.ok(t.includes(cls), cls);
  assert.match(t, /formFor\(\{ pane: props\.pane, coarse: props\.coarse, phone: props\.phone, gutter: gutter\(\) \}\)/);
  assert.match(t, /role="dialog"\s+aria-modal="false"/);
  assert.match(t, /e\.key === "Escape" && big\(\)/);
  assert.match(t, /opener\?\.isConnected && opener\.focus/);
  assert.match(t, /Screenshots <span class="num">\(\{count\(\)\}\)<\/span>/);
  assert.match(t, />\s*Open live view\s*</);
  assert.match(t, /role="radiogroup" aria-label="Live sessions"/, "a switch when more than one is live in the thread");
  assert.match(t, /const device = \(\) => isDevice\(current\(\)\?\.kind \?\? ""\);/);
  assert.match(t, /const framed = \(\) => \(device\(\) \? "" : desktop\(\) \? "desktop" : undefined\);/, "a device's screen fitted upright, a sandbox's desktop in its own shape");
  assert.match(t, /<div class=\{cls\} data-device=\{framed\(\)\}/);
  assert.match(source("thread/cua-preview.css"), /\.lsp \.cua-pic>img,\.lsp-big \.cua-pic>img\{position:absolute;inset:0;width:100%;height:100%;object-fit:contain\}/, "every frame whole, never cut");
  const th = source("thread/Thread.tsx");
  assert.match(th, /<LiveSessionPreview\s+thread=\{props\.id\}/);
  assert.match(th, /underCua=\{slotShown\(\)\}/, "computer use keeps the slot row; the session draws as its bar");
  // Review 1 M4: computer use's preview counts the session's bar under it (68px under the phone's fold) in its room,
  // and the session's fold counts its switch (8px and a tap) when two or more are live.
  assert.match(th, /<CuaPreview[\s\S]*?liveBar=\{liveShown\(\)\}[\s\S]*?\/>/);
  const pv = source("thread/CuaPreview.tsx");
  assert.match(pv, /const below = \(\) => \(props\.liveBar && form\(\) !== "tile" \? liveBarH\(\{ coarse: props\.coarse, phone: props\.phone \}\) : 0\);/);
  assert.match(pv, /fits\(\{ form: form\(\), room: props\.room - below\(\),/);
  assert.match(t, /\(screens\(\)\.length > 1 \? switchH\(\{ coarse: props\.coarse, phone: props\.phone \}\) : 0\)/);
  assert.match(th, /<SessionScreenshotStrip session=\{s\(\)\} host=\{layout\.host\} phone=\{phone\(\)\}/);
});

test("cua-preview.css keeps its guards: the pane isolates, a finger's 44px, no bare 32px", () => {
  const c = source("thread/cua-preview.css");
  assert.match(c, /\.th\.pane\{isolation:isolate\}/);
  assert.match(c, /@media \(pointer:coarse\)\{[^\n]*\.cua \.ib,\.cua-big \.ib\{width:var\(--u-tap,44px\);height:var\(--u-tap,44px\)/);
  assert.doesNotMatch(c.replace(/var\(--u-tap,32px\)/g, ""), /\b32px\b/);
  for (const f of ["shell/session-chrome-pill.css", "thread/session-strip.css"]) assert.doesNotMatch(source(f).replace(/var\(--u-tap,32px\)/g, ""), /\b32px\b/, f);
});

test("#51800: computer use's pills and buttons take a control's tone where they stand, as a session's do, never a border", () => {
  const c = source("thread/cua-preview.css");
  assert.match(c, /\n\.cua:is\(\.cua-pv,\.cua-bar\)\{--step:var\(--u-control,var\(--control\)\);--u-step:var\(--u-control,var\(--control\)\)\}/, "the card and the bar, a panel");
  assert.match(c, /\n\.cua-fold\.lsp \.lsp-sw-b\[aria-checked="true"\],\.cua-fold \.cua-pill,\.cua-big \.cua-pill\{background:var\(--u-control-g,var\(--control-g\)\)\}/, "the fold and the enlarged view, the ground");
  assert.match(c, /\n\.cua-pill\{[^}]*border-radius:var\(--u-r-pill,999px\)/);
  assert.doesNotMatch(c, /\.cua-pill[^{}]*\{[^}]*(border:|box-shadow|outline)/, "flat");
  // Every form both previews draw carries the class the rules name.
  for (const f of ["thread/CuaPreview.tsx", "thread/LiveSessionPreview.tsx"]) for (const cls of [/class="cua cua-pv[ "]/, /class="cua cua-bar[ "]/, /class="cua cua-fold[ "]/, /class=(?:\{offered\(\) \? )?"cua-big[ "]/]) assert.match(source(f), cls, f);
  const shots = readFileSync(resolve(HERE, "ni-p4-shots.mjs"), "utf8");
  for (const s of ["cua-card-reconnecting", "cua-tile-reconnecting", "cua-bar-offline", "cua-big-offline", "cua-big-reconnecting", "cua-fold-closed-offline", "cua-fold-open-offline"]) assert.ok(shots.includes(`snap("${s}"`), s);
});

test("an enlarged view's head keeps to the thread's 768 column; its picture keeps the whole stage", () => {
  const c = source("thread/cua-preview.css");
  assert.match(c, /\n\.cua-big>\.cua-hd,\.cua-big>\.cua-wait\{width:100%;max-width:var\(--th-col,768px\);margin-inline:auto\}/, "computer use's and a session's enlarged head");
  assert.match(c, /\n\.cua-big\{position:absolute;top:0;left:0;box-sizing:border-box;width:100%;[^}]*padding:12px 16px;/, "the view itself spans its pane, 16px in, as the column's gutter");
  assert.doesNotMatch(c, /\.cua-(big|pic-big)\{[^}]*max-width/, "neither the view nor its picture is held to the column");
  assert.match(c, /\n\.cua \.one,\.cua-big \.one\{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap\}/, "a long name in the enlarged head ellipsizes before its actions");
  const s = source("thread/session-strip.css");
  assert.match(s, /\n\.ssp-big>\.ssp-big-hd\{width:100%;max-width:var\(--th-col,768px\);margin-inline:auto\}/, "the strip's enlarged head");
  assert.doesNotMatch(s, /\.ssp-big(-pic)?\{[^}]*max-width/, "the enlarged frame and its picture keep their room");
  // A device alone (a phone, a tablet) stands on a stage as wide as its head: a page is wide, a device is not.
  assert.match(c, /\n\.lsp-big>\.cua-pic-big\[data-device\]\{width:100%;max-width:768px;margin-inline:auto;/, "a device's stage on the head's column");
});

test("a device is framed in its own shape, its picture and its stream in the one box; the stream is never hidden", () => {
  const t = code(liveSource());
  assert.match(t, /const known = !!f && f\.width > 0 && f\.height > 0;/, "off its newest picture");
  assert.match(t, /return \(up === "portrait" && r > 1\) \|\| \(up === "landscape" && r < 1\) \? 1 \/ r : r;/, "turned the way its viewer says");
  assert.match(t, /"--lsp-ar": r\.toFixed\(4\)/);
  assert.match(t, /<img class="cua-img"/, "the picture carries the class its rules are keyed on");
  const css = source("thread/cua-preview.css");
  assert.match(css, /\n\.cua-pic\[data-device\]>:is\(img,\.lsp-none\),\.lsp-live-wrap\[data-device\]\{--lsp-w:/, "one rule for both");
  assert.match(t, /const loaded = createMemo\([\s\S]*?createEffect\(loaded, /, "only a new frame is silent and not yet drawing, never a heartbeat's");
  assert.match(t, /const driven = createMemo\([\s\S]*?createEffect\(driven, /, "focused once a frame");
  assert.match(t, /const upright = createMemo\(/, "docked only as the device turns");
  assert.match(css, /:has\(>\.lsp-live-wrap\[data-device\]\[data-streaming\]\) \.cua-img\{opacity:0\}/, "the picture steps back once the stream draws");
  assert.doesNotMatch(css, /\.lsp-(frame|live-wrap)[^{})]*\{[^}]*(display:none|visibility:hidden|opacity:0)/, "a hidden frame stops painting H.264");
});

// ── The chrome pill: one on screen ───────────────────────────────────────────────────────────────────────────────────

test("one chrome pill a viewport: the sidebar's foot, the drawer, a phone's thread head, or the active header", () => {
  const p = source("shell/SessionChromePill.tsx");
  assert.match(p, /if \(phone\(\)\) \{\s*if \(drawer\(\) \|\| swipePeeking\(\) \|\| place\(\)\.screen\.kind === "none"\) return "drawer";\s*return place\(\)\.screen\.kind === "thread" \? "thread" : null;\s*\}\s*return sidebarOff\(\) \? "head" : "side";/);
  // Peeked at under a swipe back, the drawer has it as it will once landed; the thread leaving keeps its own till it is gone.
  // Never under a push, whose list is held there too (`peeking`): the thread coming in has its own by its address.
  assert.match(p, /const leaving = \(\) => props\.at === "thread" && phone\(\) && swipePeeking\(\);/);
  assert.doesNotMatch(p, /[^e]peeking\(\)/);
  assert.match(p, /<Show when=\{\(mine\(\) \|\| leaving\(\)\) && live\(\)\.length > 0\}>/);
  assert.match(p, /return \(\) => chromeAt\(\) === at && slots\(\)\.find\(\(x\) => x\.at === at\)\?\.token === token;/, "the first slot of the place chosen, alone");
  assert.match(p, /const on = createMemo\(\(\) => chromeAt\(\) === "head" && live\(\)\.length > 0\);/);
  // In a header: before the sync's words, else after its name block (the chats' `.iac-who` and `.ccwho`, a kit page's
  // `.u-bar-who` among them), else before the tools of a bar with none (an ask's `.akv-end`, a file's right slot), else
  // after the Board's spacer; never after a header's tools (#36967 M1, #40600 N1; drawn in sync-ux.test.mjs).
  const list = (name) => (p.match(new RegExp(`const ${name} = head\\.querySelector\\(":scope > :is\\(([^)]+)\\)"\\);`))?.[1] ?? "").split(", ").sort();
  assert.deepEqual(list("who"), [".ccwho", ".iac-who", ".mhn", ".pgt", ".u-bar-who", ".who", "h1"].sort(), "every title block a header holds");
  assert.deepEqual(list("tools"), [".akv-end", ".dlv-bar-slot[data-slot=right]"], "the tools of a bar with no title block");
  // First, in a header laid out on its own, right before the tools after its title: an outcome's grid (Find, Copy ID,
  // More) and the Assistant's bar (its model, Pre-approve), never auto-placed under them nor floating mid-bar (#43050 N1).
  assert.match(p, /const ends = head\.querySelector\(":scope\.omh > :is\(\.srch, \.omc, \.omb\), :scope\.amh > :is\(\.amm, \.apreb\)"\);/, "an outcome's and the Assistant's end tools");
  assert.match(p, /const before = \(at: ChildNode\) => \{\s*while \(at\.previousSibling && at\.previousSibling\.nodeType !== Node\.ELEMENT_NODE\) at = at\.previousSibling;\s*head\.insertBefore\(mount, at\);\s*\};/, "before the empty text a <Show> keeps");
  assert.match(p, /if \(ends\) before\(ends\);\s*else if \(words\) head\.insertBefore\(mount, words\);\s*else if \(who\) who\.after\(mount\);\s*else if \(tools\) before\(tools\);\s*else if \(grow\) grow\.after\(mount\);\s*else head\.append\(mount\);/, "end tools, words, name, tools, spacer, end");
  const work = source("design/r5a-work.css");
  assert.match(work, /\n\.s10e \.mh\.omh\{display:grid;grid-template-columns:auto minmax\(0,1fr\) auto auto auto auto auto;/, "an outcome's head: a column for the pill and one declared for the words");
  assert.match(work, /\n\.s10e \.mh\.omh>\.scp-at>\.scp\{grid-row:1;grid-column:3;/, "the pill on the first line, between the title and Find");
  for (const [k, col] of [["srch", 4], ["omc", 5], ["omb", 6]]) assert.match(work, new RegExp(`\\n\\.s10e \\.mh\\.omh>\\.${k}\\{grid-column:${col};`), `.${k} in column ${col}`);
  assert.match(work, /\n\.s10e \.mh\.lh\.omh>\.scp-at>\.scp\{margin-inline-end:4px\}/, "beside a task: the pill 8px from Copy ID (M1)");
  assert.match(work, /@container mn \(width < 720px\)\{\s*\.s10e \.mh\.omh:has\(>\.scp-at>\.scp\)>\.srch\{grid-row:2;grid-column:1\/-1;width:auto;margin:0\}\s*\.s10e \.mh\.omh:has\(>\.scp-at>\.scp\)>\.scp-at>\.scp\{margin-inline-end:4px\}\s*\}/, "with the pill, under 720px of pane Find takes its own row, edge to edge (P2-1, P2-2)");
  for (const [at, why] of [["@container mn \\(width < 480px\\)\\{", "under 480px"], ["@media \\(pointer:coarse\\)\\{\\s*@container mn \\(width < 600px\\)\\{", "a finger under 600px"]])
    assert.match(work, new RegExp(`${at}\\s*\\.s10e \\.mh\\.omh>\\.scp-at>\\.scp\\{grid-row:2;grid-column:1\\/-1;justify-self:start;margin:0\\}\\s*\\.s10e \\.mh\\.omh:has\\(>\\.scp-at>\\.scp\\)>\\.sy-st:not\\(\\[hidden\\]\\)\\{grid-row:2;grid-column:1\\/-1;justify-self:end;margin-inline-start:0\\}\\s*\\.s10e \\.mh\\.omh:has\\(>\\.scp-at>\\.scp\\)>\\.srch\\{grid-row:3\\}`), `${why}: the pill and the words on the second row, Find the third`);
  assert.match(work, /@media \(pointer:coarse\)\{\s*@container mn \(width < 600px\)\{[^}]*\}[^}]*\}[^}]*\}(?:\s*\/\*[^]*?\*\/)?\s*\.s10e \.mh\.omh:has\(>\.scp-at>\.scp\)\{row-gap:12px\}\s*\}\s*\}/, "a finger under 600px: a 12px row gap, so the pill's 44px press and row 1's meet edge to edge (#48732 m-1)");
  assert.match(work, /@media \(pointer:coarse\)\{\s*@container mn \(width < 800px\)\{\s*\.s10e \.mh\.omh:has\(>\.scp-at>\.scp\)>\.srch\{grid-row:2;grid-column:1\/-1;width:auto;margin:0\}/, "a finger: Find takes its own row from 800px of pane down");
  assert.match(source("shell/sync.css"), /\n\.mh\.omh>\.sy-st\{grid-column:7;align-self:start;min-width:max-content;max-width:none;margin-inline-start:8px;padding-block:6px\}/, "the words keep the column after the controls, whole, on the controls' line (M-a)");
  assert.match(work, /\n\.s10e \.mh\.omh:has\(>\.scp-at>\.scp\)\{grid-template-columns:auto minmax\(min\(140px,100%\),1fr\) auto auto auto auto auto\}/, "with the pill, the title keeps a 140px floor (P2-A)");
  const asx = source("design/assistant.css");
  assert.match(asx, /\n\.asx \.amh>\.scp-at\{display:flex;flex:1 1 auto;align-items:center;justify-content:flex-end;min-width:0\}/, "the pill's mount takes the line's free room");
  assert.match(asx, /\n\.asx \.amh>\.scp-at>\.scp\[data-at="head"\]\{max-width:320px;margin-inline:0\}/, "the capsule at its end, one gap before the model");
  const akv = source("asks/ask-view.css");
  assert.match(akv, /\n\.bd \.akv-nav>\.akv-end\{display:none;/, "an ask's end with no keys drawn in it takes no gap (#43050 m-b)");
  assert.match(akv, /\n\.bd \.akv-nav>\.scp-at:has\(\+\.akv-end\)>\.scp,\.bd \.akv-nav>\.sy-st:has\(\+\.akv-end\)\{margin-inline-end:0\}/, "what stands last keeps the column's end");
  assert.match(akv, /\n@media \(hover:hover\) and \(pointer:fine\)\{\s*@container akv-pane \(min-width:593px\)\{\s*\.bd \.akv-kh,\.bd \.akv-nav>\.akv-end:not\(:empty\)\{display:flex\}/, "drawn with its keys alone: a mouse, a wide pane");
  const scpCss = source("shell/session-chrome-pill.css");
  for (const next of [".u-bar>.scp-at+.u-bar-tools", ".bd .akv-nav>.scp-at+.akv-end", ".iac-h>.scp-at+.iac-tools", ".ccbar>.scp-at+.cctools", ".dlv-bar>.scp-at+.dlv-bar-slot[data-slot=right]"])
    assert.ok(scpCss.includes(next), `what follows the pill gives up its push: ${next}`);
  assert.match(scpCss, /:is\(\.thh,\.mh,\.iac-h,\.ccbar,\.akv-nav\)>\.scp-at\+\.sy-st/, "the words after the pill give up their push");
  const side = source("shell/Sidebar.tsx");
  assert.match(side, /<div class="sft">\s*\{\/\*[^]*?\*\/\}\s*<SessionChromeSlot at="side" \/>/, "right above the member and the health mark");
  assert.match(side, /<SessionChromeSlot at="drawer" \/>\s*<SyncOfflineBar at="side" \/>\s*<\/header>/);
  assert.match(source("thread/Thread.tsx"), /<\/header>\s*\{\/\*[^]*?\*\/\}\s*<Show when=\{!parked\(\)\}>\s*<SessionChromeSlot at="thread" thread=\{props\.id\} \/>/);
  assert.match(source("App.tsx"), /<SessionChromeHost \/>/);
  // In flow, never fixed over the dock, the composer or the keyboard's bar.
  const css = source("shell/session-chrome-pill.css");
  assert.doesNotMatch(code(css), /position:\s*(fixed|sticky)/);
  // Zero decoration: no status dot, no mid-dot, no orange, none of the retired chrome.
  const all = UI.map((f) => code(source(f))).join("\n");
  assert.doesNotMatch(all, /·|•/);
  assert.doesNotMatch(all, /orange|#f97316|#fb923c|#ea580c|--u-warn|--warn\b/i);
  assert.doesNotMatch(all, /class="[^"]*\b(sec|pls|dk|sdp)\b/);
  assert.doesNotMatch(code(css), /border-radius:50%|\bdot\b/);
});

test("the offline bar sits under each thread head: after the phone's session strip, between a run's head and its dock (#37246 M-1)", () => {
  const thread = code(source("thread/Thread.tsx"));
  // A thread's pane: the session strip under its head, then the offline bar (a second pane's left to the first).
  assert.match(thread, /<SessionChromeSlot at="thread" thread=\{props\.id\} \/>\s*<\/Show>\s*<Show when=\{!secondPane\(\) && !parked\(\)\}>\s*<SyncOfflineBar \/>\s*<\/Show>/);
  // A run opened as a thread: its head, the offline bar, then the Find dock.
  assert.match(thread, /<\/header>\s*<SyncOfflineBar \/>\s*<div class="tf-dock tf-run">/);
  // A run's head under a sheet still shows the bar it is followed by.
  assert.ok(source("shell/sync.css").includes(".scr.app .th[data-covered]>.thh.th-run+.sy-off.sy-off:not([hidden])"), "a covered run keeps its offline bar");
});

test("the strip reads the frames once, follows the newest, and moves by keyboard", () => {
  const t = source("thread/SessionScreenshotStrip.tsx");
  assert.match(t, /hydrateFrames\(s, STRIP_MOST, true\)/);
  assert.match(t, /Jump to latest/);
  assert.match(t, /role="listbox" aria-label="Frames"/);
  assert.match(t, /\["ArrowUp", "ArrowDown", "Home", "End"\]/);
  assert.match(t, />\s*Expand\s*</);
  assert.match(t, /aria-label="Screenshots"/);
  assert.match(t, /style=\{mode\(\) === "sheet" \? undefined : \{ width: `\$\{PANEL_WIDTH\}px` \}\}/, "320px beside");
  const store = liveSource();
  assert.match(store, /readIntegrationSession\(session, limit\)/, "the frames and, while it runs, the whole live view, in one read");
  assert.match(store, /\.slice\(-STRIP_MOST\)/, "in memory, the newest 40 alone");
  assert.doesNotMatch(code(store), /localStorage|indexedDB|sessionStorage/, "never on the device's disk");
});

// ── Step 4 (#33333): a failed stop, presses, the live view, memory, the clock and the side region ──────────────────────

test("P1-1: a failed stop stays shown, says Failed, and its Stop or Lock can be pressed again", () => {
  const failed = s("a", "run_cloud_ios", { state: "teardown_failed", error: "stop_simulator answered 502" });
  assert.equal(L.isLive(failed), true, "the provider may still bill");
  assert.equal(L.isFailed(failed), true);
  assert.deepEqual(L.threadScreens([{ ...failed, thread_id: "t" }], "t").map((r) => r.id), ["a"], "its preview stays too");
  const one = L.chromeSummary([failed], NOW);
  assert.deepEqual([one.name, one.action, one.pending, one.failed], ["iOS Sim", "Stop", false, 1], "Stop enabled, not on its way");
  assert.equal(L.FAILED_WORD, "Failed");
  const many = L.chromeSummary([failed, s("d", "run_cloud_android", { state: "teardown_failed" }), s("b", "browser_use_cloud")], NOW);
  assert.deepEqual([many.name, many.failed], ["3 Live", 2], "counted in N Live");
  assert.equal(L.chromeSummary([failed, s("v", "vault_unlock", { state: "teardown_failed" })], NOW).failed, 1, "a vault's failed lock is never the pill's");
  const rows = L.popRows([failed], NOW);
  assert.deepEqual([rows[0].failed, rows[0].error, rows[0].action], [true, "stop_simulator answered 502", "Stop"], "the reason for a title, never the face");
  const pill = readFileSync(resolve(SRC, "shell/SessionChromePill.tsx"), "utf8");
  assert.match(pill, /<span class="scp-f" title=\{r\(\)\.error \|\| undefined\}>/);
  const live = liveSource();
  assert.match(live, /class="cua-pill lsp-failed" role="status" title=\{current\(\)\?\.error \|\| undefined\}/);
  assert.doesNotMatch(code(readFileSync(resolve(SRC, "shell/session-chrome-pill.css"), "utf8")), /\.scp-f\{[^}]*(orange|#f|warn|border-radius:50%)/);
});

test("P1-1: a press holds only while its row stays in the state it was pressed in", () => {
  const rows = [s("a", "run_cloud_ios"), s("b", "browser_use_cloud", { state: "teardown_failed" })];
  assert.deepEqual([...L.pendingIds(rows, new Map([["a", "active"], ["b", "active"]]))], ["a"], "b moved on (to a failed stop): its press is over");
  assert.deepEqual([...L.pendingIds(rows, new Map([["b", "teardown_failed"]]))], ["b"], "pressed again from failed: on its way");
  assert.equal(L.isPending(s("c", "run_cloud_ios", { state: "stopping" }), new Set()), true, "the hub stopping it");
  const store = liveSource();
  assert.match(store, /if \(state === "stopping" \|\| untrack\(pressed\)\.get\(id\) === state\) return;/);
  assert.match(store, /\.catch\(\(\) => \{\s*done\(\);\s*couldNot\(kind\);\s*\}\)/, "a dropped line is said, as a refusal is");
});

test("P2-3 + M1: Open live view is the provider's own live view, never the agent's page or a browser's control line", () => {
  for (const bad of ["https://ab12.cdp1.browser-use.com/session", "https://cdp.example.com/x", "https://live.example.com/devtools/page/1", "https://connect.browser-use.com/x", "https://devtools.example.com"]) assert.equal(L.safeLiveUrl(bad), null, bad);
  assert.equal(L.safeLiveUrl("https://live.browser-use.com/7d1e"), "https://live.browser-use.com/7d1e");
  const live = code(liveSource());
  assert.match(live, /const liveUrl = \(\) => openableLiveUrl\(safeLiveUrl\(current\(\)\?\.live_url\)\);/);
  assert.doesNotMatch(live, /frame\(\)\?\.url/);
  assert.doesNotMatch(readFileSync(resolve(SRC, "demo/sessionFixtures.ts"), "utf8").match(/const ios = \(thread[\s\S]*?\};/)[0], /live_url/, "Run Cloud has no live view");
});

test("P1-2 + P2-2: frames are read as a view comes up (1 for the preview, 40 for the strip) and again only at a catch-up, a return or a gap's hole, let go with the session, held to 32 MiB", () => {
  const strip = readFileSync(resolve(SRC, "thread/SessionScreenshotStrip.tsx"), "utf8");
  assert.match(strip, /const id = createMemo\(\(\) => props\.session\.id\);/, "a heartbeat never reads the history again");
  assert.match(strip, /createEffect\(id, \(s\) => void hydrateFrames\(s, STRIP_MOST, true\)\);/);
  const store = liveSource();
  assert.match(store, /createEffect\(sessionId, \(id\) => void \(id && hydrateFrames\(id, 1, true\)\)\);/, "the preview reads the newest alone, fresh at each view");
  assert.match(store, /const plan = readPlan\(read\.get\(session\) \?\? 0, going\?\.limit \?\? null, limit, fresh\);/);
  assert.match(store, /if \(plan === "join"\) return going!\.run;/, "one read on its way at a time");
  assert.match(store, /forgetGone/);
  const fr = (session, seq, bytes) => ({ session, seq, at: seq, src: "x".repeat(bytes), width: 1, height: 1, label: "", url: "" });
  const by = new Map([["a", [fr("a", 1, 40), fr("a", 2, 40), fr("a", 3, 40)]], ["b", [fr("b", 1, 40)]]]);
  assert.deepEqual(L.capFrames(by, 100), ["a"]);
  assert.deepEqual(by.get("a").map((f) => f.seq), [3], "the oldest go first");
  assert.deepEqual(by.get("b").map((f) => f.seq), [1], "never a session's newest");
  assert.equal(L.FRAMES_BYTES_MOST, 32 * 1024 * 1024);
});

test("P2-1: each pill keeps its own clock wake; M4: only the count shuts the list", () => {
  const store = code(liveSource());
  const clock = store.slice(store.indexOf("export function useClock("), store.indexOf("const [pressed"));
  assert.match(clock, /const \[clock, setClock\] = createSignal/, "a clock of its own");
  assert.match(clock, /let ticking/, "a wake of its own");
  assert.doesNotMatch(store.slice(0, store.indexOf("export function useClock(")), /let ticking/, "never one shared by every pill");
  for (const [s0, n] of [[s("a", "run_cloud_ios", { started_at: NOW - 61_000 }), 59_000], [s("v", "vault_unlock", { expires_at: NOW + 90_000 }), 30_000]]) assert.equal(L.nextTick(s0, NOW), n);
  const pill = readFileSync(resolve(SRC, "shell/SessionChromePill.tsx"), "utf8");
  assert.match(pill, /const needsList = createMemo\(\(\) => count\(\) > 1 \|\| !props\.live\(\)\[0\]\?\.thread_id\);/);
  assert.match(pill, /class=\{phone\(\) \? "scp-pop pop upop pksh" : "scp-pop pop upop"\}/, "the kit's opaque popover surface");
});

test("P2-4: the side region follows the strip's session, and Screenshots steps a file aside first", () => {
  const th = readFileSync(resolve(SRC, "thread/Thread.tsx"), "utf8");
  assert.match(th, /searchOpen: \(\) => \(findLinked\(\) && !beside\(\)\) \|\| \(!!shotsSession\(\) && !beside\(\)\),/);
  assert.match(th, /\(\) => !!shotsOf\(\) && !shotsSession\(\),\s*\(gone\) => void \(gone && setShotsOf\(null\)\),/);
  assert.match(th, /void Promise\.resolve\(leaveBeside\(props\.id\)\)\.then\(\(ok\) => ok !== false && setShotsOf\(id\)\);/);
  assert.match(th, /onShots=\{openShots\}/);
});

test("P2-5 + P2-6 + M2 + M8: the Tile re-clamps as the pane moves; computer use keeps the row on a phone too; one tab stop", () => {
  const cua = readFileSync(resolve(SRC, "thread/CuaPreview.tsx"), "utf8");
  assert.match(cua, /new ResizeObserver\(\(\) => again\(\)\)/);
  assert.match(cua, /onCleanup\(\(\) => ending\?\.\(\)\);/, "no listener outlives the preview");
  assert.match(cua, /if \(m\.pointerId !== pointer\) return;/);
  assert.match(cua, /if \(!on\(\)\) return up\(\);/);
  const live = liveSource();
  assert.match(live, /const asBar = \(\) => !!props\.underCua \|\| \(form\(\) !== "fold" && \(minimized\(\) \|\| !room\(\)\)\);/);
  assert.match(live, /when=\{form\(\) !== "fold" \|\| props\.underCua\}/, "never two folds");
  assert.match(live, /tabindex=\{s\(\)\.id === sessionId\(\) \? 0 : -1\}/);
  assert.match(live, /e\.key === "ArrowRight" \|\| e\.key === "ArrowDown" \? 1/);
  assert.match(live, /onClick=\{tapFold\}/, "a tap opens the fold whatever the room");
});

// ── Step 4b (#33769): the count, a second view of the rows, what is read out, the keyboard, the control line, one row ──

test("N1: Screenshots (N) says the hub's count, not the one frame the preview holds, held to the strip's 40", () => {
  assert.equal(L.screenshotCount(1, 40), 40, "the preview holds the newest alone");
  assert.equal(L.screenshotCount(1, 12), 12);
  assert.equal(L.screenshotCount(1, 400), L.STRIP_MOST, "held to what the strip keeps");
  assert.equal(L.screenshotCount(12, 3), 12, "frames heard since the row moved count too");
  assert.equal(L.screenshotCount(0, undefined), 0);
  assert.equal(L.screenshotCount(0, null), 0);
  assert.equal(L.screenshotCount(0, -5), 0);
  assert.match(liveSource(), /const count = \(\) => screenshotCount\(all\(\)\.length, current\(\)\?\.frame_count, readFull\(\)\);/);
});

test("N2: frames go only once the rows have loaded, so a second view coming up never takes another's frames", () => {
  const before = new Set(["ise_a", "ise_b"]);
  assert.deepEqual(L.goneIds(before, [], false), [], "a view's first (empty, unloaded) snapshot forgets nothing");
  assert.deepEqual(L.goneIds(before, ["ise_a"], true), ["ise_b"], "loaded: the one let go goes");
  assert.deepEqual(L.goneIds(before, ["ise_a", "ise_b", "ise_c"], true), []);
  const store = code(liveSource());
  assert.match(store, /const \{ rows, loaded \} = useRowsLoaded\("integration_session"/);
  assert.match(store, /function forgetGone\(ids: readonly string\[\], loaded: boolean\): void \{\s*for \(const id of ids\) early\.delete\(id\);\s*if \(!loaded\) \{\s*for \(const id of ids\) named\.add\(id\);\s*return;\s*\}/);
});

test("N3: a failed stop is read out on the pill and its list's trigger, its reason with it", () => {
  const pill = source("shell/SessionChromePill.tsx");
  assert.match(pill, /const failed = s\.failed > 0 && !s\.pending \? \(s\.single\?\.error \? `\$\{failedWord\(\)\}: \$\{s\.single\.error\}` : failedWord\(\)\) : null;/);
  assert.match(pill, /const saidTogether = \(\.\.\.said: Array<string \| null>\): string => said\.filter\(Boolean\)\.join\(", "\);/, "one phrase, joined as the language joins it");
  assert.match(pill, /aria-label=\{`\$\{spoken\(\)\}, open its thread`\}/);
  assert.match(pill, /<PopoverTrigger class="scp-b" aria-label=\{spoken\(\)\}>/);
});

/** A session's fold as the preview keeps it: opened by hand, its standing (`foldStep`), and what the pane says of it. */
function fold({ room, needs }) {
  const now = { open: false, room, needs };
  let at = { suppressed: false, room: 0 };
  const step = () => (at = L.foldStep(at, { open: now.open, fits: now.room >= now.needs, room: now.room }));
  const shown = () => now.open && !at.suppressed;
  step();
  return {
    shown,
    /** `tapFold`: what is not shown opens in the room there is; what is shown closes. */
    tap() {
      now.open = !shown();
      at = { suppressed: false, room: now.room };
      step();
      return shown();
    },
    /** The pane's room, or what the fold needs of it, as it changes. */
    is(more) {
      Object.assign(now, more);
      step();
      return shown();
    },
  };
}

test("N4 (#57710 m3): a fold opened by hand steps aside while its room is gone (the keyboard up) and comes back with it", () => {
  const f = fold({ room: 600, needs: 544 });
  assert.equal(f.is({ room: 300 }), false, "closed stays closed as the room goes");
  assert.equal(f.is({ room: 600 }), false, "and as it returns: never opened by itself");
  assert.equal(f.tap(), true);
  assert.equal(f.is({ room: 560 }), true, "less room that still holds it");
  assert.equal(f.is({ room: 300 }), false, "the keyboard up: aside");
  assert.equal(f.is({ room: 420 }), false, "some of it back, not enough");
  assert.equal(f.is({ room: 544 }), true, "it fits: back by itself");
  assert.equal(f.is({ room: 0 }), false, "a pane measured at nothing for a moment");
  assert.equal(f.is({ room: 600 }), true, "is no more than a dip");
  assert.equal(f.tap(), false, "a tap on the one shown closes it");
  assert.equal(f.is({ room: 300 }), false);
  assert.equal(f.is({ room: 600 }), false, "closed by hand: no dip brings it back");
});

test("N4: a tap opens the fold whatever the room, and it holds the room it was opened in", () => {
  const f = fold({ room: 600, needs: 544 });
  f.tap();
  f.is({ room: 300 });
  assert.equal(f.tap(), true, "aside, a tap shows it, never closes it unseen");
  assert.equal(f.is({ room: 299 }), true, "two rounded heights said 1px off as it opened: no dip");
  assert.equal(f.is({ room: 298 }), true);
  assert.equal(f.is({ room: 260 }), false, "less room than it was opened in: aside");
  assert.equal(f.is({ room: 300 }), true, "that room back: it returns, though it never fits there (a phone on its side)");
  // Opened taller than its pane, the fold itself is counted in the room: that is no room to hold it to.
  const h = fold({ room: 210, needs: 516 });
  h.tap();
  assert.equal(h.is({ room: 373 }), true, "its own height said as room");
  assert.equal(h.is({ room: 260 }), true, "less of it is still what it was opened in");
  assert.equal(h.is({ room: 200 }), false);
  assert.equal(h.is({ room: 210 }), true);
  assert.equal(f.is({ room: 600 }), true);
  // One pixel at a time is a dip too, and its own closing (1px back) never flips it open and shut.
  const g = fold({ room: 300, needs: 544 });
  g.tap();
  let steps = 0;
  for (let room = 299; g.is({ room }) && room > 0; room--) steps++;
  assert.equal(steps, L.FOLD_ROOM_SLACK, "a slow slide is measured from where it was opened");
  assert.equal(g.is({ room: 300 - L.FOLD_ROOM_SLACK }), false, "closing it says 1px more: still aside");
});

test("#44096 N2: another session shown, one more started or an Open live view never folds an open one; the room alone does", () => {
  const f = fold({ room: 560, needs: 516 });
  f.tap();
  assert.equal(f.is({ needs: 544 }), true, "one that fits");
  assert.equal(f.is({ needs: 596 }), true, "a switch drawn over it: past the room, still open");
  assert.equal(f.is({ needs: 648 }), true);
  assert.equal(f.is({ room: 300 }), false, "the keyboard over that: aside");
  assert.equal(f.is({ room: 560 }), true, "and back in the same room, though it is past it");
  // Opened in more room than there is now, while it still fitted: the switch is held to the room now, not to that.
  const g = fold({ room: 700, needs: 544 });
  g.tap();
  assert.equal(g.is({ room: 560 }), true);
  assert.equal(g.is({ needs: 596 }), true);
});

test("N4: the fold draws, says and mounts by one word (`foldShown`), and another thread starts it closed", () => {
  const t = code(liveSource());
  assert.match(t, /const foldShown = \(\) => foldOpen\(\) && !foldSuppressed\(\);/);
  assert.match(t, /const tapFold = \(\) => \{\s*const show = !foldShown\(\);\s*foldRoom = props\.room;\s*setFoldOpen\(show\);\s*setFoldSuppressed\(false\);\s*\};/);
  assert.match(t, /\(\) => \(\{ open: foldOpen\(\), fits: room\(\), room: props\.room \}\),\s*\(now\) => \{\s*const next = foldStep\(\{ suppressed: untrack\(foldSuppressed\), room: foldRoom \}, now\);\s*foldRoom = next\.room;\s*setFoldSuppressed\(next\.suppressed\);/);
  assert.match(t, /class="cua cua-fold lsp" [^>]*?=> \(rootEl = el\)\} data-open=\{foldShown\(\) \? "" : undefined\}>/);
  assert.match(t, /aria-expanded=\{foldShown\(\) \? "true" : "false"\} aria-label=\{foldShown\(\) \? `\$\{head\(\)\}\. Hide preview` : `\$\{head\(\)\}\. Show preview`\} onClick=\{tapFold\}/);
  assert.match(t, /setFoldOpen\(false\);\s*setFoldSuppressed\(false\);\s*setTakeover\(false\);/, "another thread");
  assert.equal(t.match(/foldOpen\(\)/g)?.length, 2, "what was asked for is read by foldShown and foldStep alone");
});

test("#57710 m2 + m4: the contact sheet sees a hidden pill, the Tile's own ground, a click through it, and a 320px phone", () => {
  const css = source("thread/cua-preview.css");
  assert.match(css, /\n\.cua-fold:not\(\.lsp\)\{container-type:inline-size\}\n@container \(max-width:\d+px\)\{\.cua-fold:not\(\.lsp\)>\.cua-fh\{gap:4px\}\.cua-fold:not\(\.lsp\)>\.cua-fh>\.cua-det\{margin-inline-start:-4px\}/, "by the fold's own width, computer use's alone");
  assert.match(css, /\.cua-fb:has\(>\.cua-pill\)>\.cua-pill\{grid-area:2\/1\/3\/3\}\}/, "the pill from the icon's edge");
  const shots = readFileSync(resolve(HERE, "ni-p4-shots.mjs"), "utf8");
  assert.match(shots, /is drawn hidden/);
  assert.match(shots, /\.find\(seen\)\?\.textContent \?\? null,/, "the pill reported is one that is seen");
  assert.match(shots, /g = under\(b\);/, "the Tile's pill against its picture");
  for (const w of ["Reconnecting", "Offline"]) assert.ok(shots.includes(`await clickThrough(at, "${w}");`), w);
  assert.match(shots, /const NARROW = \{ name: "phone-n", width: 320,/);
  assert.match(shots, /' runs under ' \+ name/);
});

test("N5: a Browser Use connect host under any name, and a /cdp path, are never a live view", () => {
  for (const bad of ["https://connect.eu.browser-use.com/s/1", "https://connect.browser-use.com/x", "https://live.example.com/cdp", "https://live.example.com/v1/cdp/abc", "https://live.example.com/CDP/"]) assert.equal(L.safeLiveUrl(bad), null, bad);
  assert.equal(L.safeLiveUrl("https://live.browser-use.com/cdpx-notes"), "https://live.browser-use.com/cdpx-notes", "a word that only starts with cdp in a path is no control line");
  assert.equal(L.safeLiveUrl("https://connect.example.com/live"), "https://connect.example.com/live", "connect elsewhere is not Browser Use's");
});

test("N6: the session's bar is one row: its head gives way, Stop never wraps", () => {
  const css = readFileSync(resolve(SRC, "thread/cua-preview.css"), "utf8");
  assert.match(css, /\.cua-bar\.lsp\{flex-wrap:nowrap\}/);
  assert.match(css, /\.cua-bar\.lsp>\.cua-h\{flex:1 1 auto;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap\}/);
  assert.match(readFileSync(resolve(HERE, "ni-p4-shots.mjs"), "utf8"), /bar wraps onto/, "the contact sheet holds it");
});

test("the contact sheet holds the page to no error, a failed stop's re-press and the switch's arrows", () => {
  const shots = readFileSync(resolve(HERE, "ni-p4-shots.mjs"), "utf8");
  assert.match(shots, /listen: true \}\);/, "what the page says is kept");
  assert.match(shots, /page error: /, "an uncaught exception or a console error is a finding");
  assert.match(shots, /await shot\("ios-failed-restop"/);
  assert.match(shots, /Input\.dispatchKeyEvent", \{ type: "keyDown", key: "ArrowRight"/);
  assert.match(shots, /await shot\("cua-coexist"/);
  assert.match(shots, /await shot\("ios-fold-open", f, mode, \{ pills: 0, want: \{ form: "fold", foldOpen: true \} \}\);/);
});

test("every rule an effect or a memo reads at once is declared before it (no use before initialization)", () => {
  const live = liveSource();
  const at = (needle) => {
    const i = live.indexOf(needle);
    assert.ok(i >= 0, needle);
    return i;
  };
  const url = at("const liveUrl = () => openableLiveUrl(safeLiveUrl(current()?.live_url));");
  assert.ok(url < at("const foldH = () =>"), "liveUrl before foldH");
  assert.ok(at("const screens = useThreadScreens(") < at("const foldH = () =>"), "screens before foldH (the switch's height)");
  assert.ok(at("const openUrl = () =>") < at("const foldH = () =>") && at("const embeddable = () =>") < at("const foldH = () =>"), "what foldH reads before it");
  assert.ok(url < at("const drag = useTileDrag("), "liveUrl before the drag's switch reads asBar");
  const step = at("() => ({ open: foldOpen(), fits: room(), room: props.room }),");
  for (const read of ["const liveUrl = () =>", "const foldH = () =>", "const room = () =>"]) assert.ok(at(read) < step, `the fold's room effect after ${read}`);
});

// ── Step 4c (#34034): a fresh read at each view, and the exact count once the strip has read the hub's frames ────────

test("P2: each view reads fresh (frames taken while away) and joins a read already on its way, never doubling it", () => {
  assert.equal(L.readPlan(1, null, 1, true), "read", "read before, a view coming up reads again");
  assert.equal(L.readPlan(1, null, 1, false), "skip", "nothing fresh asked: once is enough");
  assert.equal(L.readPlan(0, 1, 1, true), "join", "a read of as many on its way: joined");
  assert.equal(L.readPlan(0, 40, 1, true), "join", "a bigger read on its way covers it");
  assert.equal(L.readPlan(1, 1, 40, true), "after", "a smaller read on its way: read after it");
  assert.equal(L.readPlan(40, null, 40, false), "skip");
  assert.equal(L.readPlan(40, null, 40, true), "read");
  const store = liveSource();
  assert.match(store, /export function hydrateFrames\(session: string, limit = STRIP_MOST, fresh = false, hole = false\): Promise<void>/);
  assert.match(store, /if \(plan === "after"\) return going!\.run\.then\(\(\) => hydrateFrames\(session, limit, fresh, hole\)\);/);
  assert.match(store, /if \(reading\.get\(session\) === entry\) reading\.delete\(session\);/, "a later read is never dropped by an earlier one ending");
});

test("N1 residual: once the strip has read the hub's own frames, Screenshots (N) is the frames here, not frame_count", () => {
  assert.equal(L.screenshotCount(12, 40, true), 12, "after a restart or the byte cap, the hub kept fewer than it counted");
  assert.equal(L.screenshotCount(12, 40, false), 40);
  assert.equal(L.screenshotCount(1, 40), 40, "not read in full yet: the hub's count");
  const store = liveSource();
  assert.match(store, /if \(limit >= STRIP_MOST\) full\.add\(session\);/);
  assert.match(store, /moved = full\.delete\(id\) \|\| moved;/, "let go with the session");
});

// ── Residual (itm_01MA9T05VZ73TG2RGZ8K283146): an open strip reads what the line missed ───────────────────────────────

test("an open strip reads its frames again only after the page was away 5s or more, never on a glance or an unseen hide", () => {
  assert.equal(L.AWAY_READ_MS, 5_000);
  assert.equal(L.readOnReturn(null, NOW), false, "never seen hidden: nothing to read");
  assert.equal(L.readOnReturn(NOW - 1_000, NOW), false, "a glance at another tab misses nothing");
  assert.equal(L.readOnReturn(NOW - 4_999, NOW), false);
  assert.equal(L.readOnReturn(NOW - 5_000, NOW), true, "away long enough: read again");
  assert.equal(L.readOnReturn(NOW - 10 * MIN, NOW), true);
  assert.equal(L.readOnReturn(NOW + 1_000, NOW), false, "a clock that went back never reads");
  assert.equal(L.readOnReturn(Number.NaN, NOW), false);
});

test("an open strip reads its 40 frames fresh at each catch-up after the first and on return, joined with a read on its way", () => {
  const strip = code(source("thread/SessionScreenshotStrip.tsx"));
  assert.match(strip, /import \{ hydrateFrames, useFramesOnWake, useSessionFrames \} from "\.\/sessionStore";/);
  assert.match(strip, /useFramesOnWake\(id\);/, "wired while the strip is open, unwired as it closes (its owner's cleanup)");
  const store = code(liveSource());
  assert.match(store, /import \{ caughtUps,[^}]*\} from "\.\.\/sync";/);
  assert.match(store, /export function useFramesOnWake\(session: Accessor<string \| null>, limit = STRIP_MOST, lacking\?: Accessor<boolean>\): void \{/, "the strip's 40, not the preview's 1");
  assert.match(store, /hearFrames\(\);\s*void hydrateFrames\(id, limit, true\);/, "fresh, through readPlan's join; the live frames heard again first");
  assert.match(store, /createEffect\(caughtUps, \(_, was\) => \{\s*if \(was === undefined\) return;/, "the catch-up the view came up on is already read");
  assert.match(store, /if \(!isForeground\(\)\) return void \(untrack\(session\) && \(owed = true\)\);\s*owed = false;\s*again\(true\);/, "#45355: a catch-up while hidden is owed to the next return, where there is a session to read");
  assert.match(store, /onCleanup\(onForegroundEvent\(\(e\) => on\(e\.kind === "background" \? "hidden" : e\.kind === "glance" \? "resumed" : e\.by\)\)\);/, "the app's one word for whether it is in front, let go with the view");
  assert.match(store, /const now = Date\.now\(\);\s*const next = pageSignal\(away, signal, now\);/);
  assert.match(store, /const id = untrack\(session\);/, "the session read untracked: no effect keyed on it reads again at a heartbeat");
});

// ── Polish (itm_01MABDXYMT6360Q7Z2XA71RN7Y, #40892 M1–M3): one read a wake, every surface's return, held at run time ───

test("M1: a wake waits for the line's catch-up, and a read of as many on the same line a moment before answers it", () => {
  assert.equal(L.WAKE_FRESH_MS, 3_000);
  const R = (at, limit, line = 1) => ({ at, limit, line });
  assert.equal(L.wakePlan(false, null, 40, 1, NOW), "wait", "the line not caught up: its catch-up reads, once");
  assert.equal(L.wakePlan(true, null, 40, 1, NOW), "read");
  assert.equal(L.wakePlan(true, R(NOW - 1_000, 40), 40, 1, NOW), "skip", "a return and the catch-up just after it");
  assert.equal(L.wakePlan(true, R(NOW - 2_999, 40), 40, 1, NOW), "skip");
  assert.equal(L.wakePlan(true, R(NOW - 3_000, 40), 40, 1, NOW), "read", "a while after: read again");
  assert.equal(L.wakePlan(true, R(NOW - 1_000, 40, 1), 40, 2, NOW), "read", "m2: a read on the line that went never answers the next one's catch-up");
  assert.equal(L.wakePlan(true, R(NOW - 1_000, 1), 40, 1, NOW), "read", "the preview's 1 never answers the strip's 40");
  assert.equal(L.wakePlan(true, R(NOW + 1_000, 40), 40, 1, NOW), "read", "a clock that went back never skips");
  assert.equal(L.wakePlan(true, R(Number.NaN, 40), 40, 1, NOW), "read");
  assert.deepEqual(L.freshRead(null, 40, 1, NOW), R(NOW, 40, 1));
  const big = R(NOW - 1_000, 40, 1);
  assert.equal(L.freshRead(big, 1, 1, NOW), big, "m3: the preview's read just after keeps the strip's, its window never stretched");
  assert.deepEqual(L.freshRead(big, 40, 1, NOW), R(NOW, 40, 1), "as many again: this read's own end");
  assert.deepEqual(L.freshRead(big, 1, 2, NOW), R(NOW, 1, 2), "another line: its own");
  assert.deepEqual(L.freshRead(R(NOW - 5_000, 40), 1, 1, NOW), R(NOW, 1, 1), "long after: its own");
});

test("P2-2: a live frame past the one after the newest here is a gap; the next one, or an older one, is not", () => {
  assert.equal(L.hasSeqGap(5, 6), false);
  assert.equal(L.hasSeqGap(5, 7), true);
  assert.equal(L.hasSeqGap(5, 5), false);
  assert.equal(L.hasSeqGap(5, 3), false);
  assert.equal(L.hasSeqGap(null, 1), false, "none here: the first frame");
  assert.equal(L.hasSeqGap(null, 2), true);
  assert.equal(L.hasSeqGap(5, Number.NaN), false);
});

test("M2 + P2-1: a return reads only after a hide seen here (or a back-forward restore), never on a glance, a bare focus or a resume after a sheet", () => {
  const A = (hiddenAt) => ({ hiddenAt });
  const step = (state, signal, now) => L.pageSignal(state, signal, now);
  assert.deepEqual(step(A(null), "hidden", NOW), { state: A(NOW), back: false });
  assert.deepEqual(step(A(NOW - 9_000), "hidden", NOW), { state: A(NOW - 9_000), back: false }, "the first hide is kept (`pagehide` after `visibilitychange`)");
  for (const sig of ["shown", "focus", "resumed"]) {
    assert.deepEqual(step(A(NOW - 6_000), sig, NOW), { state: A(null), back: true }, `${sig} after a hide seen`);
    assert.deepEqual(step(A(NOW - 1_000), sig, NOW), { state: A(null), back: false }, `${sig}: a glance`);
    assert.deepEqual(step(A(null), sig, NOW), { state: A(null), back: false }, `${sig} with no hide seen`);
  }
  assert.deepEqual(step(A(null), "restored", NOW), { state: A(null), back: true }, "frozen in the back-forward cache: it heard nothing");
  assert.equal(L.RESUME_SAME_MS, undefined, "no second clock for the app's resume");
  // A return in three signals reads once: the page's `shown`, then the app's `resumed` and the window's `focus`.
  let st = A(NOW - 8_000);
  const backs = [];
  for (const [sig, at] of [["shown", NOW], ["resumed", NOW + 300], ["focus", NOW + 400]]) {
    const r = step(st, sig, at);
    st = r.state;
    backs.push(r.back);
  }
  assert.deepEqual(backs, [true, false, false]);
});

// The browser build of Solid (the package's `node` export is its server build, which tracks nothing).
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");

const pip = (session, seq) => ({ session_id: session, kind: "run_cloud_ios", seq, timestamp_ms: seq, mime_type: "image/png", width: 1, height: 1, data_base64: "AAAA" });

/**
 * `useFramesOnWake` over the real store, Solid and liveSession, with the line (held and live status, `link`,
 * `caughtUps`, pips, the hub's frames), the rows, the page, the window and the app stood in; an open strip
 * (`useSessionFrames`, its first read) unless `open: false`. `limit` 1: a preview tile's own (its strip closed), its
 * first read the newest alone. Everything patched is put back as the test ends, setup failing or not (m5).
 */
async function wakeWorld(t, { kind = "web", hidden = false, open = true, sessions = ["ses_a"], limit = 40 } = {}) {
  const was = { now: Date.now, document: globalThis.document, window: globalThis.window, wake: globalThis.__wake };
  t.after(() => {
    Date.now = was.now;
    globalThis.document = was.document;
    globalThis.window = was.window;
    if (was.wake === undefined) delete globalThis.__wake;
    else globalThis.__wake = was.wake;
  });
  const solid = await import(SOLID);
  const w = { reads: [], hub: 10, held: null, pip: null, offPips: 0, resume: new Set(), offResume: 0, now: NOW, kind, status: { line: "open", caughtUp: true } };
  globalThis.__wake = w;
  const target = () => {
    const e = new EventTarget();
    e.listeners = 0;
    const add = e.addEventListener.bind(e);
    const remove = e.removeEventListener.bind(e);
    e.addEventListener = (...a) => (e.listeners++, add(...a));
    e.removeEventListener = (...a) => (e.listeners--, remove(...a));
    return e;
  };
  const doc = Object.assign(target(), { visibilityState: hidden ? "hidden" : "visible" });
  const win = target();
  Date.now = () => w.now;
  globalThis.document = doc;
  globalThis.window = win;
  const [Store, Foreground] = await loadMany(["thread/sessionStore", "platform/foreground"], {
    "solid-js": `import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, untrack } from ${JSON.stringify(SOLID)};`,
    "../sync": `import { createSignal as __signal } from ${JSON.stringify(SOLID)};
      const __w = globalThis.__wake;
      const [caughtUps, __setCaughtUps] = __signal(0);
      const [link, __setLink] = __signal(1);
      const [status, __setStatus] = __signal({ line: "open", caughtUp: true });
      const [__rows, __setRows] = __signal(${JSON.stringify(sessions.map((id) => ({ id })))});
      __w.caughtUp = () => __setCaughtUps((n) => n + 1);
      __w.newLine = () => __setLink((n) => n + 1);
      __w.held = (s) => __setStatus(s);
      __w.setRows = (r) => __setRows(r);
      const the = () => __w;
      const onIntegrationPip = (fn) => ((__w.pip = fn), () => __w.offPips++);
      const readIntegrationSessionFrames = (session, limit) => {
        __w.reads.push([session, limit]);
        const frames = [];
        for (let seq = Math.max(1, __w.hub - limit + 1); seq <= __w.hub; seq++) frames.push({ session_id: session, kind: "run_cloud_ios", seq, timestamp_ms: seq, mime_type: "image/png", width: 1, height: 1, data_base64: "AAAA" });
        if (__w.fail > 0) return __w.fail--, Promise.reject(new Error("the line dropped"));
        if (!__w.hold) return Promise.resolve(frames);
        return new Promise((r) => (__w.release = () => r(frames)));
      };
      // The store reads frames (and, while a cloud browser runs, its whole live view) in one read (#44671).
      const readIntegrationSession = (session, limit, opts) =>
        opts?.refreshLiveUrl ? __w.refresh(session) : readIntegrationSessionFrames(session, limit).then((frames) => ({ frames, ...(__w.live ?? {}) }));
      const onIntegrationLiveUrl = (fn) => ((__w.liveUrl = fn), () => {});
      const stopIntegrationSession = () => ({ answer: Promise.resolve({ ok: true }) });
      const [__loading, __setLoading] = __signal(false);
      __w.loading = (on) => __setLoading(on);
      const useRowsLoaded = () => ({ rows: __rows, loaded: () => !__loading() });`,
    "../features": "const hasFeature = () => true;",
    "../platform": "const getPlatform = () => ({ kind: globalThis.__wake.kind, onResume: (fn) => (globalThis.__wake.resume.add(fn), () => (globalThis.__wake.offResume++, globalThis.__wake.resume.delete(fn))), onBackground: (fn) => ((globalThis.__wake.background ??= new Set()).add(fn), () => globalThis.__wake.background.delete(fn)) });",
    "../ui": "const Ic = () => null;",
    "../kit/Toast": "const toast = () => {};",
    "./cua": "const FOLD_SLOT_PAD = 0, fitBand = () => null, fits = () => true, formFor = () => 'tile', tileEnd = () => 0, usableGutter = () => 0, viewportEndRoom = () => 0;",
    "./CuaPreview": "const useTileDrag = () => ({});",
  });
  // `machineKeys.ts` asks for the window's keys once, as the page loads, and keeps them: not a view's to let go.
  assert.equal(win.listeners, 3, "keydown, keypress and keyup alone, as the page loads");
  win.listeners = 0;
  const settle = async () => {
    solid.flush();
    for (let i = 0; i < 4; i++) await new Promise((r) => setTimeout(r, 0));
    solid.flush();
  };
  let dispose;
  const [session, setSession] = solid.createSignal("ses_a");
  let frames;
  let liveView;
  solid.createRoot((d) => {
    dispose = d;
    Store.useSessionRows();
    frames = Store.useSessionFrames(session);
    liveView = Store.useLiveViewUrl(session);
    Store.useFramesOnWake(session, limit);
  });
  await settle();
  if (open) {
    await Store.hydrateFrames("ses_a", limit, true);
    await settle();
  }
  const v = {
    w, doc, win, Store, Foreground, settle, setSession, frames, liveView, dispose: () => dispose(),
    /** The strip's and the holes' reads; a return's probe of the hub's newest alone (limit 1) is counted by `probes`. */
    reads: () => w.reads.filter(([, n]) => n !== 1).length,
    probes: () => w.reads.filter(([, n]) => n === 1).length,
    hide: () => ((doc.visibilityState = "hidden"), doc.dispatchEvent(new Event("visibilitychange"))),
    show: () => ((doc.visibilityState = "visible"), doc.dispatchEvent(new Event("visibilitychange"))),
    fire: (name, more = {}) => win.dispatchEvent(Object.assign(new Event(name), more)),
    /** The hub takes a frame, and the line brings it (`heard`, else it is missed). */
    frame: (heard = true) => {
      w.hub++;
      if (heard) w.pip(pip("ses_a", w.hub));
    },
    resumed: (info) => [...w.resume].forEach((fn) => fn(info)),
    /** The app says it was put away, whatever its page says. */
    background: () => [...(w.background ?? [])].forEach((fn) => fn()),
    later: (ms) => (w.now += ms),
  };
  return v;
}

test("M3 + P2-2: an open strip reads on a return only for frames the line missed, and on every later catch-up; lets go on unmount", async (t) => {
  const v = await wakeWorld(t);
  assert.deepEqual(v.w.reads, [["ses_a", 40]], "the strip's own first read; the catch-up the view came up on is not read again");
  assert.deepEqual(v.frames().map((f) => f.seq).slice(-2), [9, 10]);
  // A desktop's line lives through the hide and hears every frame: its return reads nothing.
  v.later(10_000);
  v.frame();
  v.hide();
  v.later(60_000);
  v.frame();
  v.show();
  v.fire("focus");
  await v.settle();
  assert.equal(v.reads(), 1, "P2-2: a healthy line's return reads nothing of the strip");
  assert.deepEqual(v.w.reads.at(-1), ["ses_a", 1], "#45355: only the hub's newest frame, to find a tail the line never brought");
  assert.equal(v.probes(), 1, "once a return: the focus after it is the same return");
  // Frames missed while hidden: nothing read while hidden, one read on return, the gap filled after it.
  v.hide();
  v.later(60_000);
  v.frame(false);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 1, "never read while hidden");
  v.show();
  await v.settle();
  assert.equal(v.reads(), 2, "one read on return");
  assert.deepEqual(v.frames().map((f) => f.seq).slice(-3), [13, 14, 15], "the missed frames read back");
  v.later(60_000);
  v.hide();
  v.later(60_000);
  v.show();
  await v.settle();
  assert.equal(v.reads(), 2, "the gap was filled: the next return reads nothing");
  // A gap heard while shown (frames the line dropped, a web view's drain after a sleep): read at once.
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 3, "a visible gap is backfilled");
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 3, "the next frame in order reads nothing");
  // m1: the page holds the line's status as open through a quick redial, the engine says it is still connecting.
  v.later(10_000);
  v.hide();
  v.later(60_000);
  v.frame(false);
  v.frame();
  v.w.held({ line: "open", caughtUp: true });
  v.w.status = { line: "connecting", caughtUp: false };
  v.show();
  await v.settle();
  assert.equal(v.reads(), 3, "m1: a return before the engine's line is back waits for its catch-up");
  v.w.status = { line: "open", caughtUp: true };
  v.w.newLine();
  v.w.caughtUp();
  await v.settle();
  assert.equal(v.reads(), 4, "the catch-up reads");
  // m2: a catch-up a moment after a read on the same line reads nothing; on the next line, it reads.
  v.later(500);
  v.w.caughtUp();
  await v.settle();
  assert.equal(v.reads(), 4, "M1: same line, a moment after");
  v.later(500);
  v.w.newLine();
  v.w.caughtUp();
  await v.settle();
  assert.equal(v.reads(), 5, "m2: the line went and came back within 3s: its catch-up reads");
  // A back-forward restore always reads; a bare focus and a first load's pageshow never do.
  v.later(10_000);
  const probed = v.probes();
  v.fire("focus");
  v.fire("pageshow", { persisted: false });
  await v.settle();
  assert.equal(v.reads(), 5);
  assert.equal(v.probes(), probed, "m2 (R1 #49654): no probe either");
  v.fire("pageshow", { persisted: true });
  await v.settle();
  assert.equal(v.reads(), 6, "restored from the back-forward cache");
  assert.equal(v.w.resume.size, 0, "a browser's return is its page's own: no app resume wired");
  // Unmount: every listener let go, and nothing reads after.
  assert.ok(v.doc.listeners > 0 && v.win.listeners > 0);
  v.dispose();
  assert.equal(v.doc.listeners, 0, "visibilitychange let go");
  assert.equal(v.win.listeners, 0, "pagehide, pageshow and focus let go");
  v.later(60_000);
  v.hide();
  v.later(60_000);
  v.show();
  v.fire("pageshow", { persisted: true });
  v.w.newLine();
  v.w.caughtUp();
  await v.settle();
  assert.equal(v.reads(), 6, "nothing reads once the strip is gone");
});

test("M3: a strip not yet read in full reads on a return; a gap heard before it was read in full is no gap", async (t) => {
  const v = await wakeWorld(t, { open: false });
  assert.equal(v.reads(), 0);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 0, "not read in full: a live frame past a gap is just the newest");
  v.hide();
  v.later(60_000);
  v.show();
  await v.settle();
  assert.deepEqual(v.w.reads, [["ses_a", 40]], "its return reads the 40 it never had");
});

test("M2 + P2-1 + M3: on the iOS and Android apps a resume reads only after a hide and a missed frame, and is let go on unmount", async (t) => {
  const v = await wakeWorld(t, { kind: "ios" });
  assert.equal(v.w.resume.size, 1, "the app's resume wired");
  assert.equal(v.reads(), 1, "the strip's own first read");
  // Control Center, Face ID, the App lock or a permission sheet: a resume with no hide reads nothing.
  v.later(30_000);
  v.resumed();
  await v.settle();
  assert.equal(v.reads(), 1, "P2-1: a resume after a sheet reads nothing");
  assert.equal(v.probes(), 0, "m2 (R1 #49654): no probe either, a sheet is no return");
  // Put away while its JS kept running and heard every frame: nothing to read.
  v.hide();
  v.later(30_000);
  v.frame();
  v.show();
  v.resumed();
  await v.settle();
  assert.equal(v.reads(), 1, "P2-2: every frame heard, nothing read");
  // Suspended: the resume comes before the page says it is shown, then the line drains past the frames it missed.
  v.later(10_000);
  v.hide();
  v.later(60_000);
  v.frame(false);
  v.frame(false);
  v.resumed();
  await v.settle();
  assert.equal(v.reads(), 2, "#45355: the resume's probe finds the frames the line never brought, and reads their hole once");
  assert.deepEqual(v.w.reads.slice(-2), [["ses_a", 1], ["ses_a", 3]]);
  v.show();
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 2, "the drain brings the next frame in order: nothing more");
  v.resumed();
  await v.settle();
  assert.equal(v.reads(), 2);
  // No session: nothing read.
  v.setSession(null);
  await v.settle();
  v.later(30_000);
  v.hide();
  v.later(30_000);
  v.frame(false);
  v.frame();
  v.show();
  v.resumed();
  await v.settle();
  assert.equal(v.reads(), 2, "no strip open: nothing to read");
  v.dispose();
  assert.equal(v.w.resume.size, 0);
  assert.equal(v.w.offResume, 1, "the app's resume let go");
});

test("the app put away with its page still hidden from before: a hide all the same, and the next return reads what was missed", async (t) => {
  const v = await wakeWorld(t, { kind: "ios" });
  v.later(10_000);
  v.hide();
  v.later(30_000);
  v.resumed({ fromBackground: true });
  await v.settle();
  const [reads, probes] = [v.reads(), v.probes()];
  // Only the app says it is put away: the page is hidden already.
  v.later(10_000);
  v.background();
  v.later(60_000);
  v.frame(false);
  v.frame(false);
  v.resumed({ fromBackground: true });
  await v.settle();
  assert.equal(v.probes(), probes + 1, "a return, probed");
  assert.equal(v.reads(), reads + 1, "and the missed frames' hole read");
  // A glance, never put away: nothing.
  v.later(60_000);
  v.resumed({ fromBackground: false });
  await v.settle();
  assert.deepEqual([v.reads(), v.probes()], [reads + 1, probes + 1]);
  // Put away with the page yet to say it is hidden: a catch-up there reads nothing, owed to the return.
  v.show();
  await v.settle();
  const had = v.reads();
  v.background();
  v.later(60_000);
  v.w.newLine();
  v.w.caughtUp();
  await v.settle();
  assert.equal(v.reads(), had, "never read in the back");
  v.resumed({ fromBackground: true });
  await v.settle();
  assert.equal(v.reads(), had + 1, "read as the app is back");
  v.dispose();
  assert.equal(v.w.background.size, 0);
});

test("m4: a session let go while its read was out keeps nothing of that read", async (t) => {
  const v = await wakeWorld(t, { open: false, sessions: ["ses_a", "ses_b"] });
  v.w.hold = true;
  const out = v.Store.hydrateFrames("ses_b", 40, false);
  v.w.setRows([{ id: "ses_a" }]);
  await v.settle();
  v.w.hold = false;
  v.w.release();
  await out;
  assert.equal(v.reads(), 1);
  // Had the read been kept, a plain (not fresh) read of as many would be skipped.
  await v.Store.hydrateFrames("ses_b", 40, false);
  assert.equal(v.reads(), 2, "read, gone, and read again: nothing of it was kept");
});

// ── Extra round 1 (Review 2 #45196, audit #45211): a gap reads its hole, at a pace; shown reads a gap; the last session ──

test("P2-A: a gap keeps its first missing frame, reads only its hole, is covered by a read that reaches it, and paces its live reads", () => {
  assert.deepEqual(L.addGap(null, 10, 12), { first: 11, newest: 12 });
  assert.deepEqual(L.addGap({ first: 11, newest: 12 }, 13, 16), { first: 11, newest: 16 }, "the first missing kept until covered");
  assert.deepEqual(L.addGap(null, null, 3), { first: 1, newest: 3 });
  assert.equal(L.gapLimit({ first: 11, newest: 12 }, 12), 3, "a one-frame hole: the hole and its ends, never 40");
  assert.equal(L.gapLimit({ first: 11, newest: 12 }, 20), 11, "the hub's newest moved on: up to the newest heard");
  assert.equal(L.gapLimit({ first: 12, newest: 12 }, null), 2, "never under 2");
  assert.equal(L.gapLimit({ first: 1, newest: 400 }, 400), 40, "never over the strip's 40");
  const g = { first: 11, newest: 12 };
  assert.equal(L.gapCovered(g, g, 3, 10, 12), true);
  assert.equal(L.gapCovered(g, g, 3, 12, 14), false, "did not reach back to the first missing");
  assert.equal(L.gapCovered(g, g, 40, 30, 40), true, "the strip's 40: all the hub keeps");
  assert.equal(L.gapCovered(g, { first: 11, newest: 16 }, 3, 10, 12), false, "a newer gap heard while it was out is kept");
  assert.equal(L.gapCovered(null, g, 40, 1, 12), true, "a read that went with no gap covers one heard while it was out, up to what it brought");
  assert.equal(L.GAP_READ_MS, 30_000);
  assert.equal(L.GAP_READ_MOST_MS, 300_000);
  assert.equal(L.gapReadWait(null, NOW), 0, "the first goes at once");
  const p1 = L.nextGapPace(null, NOW);
  assert.deepEqual(p1, { at: NOW, wait: 30_000 });
  assert.equal(L.gapReadWait(p1, NOW + 3_500), 26_500);
  assert.equal(L.gapReadWait(p1, NOW + 30_000), 0);
  assert.equal(L.gapReadWait(p1, NOW - 1), 0, "a clock that went back waits for nothing");
  const p2 = L.nextGapPace(p1, NOW + 40_000);
  assert.deepEqual(p2, { at: NOW + 40_000, wait: 60_000 }, "gaps kept coming: the wait doubles");
  assert.deepEqual(L.nextGapPace({ at: NOW, wait: 240_000 }, NOW + 250_000), { at: NOW + 250_000, wait: 300_000 }, "held to 5 minutes");
  assert.deepEqual(L.nextGapPace(p1, NOW + 61_000), { at: NOW + 61_000, wait: 30_000 }, "a quiet while: anew");
});

test("P2-A(b): the frame the hub kept behind a read fills only its hole, the gap closes, and the next healthy return reads nothing", async (t) => {
  const v = await wakeWorld(t);
  assert.deepEqual(v.w.reads, [["ses_a", 40]]);
  // The pip the hub held while the 40 went out comes past a gap, a moment after the read.
  v.later(500);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.deepEqual(v.w.reads, [["ses_a", 40], ["ses_a", 3]], "its hole alone, never skipped as a read a moment before");
  assert.deepEqual(v.frames().map((f) => f.seq).slice(-3), [10, 11, 12]);
  v.later(10_000);
  v.hide();
  v.later(60_000);
  v.frame();
  v.show();
  await v.settle();
  assert.equal(v.reads(), 2, "the gap was closed: a healthy return reads nothing");
});

test("P2-A(a): gaps every 3.5s on a slow line read a hole at most once a pace, never the strip's 40 again and again", async (t) => {
  const v = await wakeWorld(t);
  for (let i = 0; i < 5; i++) {
    v.later(3_500);
    v.frame(false);
    v.frame();
    await v.settle();
  }
  assert.deepEqual(v.w.reads, [["ses_a", 40], ["ses_a", 3]], "one hole read; the rest wait on its pace");
  // The pace comes due: the next frame reads the whole hole heard since, once.
  v.later(30_000);
  v.frame();
  await v.settle();
  assert.deepEqual(v.w.reads.at(-1), ["ses_a", 10], "from the first missing (13) to the newest (21)");
  assert.equal(v.reads(), 3);
  assert.deepEqual(v.frames().map((f) => f.seq).slice(-9), [13, 14, 15, 16, 17, 18, 19, 20, 21]);
  // Still slow: the wait doubled.
  for (let i = 0; i < 5; i++) {
    v.later(10_000);
    v.frame(false);
    v.frame();
    await v.settle();
  }
  assert.equal(v.reads(), 3, "within the doubled wait, nothing more");
  assert.ok(v.w.reads.slice(1).every(([, n]) => n < 40), "never the strip's 40 for a gap");
  // A catch-up reads the strip's 40 and covers it all; the pace starts anew.
  v.w.newLine();
  v.w.caughtUp();
  await v.settle();
  assert.deepEqual(v.w.reads.at(-1), ["ses_a", 40]);
  v.later(500);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 5, "after a catch-up, a gap's first read goes at once");
});

test("m6: a gap heard after the app's resume is read at once, its page still hidden; one of a short hide as the page is shown", async (t) => {
  const v = await wakeWorld(t, { kind: "ios" });
  v.later(10_000);
  v.hide();
  v.later(30_000);
  v.resumed();
  await v.settle();
  v.frame(false);
  v.frame();
  await v.settle();
  assert.deepEqual(v.w.reads.at(-1), ["ses_a", 3], "the app is in front, whatever its page says: the hole");
  v.show();
  await v.settle();
  assert.equal(v.reads(), 2, "once");
  // A hide shorter than a return, once the pace has run out, reads its gap as it is shown too.
  v.later(40_000);
  v.hide();
  v.later(1_000);
  v.frame(false);
  v.frame();
  v.show();
  await v.settle();
  assert.equal(v.reads(), 3);
});

test("m6 (m3, R1 #49654): the drain landing before the return's probe answers: one probe, one hole read, nothing more as the page is shown", async (t) => {
  const v = await wakeWorld(t, { kind: "ios" });
  v.later(10_000);
  v.hide();
  v.later(30_000);
  v.resumed();
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.probes(), 1, "the return's probe");
  assert.equal(v.reads(), 2, "the drain's gap, read once the probe is back: the app is in front");
  assert.deepEqual(v.w.reads.at(-1), ["ses_a", 3]);
  v.show();
  v.fire("focus");
  await v.settle();
  assert.equal(v.reads(), 2, "shown: the same return, nothing more");
  assert.equal(v.probes(), 1);
});

test("m7: the last session let go while its read was out keeps nothing of it", async (t) => {
  const v = await wakeWorld(t, { open: false });
  v.w.hold = true;
  const out = v.Store.hydrateFrames("ses_a", 40, false);
  v.w.setRows([]);
  await v.settle();
  v.w.hold = false;
  v.w.release();
  await out;
  await v.settle();
  assert.equal(v.reads(), 1);
  assert.deepEqual(v.frames(), [], "no frames kept");
  await v.Store.hydrateFrames("ses_a", 40, false);
  assert.equal(v.reads(), 2, "nothing of the read was kept: a plain read goes again");
});

// ── Extra round 2 (Review 2b #45343, audit #45355): the pace holds through a gap's own 40; a short read carries; glances pace ──

test("P2-B: a short hole read carries its shortfall into the next one", () => {
  assert.deepEqual(L.shortGap({ first: 11, newest: 12 }, 12), { first: 11, newest: 12, short: 1 });
  assert.deepEqual(L.shortGap({ first: 11, newest: 12, short: 1 }, 13), { first: 11, newest: 12, short: 3 }, "short again: added");
  assert.deepEqual(L.shortGap({ first: 11, newest: 12 }, 11), { first: 11, newest: 12 }, "reached the first: nothing carried");
  assert.equal(L.gapLimit({ first: 11, newest: 12, short: 1 }, 15), 7, "15 − 11 + 2, and the 1 it fell short by");
  assert.equal(L.gapLimit({ first: 11, newest: 12, short: 60 }, 15), 40, "never over 40");
  assert.deepEqual(L.addGap({ first: 11, newest: 12, short: 2 }, 14, 16), { first: 11, newest: 16, short: 2 }, "a gap joined keeps its shortfall");
});

test("P2-B(i): gaps every 3.5s for minutes step the pace 30s → 60s → 120s → 240s → 300s, a gap's own 40 never resets it, a catch-up does", async (t) => {
  const v = await wakeWorld(t);
  const at = [];
  let seen = v.reads();
  for (let i = 0; i < 320; i++) {
    v.later(3_500);
    v.frame(false);
    v.frame();
    await v.settle();
    if (v.reads() > seen) {
      seen = v.reads();
      at.push([v.w.now, v.w.reads.at(-1)[1]]);
    }
  }
  const gaps = at.slice(1).map(([now], i) => now - at[i][0]);
  const want = [30_000, 60_000, 120_000, 240_000, 300_000, 300_000];
  assert.ok(gaps.length >= want.length, `${gaps.length} paced reads`);
  want.forEach((w, i) => assert.ok(gaps[i] >= w && gaps[i] < w + 3_500, `wait ${i}: ${gaps[i]}ms, want ${w}ms`));
  const forty = at.findIndex(([, n]) => n === 40);
  assert.ok(forty > 0 && forty < 4, "a gap's read grew to the strip's 40 before the wait reached 300s");
  assert.ok(gaps[forty] >= gaps[forty - 1], "and the pace held through it");
  // A catch-up's read is the strip's own: the pace starts anew, and the next gap reads at once.
  v.w.newLine();
  v.w.caughtUp();
  await v.settle();
  assert.deepEqual(v.w.reads.at(-1), ["ses_a", 40]);
  const before = v.reads();
  v.later(500);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), before + 1, "after a catch-up, a gap reads at once");
});

test("P2-B(ii): a hub two frames ahead of each hole read is caught by the next read, never by growing to 40", async (t) => {
  const v = await wakeWorld(t);
  // A gap, and the hub two frames on by the time its read lands.
  v.frame(false);
  v.frame();
  v.frame(false);
  v.frame(false);
  await v.settle();
  assert.deepEqual(v.w.reads.at(-1), ["ses_a", 3], "the hole and its ends");
  assert.equal(Math.min(...v.frames().map((f) => f.seq).filter((n) => n > 10)), 12, "it fell short: 11 still missing");
  // The pace comes due; the hub keeps two ahead.
  v.later(30_000);
  v.frame();
  v.frame(false);
  v.frame(false);
  await v.settle();
  assert.deepEqual(v.w.reads.at(-1), ["ses_a", 7], "15 − 11 + 2, and the 1 it fell short by");
  assert.ok(v.frames().some((f) => f.seq === 11), "the missing frame read back");
  v.later(10_000);
  v.hide();
  v.later(60_000);
  v.frame();
  v.show();
  await v.settle();
  assert.equal(v.reads(), 3, "the gap closed: a healthy return reads nothing");
});

test("m8: a glance at a page with a gap open waits on the gap's pace; a real return reads at once", async (t) => {
  const v = await wakeWorld(t);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 2, "the first live gap read sets the pace");
  // A short hide with a gap heard in it: shown again inside the pace, nothing read.
  v.later(2_000);
  v.hide();
  v.later(1_000);
  v.frame(false);
  v.frame();
  v.show();
  await v.settle();
  assert.equal(v.reads(), 2, "a glance keeps to the pace");
  assert.equal(v.probes(), 0, "m2 (R1 #49654): a glance is no return, no probe");
  // A real return (away 5s or more) still reads its gap at once, pace or no pace.
  v.later(1_000);
  v.hide();
  v.later(6_000);
  v.show();
  await v.settle();
  assert.equal(v.reads(), 3, "a return is never paced");
});

// ── Browser Use's live view, framed (#44671): watch-only in the compact forms, taken over in the enlarged view ───────

test("liveEmbedUrl keeps what connects Browser Use's v4 viewer in its fragment, byte for byte, and nothing else of it", () => {
  const WSS = "wss%3A%2F%2F0b1c.us-east-2a.cdp.browser-use.com%2F%3Ftoken%3DaB~.x%2B1";
  const raw = `https://live.browser-use.com#wss=${WSS}`;
  assert.equal(L.liveEmbedUrl(raw, { interactive: false }), `https://live.browser-use.com/?readOnly=true&ui=false#wss=${WSS}`);
  assert.equal(L.liveEmbedUrl(raw, { interactive: false, fit: true }), `https://live.browser-use.com/?readOnly=true&ui=false&fit=1#wss=${WSS}`);
  assert.equal(L.liveEmbedUrl(raw, { interactive: true }), `https://live.browser-use.com/#wss=${WSS}`, "taken over: no switch");
  // The viewer reads its fragment over its query: a switch there never undoes watch-only.
  for (const more of [`${raw}&readOnly=false&ui=true`, `https://live.browser-use.com/#readOnly=false&wss=${WSS}&fit=0`, `${raw}&wss=other`])
    assert.equal(L.liveEmbedUrl(more, { interactive: false }), `https://live.browser-use.com/?readOnly=true&ui=false#wss=${WSS}`, more);
  for (const none of ["#", "#junk", "#wss=", "#wss", "#readOnly=false", "#WSS=a", "#wss=a#b", "#wss=&wss=a"])
    assert.equal(L.liveEmbedUrl(`https://live.browser-use.com/${none}`, { interactive: false }), "https://live.browser-use.com/?readOnly=true&ui=false", none);
  for (const bad of ["https://live.browser-use.com:443#wss=a", "https://evil.example#wss=a", "https://live.browser-use.com/#wss=a\\b", "https://live.browser-use.com/#wss=a b"])
    assert.equal(L.liveEmbedUrl(bad, { interactive: false }), null, bad);
  // Run Cloud's viewer takes none of it.
  assert.equal(L.liveEmbedUrl("https://ios-prod-20.run.cloud/?token=t#wss=a", { interactive: false }), "https://ios-prod-20.run.cloud/?token=t&embed=1");
  // A new browser's differs by its fragment alone: another address, so a frame loaded anew.
  assert.notEqual(L.liveEmbedUrl(raw, { interactive: false }), L.liveEmbedUrl(`${raw}2`, { interactive: false }));
  assert.equal(liveSource().match(/<Show when=\{!sandbox\(\) && (watchSrc|bigSrc)\(\)\} keyed>/g)?.length, 2);
  assert.match(liveSource(), /<Show when=\{sandbox\(\) && big\(\) === inBig \? \(inBig \? bigSrc\(\) : watchSrc\(\)\) : null\} keyed>/, "a cloud sandbox's viewer too");
});

test("liveEmbedUrl frames Browser Use's viewer alone, its query kept, its fragment dropped, its switches set", () => {
  const W = { interactive: false };
  const raw = "https://live.browser-use.com/?wss=wss%3A%2F%2Fab12.cdp1.browser-use.com%2Fdevtools%2Fbrowser%2Fx#frag";
  const watch = new URL(L.liveEmbedUrl(raw, W));
  assert.equal(watch.origin, "https://live.browser-use.com");
  assert.equal(watch.searchParams.get("wss"), "wss://ab12.cdp1.browser-use.com/devtools/browser/x", "the address that connects it is kept whole");
  assert.equal(watch.searchParams.get("readOnly"), "true");
  assert.equal(watch.searchParams.get("ui"), "false");
  assert.equal(watch.searchParams.get("fit"), null);
  assert.equal(watch.hash, "");
  const fit = new URL(L.liveEmbedUrl(raw, { interactive: false, fit: true }));
  assert.equal(fit.searchParams.get("fit"), "1");
  const take = new URL(L.liveEmbedUrl(`${raw.split("#")[0]}&readOnly=true&ui=false`, { interactive: true }));
  assert.equal(take.searchParams.get("readOnly"), null, "taken over: the viewer's own controls");
  assert.equal(take.searchParams.get("ui"), null);
  assert.equal(take.searchParams.get("wss"), "wss://ab12.cdp1.browser-use.com/devtools/browser/x");
  assert.equal(new URL(L.liveEmbedUrl("HTTPS://LIVE.Browser-Use.com/s/1?wss=x", W)).host, "live.browser-use.com");
  for (const bad of [
    "http://live.browser-use.com/?wss=x",
    "https://live.browser-use.com:443/?wss=x",
    "https://live.browser-use.com:8443/?wss=x",
    "https://user@live.browser-use.com/?wss=x",
    "https://a:b@live.browser-use.com/",
    "https://live.browser-use.com.evil.example/?wss=x",
    "https://evil.example/live.browser-use.com",
    "https://cloud.browser-use.com/live/7d1e",
    "https://x.live.browser-use.com/",
    "https://live.browser-use.com/devtools/inspector.html",
    "https://live.browser-use.com/cdp",
    "https://live.browser-use.com/v1/CDP/x",
    "https://live.browser-use.com/a b",
    `https://live.browser-use.com/?wss=${"x".repeat(2048)}`,
    "javascript:alert(1)",
    "/__demo/live-browser",
    "https://live.browser-use.com/a\\b?wss=x",
    "",
    null,
    7,
  ])
    assert.equal(L.liveEmbedUrl(bad, W), null, String(bad).slice(0, 80));
  assert.equal(L.LIVE_BROWSER_ORIGIN, "https://live.browser-use.com");
});

// ── Run Cloud's live stream, framed (#49843): its signed viewer on a fleet host, `embed=1` alone ─────────────────────

test("liveEmbedUrl frames a Run Cloud viewer with its signed query alone, embed=1 added, never Browser Use's switches", () => {
  const raw = "https://ios-prod-20.run.cloud/?device=dev_1&project_id=prj_2&token=sekrit.sig#frag";
  for (const opts of [{ interactive: false }, { interactive: true }, { interactive: false, fit: true }]) {
    const u = new URL(L.liveEmbedUrl(raw, opts));
    assert.equal(u.origin, "https://ios-prod-20.run.cloud");
    assert.deepEqual([...u.searchParams.keys()], ["device", "project_id", "token", "embed"], "every part of the signed query kept, in order, embed added");
    assert.equal(u.searchParams.get("token"), "sekrit.sig");
    assert.equal(u.searchParams.get("embed"), "1");
    for (const k of ["readOnly", "ui", "fit"]) assert.equal(u.searchParams.get(k), null, k);
    assert.equal(u.hash, "");
  }
  assert.equal(new URL(L.liveEmbedUrl("https://Android-Prod-3.Run.Cloud/?device=d&token=t", { interactive: false })).host, "android-prod-3.run.cloud");
  for (const host of ["ios-prod-20.run.cloud", "android-prod-3.run.cloud", "ios-x.run.cloud", "ANDROID-EU-1.RUN.CLOUD"]) assert.equal(L.isRunCloudViewerHost(host), true, host);
  for (const host of ["run.cloud", "api.run.cloud", "mcp.run.cloud", "docs.run.cloud", "dl.run.cloud", "live.run.cloud", "ios-box.run.cloud", "ios-prod-box.run.cloud", "a.ios-prod-1.run.cloud", "ios-.run.cloud", "ios-prod-.run.cloud", "ios_prod.run.cloud", "ios-prod-1.run.cloud.evil.example", "ios.run.cloud", null, 7])
    assert.equal(L.isRunCloudViewerHost(host), false, String(host));
  for (const bad of [
    // Stripped of its signed query (the row's): it connects to nothing.
    "https://ios-prod-20.run.cloud/",
    "https://ios-prod-20.run.cloud",
    "https://ios-prod-20.run.cloud/?",
    "http://ios-prod-20.run.cloud/?token=t",
    "https://ios-prod-20.run.cloud:443/?token=t",
    "https://user@ios-prod-20.run.cloud/?token=t",
    "https://run.cloud/?token=t",
    "https://api.run.cloud/?token=t",
    "https://mcp.run.cloud/?token=t",
    "https://ios-prod-box.run.cloud/?token=t",
    "https://a.ios-prod-1.run.cloud/?token=t",
    "https://ios-prod-1.run.cloud/devtools/x?token=t",
    "https://ios-prod-1.run.cloud/cdp?token=t",
    "https://ios-prod-1.run.cloud/a\\b?token=t",
    "/__demo/live-device?platform=ios",
  ])
    assert.equal(L.liveEmbedUrl(bad, { interactive: false }), null, bad);
  // Its frame's messages come from, and its sound goes to, that exact origin.
  assert.equal(L.liveEmbedOrigin(L.liveEmbedUrl(raw, { interactive: false })), "https://ios-prod-20.run.cloud");
  assert.equal(L.liveEmbedOrigin(null), null);
  assert.equal(L.liveProviderOf(raw), "run_cloud");
  assert.equal(L.liveProviderOf("https://live.browser-use.com/?wss=x"), "browser_use");
  assert.equal(L.liveProviderOf("https://evil.example/"), null);
});

test("Open live view never opens a Run Cloud viewer without its signed query, which connects to nothing", () => {
  assert.equal(L.openableLiveUrl("https://ios-prod-20.run.cloud/"), null);
  assert.equal(L.openableLiveUrl("https://android-prod-3.run.cloud"), null);
  assert.equal(L.openableLiveUrl("https://ios-prod-20.run.cloud/?device=d&token=t"), "https://ios-prod-20.run.cloud/?device=d&token=t");
});

test("a Run Cloud viewer's postMessage is read strictly; anything else is none", () => {
  assert.deepEqual(L.runCloudMessage({ type: "ios-simulator:status", streaming: true, orientation: "portrait" }), { type: "status", streaming: true, orientation: "portrait" });
  assert.deepEqual(L.runCloudMessage({ type: "ios-simulator:status", streaming: false, orientation: "landscapeLeft" }), { type: "status", streaming: false, orientation: "landscape" });
  assert.deepEqual(L.runCloudMessage({ type: "ios-simulator:status", streaming: "yes" }), { type: "status", streaming: false, orientation: null });
  assert.deepEqual(L.runCloudMessage({ type: "ios-simulator:auth-error" }), { type: "auth-error" });
  assert.deepEqual(L.runCloudMessage({ type: "ios-simulator:session-ended" }), { type: "ended" });
  assert.deepEqual(L.runCloudMessage({ type: "ios-simulator:session-restart-requested" }), { type: "ended" });
  assert.deepEqual(L.runCloudMessage({ type: "run-cloud:audio-status", state: "playing", muted: false }), { type: "audio", muted: false, state: "playing" });
  assert.deepEqual(L.runCloudMessage({ type: "run-cloud:audio-status" }), { type: "audio", muted: true, state: "" }, "silent unless it says otherwise");
  for (const bad of [null, undefined, "ios-simulator:auth-error", 7, {}, { type: "run-cloud:audio-control", muted: false }, { type: "something-else" }]) assert.equal(L.runCloudMessage(bad), null, JSON.stringify(bad));
});

test("Run Cloud's signed query is kept byte for byte; embed=1 set where it is, added where it is not", () => {
  const raw = "https://ios-prod-20.run.cloud/?device=d~1&project_id=p/2&token=a.b-c_d~e/f%2Bg==";
  assert.equal(L.liveEmbedUrl(raw, { interactive: false }), `${raw}&embed=1`);
  assert.equal(L.liveEmbedUrl("https://ios-prod-20.run.cloud/?embed=0&token=t~", { interactive: false }), "https://ios-prod-20.run.cloud/?embed=1&token=t~");
  assert.equal(L.liveEmbedUrl("https://ios-prod-20.run.cloud/?token=t&embed", { interactive: true }), "https://ios-prod-20.run.cloud/?token=t&embed=1");
});

test("a viewer's asks are spent once 3 for its very address brought nothing new", () => {
  const a = "https://ios-prod-20.run.cloud/?token=a&embed=1";
  assert.equal(L.refreshSpent(undefined, a), false);
  assert.equal(L.refreshSpent({ url: a, asks: 2, at: 0 }, a), false);
  assert.equal(L.refreshSpent({ url: a, asks: 3, at: 0 }, a), true);
  assert.equal(L.refreshSpent({ url: a, asks: 3, at: 0 }, "https://ios-prod-20.run.cloud/?token=b&embed=1"), false, "a new address is not spent");
});

test("an expired viewer is asked for again at most 3 times, 15s apart; a new address counts anew", () => {
  const a = "https://ios-prod-20.run.cloud/?token=a&embed=1";
  let t = L.nextRefresh(undefined, a, 1_000);
  assert.deepEqual(t, { url: a, asks: 1, at: 1_000 });
  assert.equal(L.nextRefresh(t, a, 1_000 + L.LIVE_REFRESH_GAP_MS - 1), null, "too soon");
  t = L.nextRefresh(t, a, 1_000 + L.LIVE_REFRESH_GAP_MS);
  assert.equal(t.asks, 2);
  t = L.nextRefresh(t, a, 1_000 + 2 * L.LIVE_REFRESH_GAP_MS);
  assert.equal(t.asks, 3);
  assert.equal(L.nextRefresh(t, a, 1_000 + 10 * L.LIVE_REFRESH_GAP_MS), null, "three asks for one address at most");
  assert.deepEqual(L.nextRefresh(t, "https://ios-prod-20.run.cloud/?token=b&embed=1", 1_000 + 2 * L.LIVE_REFRESH_GAP_MS + 1), { url: "https://ios-prod-20.run.cloud/?token=b&embed=1", asks: 1, at: 1_000 + 2 * L.LIVE_REFRESH_GAP_MS + 1 });
  assert.equal(L.LIVE_REFRESH_MOST, 3);
  assert.equal(L.LIVE_REFRESH_GAP_MS, 15_000);
});

test("#51867 m1: an expired viewer whose refresh brings no new address is let go at once, never at a second auth-error", async (t) => {
  const v = await wakeWorld(t, { limit: 1 });
  const url = (token) => `https://ios-prod-20.run.cloud/?token=${token}`;
  // The frame's own address: the one held, `embed=1` added.
  const src = (held) => L.liveEmbedUrl(held, { interactive: false });
  let seq = 0;
  /** The viewer on `held` says its token ran out; the hub answers `answer`. How often it was let go, as the preview does. */
  const expire = async (held, answer) => {
    v.w.liveUrl({ session_id: "ses_a", seq: ++seq, live_url: held });
    await v.settle();
    assert.equal(v.liveView(), held, "the viewer drawn");
    let over = 0;
    v.w.refresh = answer;
    assert.equal(v.Store.refreshLiveUrl("ses_a", src(held), () => (over++, v.Store.clearLiveUrl("ses_a"))), true, "asked of the hub");
    await v.settle();
    return over;
  };
  const none = {
    "no address": () => Promise.resolve({ frames: [] }),
    "an empty one": () => Promise.resolve({ frames: [], live_url: "", live_url_seq: 90 }),
    "the same dead one": () => Promise.resolve({ frames: [], live_url: url("same"), live_url_seq: 91 }),
    "one never framed": () => Promise.resolve({ frames: [], live_url: "http://ios-prod-20.run.cloud/?token=x", live_url_seq: 92 }),
    "a failed read": () => Promise.reject(new Error("offline")),
  };
  for (const [what, answer] of Object.entries(none)) {
    const held = url(what === "the same dead one" ? "same" : encodeURIComponent(what));
    assert.equal(await expire(held, answer), 1, `${what}: let go once, at the first auth-error`);
    assert.equal(v.liveView(), null, `${what}: the picture alone`);
    v.w.live = { live_url: held, live_url_seq: ++seq };
    await v.Store.hydrateFrames("ses_a", 1, true);
    await v.settle();
    assert.equal(v.liveView(), null, `${what}: a read never brings the dead one back`);
    v.w.live = null;
  }
  // A new address: shown, and nothing let go; so too one the line brings while the ask is out, whatever the ask says.
  assert.equal(await expire(url("old"), () => Promise.resolve({ frames: [], live_url: url("fresh"), live_url_seq: ++seq })), 0, "a fresh viewer");
  assert.equal(v.liveView(), url("fresh"));
  const heardFirst = () => {
    v.w.liveUrl({ session_id: "ses_a", seq: ++seq, live_url: url("heard") });
    return Promise.reject(new Error("the line dropped"));
  };
  assert.equal(await expire(url("old2"), heardFirst), 0, "heard on the line first: the new viewer stays");
  assert.equal(v.liveView(), url("heard"));
});

test("the Run Cloud viewer is heard from its own frame and origin alone; its sound goes to that origin, never *", () => {
  const t = code(liveSource());
  assert.match(t, /if \(!el\?\.isConnected \|\| e\.source !== el\.contentWindow \|\| !untrack\(runCloud\)\) return;/, "its own frame, a Run Cloud viewer's alone");
  assert.match(t, /if \(!origin \|\| e\.origin !== origin\) return;/, "its own origin");
  assert.match(t, /window\.addEventListener\("message", onViewer\);\s*onCleanup\(\(\) => window\.removeEventListener\("message", onViewer\)\);/);
  assert.match(t, /to\.postMessage\(\{ type: "run-cloud:audio-control", muted: next \}, origin\);/);
  assert.doesNotMatch(t, /postMessage\([^)]*"\*"\)/, "never to any origin");
  assert.match(t, /clearLiveUrl\(id\);\s*endTakeover\(\);\s*resetDevice\(\);/, "ended: let go, Take over ended, the picture");
  assert.match(t, /void readIntegrationSession\(session, 0, \{ refreshLiveUrl: true \}\)/, "a fresh viewer asked of the hub");
  assert.match(t, /f\.sent\.push\(\["integration_session_refresh_live_url", \{ session_id: session, why \}\]\);/, "the stand-in keeps the ask");
  assert.match(t, /letGo\(id\);\s*viewerEnded\(id\);/, "ended: let go and the hub asked, so it ends the session or gives a new viewer");
  assert.match(t, /const noNew = \(\) => \(untrack\(sessionId\) === id \? letGo\(id\) : clearLiveUrl\(id\)\);\s*if \(src && !refreshLiveUrl\(id, src, noNew\) && refreshSpent\(refreshed\.get\(id\), src\)\) letGo\(id\);/, "an ask that brought nothing new, or every ask spent: the picture alone; another session shown keeps its own view");
  assert.match(t, /if \(typeof url === "string" && deadUrls\.get\(session\) === url\) return;/, "a dead viewer is never taken back from a read");
  assert.match(t, /const held = untrack\(big\) && !!bigEl && !!document\.activeElement && bigEl\.contains\(document\.activeElement\);/, "focus in the enlarged view goes to Close");
  assert.match(t, /<button type="button" class="btn lsp-audio" aria-pressed=\{muted\(\) \? "false" : "true"\} onClick=\{toggleSound\}>\s*<Ic i=\{muted\(\) \? "i-speak-off" : "i-speak"\} class="ic s" \/>\s*<span>Sound<\/span>/, "one word, its state in aria-pressed alone");
  assert.doesNotMatch(t, />\s*\{muted\(\) \? "Unmute" : "Mute"\}/);
  assert.match(t, /\{soundBtn\(\)\}\s*\{takeoverBtn\(\)\}\s*\{keyboardBtn\(\)\}[\s\S]{0,120}?\{liveLink\(\)\}\s*\{stop\(\)\}/, "Sound, Take over, Open live view, Stop, then close");
  assert.match(t, /<Show when=\{runCloud\(\) && bigSrc\(\)\}>/, "the enlarged view's, a simulator's alone");
  assert.match(source("sync.ts"), /export async function readIntegrationSession\(session_id: string, limit\?: number, opts: \{ refreshLiveUrl\?: boolean \} = \{\}\)/);
  const css = source("thread/cua-preview.css");
  assert.match(css, /\.lsp-big \.btn\.lsp-audio\{display:inline-flex;[^}]*border-radius:var\(--u-r-pill,999px\)\}/, "a pill");
  assert.doesNotMatch(css, /aspect-ratio:9\/19\.5/, "never one phone's shape for every device");
  assert.match(css, /\.lsp-big \.btn\.lsp-audio\[aria-pressed="true"\]\{background:color-mix\(in srgb,var\(--u-text,var\(--text\)\) 20%,var\(--u-ground,var\(--ground\)\)\)/, "on: a tone past a pill at rest, never Light's --u-control, which is the ground itself");
});

test("a policy's refusal of a live view's frame is told apart from any other violation, provider by provider", () => {
  const BU = "https://live.browser-use.com/?wss=x";
  const RC = "https://ios-prod-20.run.cloud/?token=t";
  assert.equal(L.refusesLiveFrame({ effectiveDirective: "frame-src", blockedURI: "https://live.browser-use.com/?wss=x" }, BU), true);
  assert.equal(L.refusesLiveFrame({ violatedDirective: "child-src", blockedURI: "https://live.browser-use.com" }, BU), true);
  assert.equal(L.refusesLiveFrame({ effectiveDirective: "img-src", blockedURI: "https://live.browser-use.com/x.png" }, BU), false);
  assert.equal(L.refusesLiveFrame({ effectiveDirective: "frame-src", blockedURI: "https://docs.google.com/document/d/1" }, BU), false);
  assert.equal(L.refusesLiveFrame({ effectiveDirective: "frame-src", blockedURI: "https://live.browser-use.com.evil.example/" }, BU), false);
  assert.equal(L.refusesLiveFrame(null, BU), false);
  // Run Cloud's: any of its fleet's viewers, never Browser Use's view taken down with it (nor the other way).
  assert.equal(L.refusesLiveFrame({ effectiveDirective: "frame-src", blockedURI: "https://android-prod-3.run.cloud" }, RC), true);
  assert.equal(L.refusesLiveFrame({ effectiveDirective: "frame-src", blockedURI: "https://ios-prod-20.run.cloud/?token=t" }, BU), false);
  assert.equal(L.refusesLiveFrame({ effectiveDirective: "frame-src", blockedURI: "https://live.browser-use.com" }, RC), false);
  assert.equal(L.refusedProvider({ effectiveDirective: "frame-src", blockedURI: "https://api.run.cloud/" }), null);
  assert.equal(L.refusedProvider({ effectiveDirective: "frame-src", blockedURI: "https://ios-prod-20.run.cloud" }), "run_cloud");
});

test("the newest live view wins by seq; one heard again, or older, is dropped", () => {
  assert.deepEqual(L.nextLiveUrl(undefined, 1, "https://live.browser-use.com/?wss=a"), { seq: 1, url: "https://live.browser-use.com/?wss=a" });
  assert.deepEqual(L.nextLiveUrl({ seq: 1, url: "a" }, 2, "b"), { seq: 2, url: "b" }, "rotated");
  assert.equal(L.nextLiveUrl({ seq: 2, url: "b" }, 1, "a"), null, "an older one");
  assert.equal(L.nextLiveUrl({ seq: 2, url: "b" }, 2, "b"), null, "the same again");
  assert.equal(L.nextLiveUrl(undefined, 1, ""), null);
  assert.equal(L.nextLiveUrl(undefined, 1, null), null);
  // A hub started anew counts again: what a read says it holds now wins over a higher number heard before.
  assert.deepEqual(L.nextLiveUrl({ seq: 9, url: "old" }, 1, "fresh", true), { seq: 1, url: "fresh" }, "a read replaces");
  assert.equal(L.nextLiveUrl({ seq: 9, url: "same" }, 9, "same", true), null, "the same read again changes nothing");
});

test("Open live view never opens Browser Use's bare viewer, which connects to nothing without its query", () => {
  assert.equal(L.openableLiveUrl("https://live.browser-use.com/"), null);
  assert.equal(L.openableLiveUrl("https://live.browser-use.com"), null);
  assert.equal(L.openableLiveUrl("https://live.browser-use.com/?wss=x"), "https://live.browser-use.com/?wss=x");
  assert.equal(L.openableLiveUrl("https://live.browser-use.com#wss=x"), "https://live.browser-use.com#wss=x", "its v4 API's");
  assert.equal(L.openableLiveUrl("https://live.browser-use.com/#"), null);
  assert.equal(L.safeLiveUrl("https://live.browser-use.com#wss=wss%3A%2F%2Fx"), "https://live.browser-use.com/#wss=wss%3A%2F%2Fx", "opened whole in a new tab");
  assert.equal(L.openableLiveUrl("https://cloud.browser-use.com/live/7d1e"), "https://cloud.browser-use.com/live/7d1e");
  assert.equal(L.openableLiveUrl("https://live.run.cloud/v/x"), "https://live.run.cloud/v/x");
  assert.equal(L.openableLiveUrl(null), null);
  const t = code(liveSource());
  assert.match(t, /const liveUrl = \(\) => openableLiveUrl\(safeLiveUrl\(current\(\)\?\.live_url\)\);/);
  assert.match(t, /const expandable = \(\) => sandbox\(\) \|\| embeddable\(\);/, "a sandbox's pictures too");
  assert.match(t, /\(openUrl\(\) \|\| expandable\(\) \? 52 : 24\) \+ \(screens\(\)\.length > 1 \? switchH\(/, "the fold counts the row it draws (Open live view or Expand), then the switch");
});

test("the whole live view is held in memory alone: heard, read, let go with the session; never the disk or the outbox", () => {
  const t = code(liveSource());
  assert.match(t, /const liveUrls = new Map<string, \{ seq: number; url: string \}>\(\);/);
  assert.match(t, /onIntegrationLiveUrl\(\(f\) => keepLiveUrl\(f\.session_id, f\.seq, f\.live_url\)\)/);
  assert.match(t, /if \(answer\.live_url\) keepLiveUrl\(session, answer\.live_url_seq, answer\.live_url, true\);/, "a read replaces whatever number it has");
  assert.match(t, /if \(liveUrls\.delete\(id\)\) setLiveMoved/, "let go with the session (forgetGone)");
  assert.doesNotMatch(t, /localStorage|sessionStorage|indexedDB/);
  assert.match(t, /const openUrl = \(\) => \(sandbox\(\) \? null : safeLiveUrl\(liveFull\(\)\) \?\? liveUrl\(\)\);/, "Open live view opens the whole address while it is held; a sandbox's, which signs its viewer in, never");
  assert.match(t, /<Show when=\{openUrl\(\)\}>/);
  const engine = sync("src/engine.ts");
  assert.match(engine, /case "integration_session_live_url": \{[\s\S]*?this\.post\(\{ op: "integration_live_url", frame: live \}\);/);
  const disk = sync("src/disk.ts");
  assert.doesNotMatch(disk, /live_url|integration_session_live_url/, "never on the device's disk");
  assert.match(sync("src/client.ts"), /onIntegrationLiveUrl\(fn: \(frame: IntegrationSessionLiveUrlEvent\) => void\): \(\) => void/);
  assert.match(sync("src/client.ts"), /integrationSessionFrames\(session_id: string, limit\?: number, opts: \{ refresh_live_url\?: boolean \} = \{\}\): Promise<\{ session_id: string; frames: IntegrationPipFrameEvent\[\]; live_url\?: string; live_url_seq\?: number \}>/);
  assert.match(source("sync.ts"), /export function onIntegrationLiveUrl\(/);
  assert.match(source("sync.ts"), /export async function readIntegrationSession\(/);
});

test("watched, the live view is inert and passes the pointer through; the fold closed mounts none; an opened fold can Expand", () => {
  const t = code(liveSource());
  assert.match(t, /const LIVE_SANDBOX = "allow-scripts allow-same-origin allow-forms allow-popups";/);
  assert.match(t, /const WATCH_SANDBOX = "allow-scripts allow-same-origin allow-forms";/, "watched, it opens no window");
  assert.doesNotMatch(t, /allow-top-navigation/, "never this page's navigation");
  const frames = t.match(/<iframe[\s\S]*?\/>/g) ?? [];
  assert.equal(frames.length, 5, "the watched frame, the enlarged view's watched and taken-over frames, and a cloud sandbox's viewer watched and driven");
  for (const f of frames) {
    assert.match(f, /tabindex="-1"/.test(f) ? /sandbox=\{WATCH_SANDBOX\}/ : /sandbox=\{LIVE_SANDBOX\}/, f);
    assert.match(f, /referrerpolicy="no-referrer"/, f);
  }
  const own = frames.filter((f) => /onLoad=\{\(\) => setStreaming\(true\)\}/.test(f));
  assert.deepEqual(own.map((f) => /allow="([^"]*)"/.exec(f)?.[1] ?? null), [null, "clipboard-read; clipboard-write"], "a sandbox's viewer: nothing allowed while it is watched, the clipboard once it is driven");
  const watched = frames.filter((f) => /allow="autoplay"/.test(f));
  assert.equal(watched.length, 2);
  for (const f of watched) assert.match(f, /tabindex="-1"/, f);
  assert.equal(frames.filter((f) => /allow="autoplay; clipboard-read; clipboard-write"/.test(f)).length, 1, "taken over: paste too");
  assert.match(t, /<div class="lsp-live-wrap" inert data-device=\{device\(\) \? "" : undefined\} data-streaming=\{device\(\) && streaming\(\) \? "" : undefined\}>\s*<iframe ref=\{\(el\) => \(liveFrame = el\)\} class="lsp-frame" src=\{src\} title=\{`\$\{head\(\)\} live view`\} tabindex="-1"/);
  assert.match(t, /const watchSrc = \(\) => \(big\(\) \? null : embedSrc\(\{ interactive: false, fit: props\.phone \|\| form\(\) === "tile" \|\| form\(\) === "fold" \}\)\);/, "one viewer at a time");
  assert.match(t, /if \(!active\(\)\) return null;/, "only while it runs");
  assert.match(t, /if \(!provider \|\| provider !== providerOfKind\(current\(\)\?\.kind \?\? ""\) \|\| framesRefused\(\)\.has\(provider\)\) return null;/, "its own provider's viewer alone, never once that provider's frame was refused");
  assert.match(t, /<Show when=\{foldShown\(\)\}>[\s\S]*?\{picture\("cua-pic cua-pic-f", watchFrame\)\}[\s\S]*?class="btn lsp-expand"[\s\S]*?Expand/, "mounted only in the opened fold, with Expand");
  assert.match(t, /<div class="lsp-stage" data-screen=\{desktop\(\) \? "desktop" : sandbox\(\) \? "phone" : undefined\}>\s*<button type="button" class="cua-open"[\s\S]*?<\/button>\s*\{watchFrame\(\)\}\s*<\/div>/, "laid over the picture beside the expand button, never inside it");
  const css = source("thread/cua-preview.css");
  assert.match(css, /\n\.lsp-live-wrap\{position:absolute;inset:0;[^}]*pointer-events:none\}/);
  assert.match(css, /\n\.lsp-live-wrap\[data-takeover\]\{pointer-events:auto\}/, "no box drawn round a frame taken over: the pressed pill says it");
  assert.match(css, /\n\.cua-pv\.lsp\[data-form="wide"\]>\.lsp-stage\{grid-area:pic\}/);
});

test("Take over is the enlarged view's one button: Hand back once taken, focused, and off again on close, a switch or a stop", () => {
  const t = code(liveSource());
  // Every kind says what the press does next (ui-spec 4): the same node, never a pressed `Take over`.
  const btn = /const takeoverBtn = [\s\S]*?<\/button>/.exec(t)[0];
  assert.match(btn, /<button type="button" class="btn lsp-takeover" data-taken=\{taken\(\) \? "" : undefined\}/);
  assert.match(btn, /asking\(\) === "human" \? "Taking over" : taken\(\) \? "Hand back" : "Take over"/);
  assert.doesNotMatch(btn, /aria-pressed/);
  assert.equal(btn.match(/<button/g).length, 1);
  assert.match(t, /const taken = \(\) => \(sandbox\(\) \? human\(\) : takeover\(\)\);/);
  assert.match(t, /if \(!sandbox\(\)\) return void setTakeover\(!takeover\(\)\);/, "Run Cloud's and Browser Use's ask the hub nothing");
  assert.doesNotMatch(t, /"Watch"/);
  const css = source("thread/cua-preview.css");
  assert.match(css, /\.btn\.lsp-takeover\[data-taken\]\{background:var\(--u-button,var\(--button\)\);color:var\(--u-on-button,var\(--on-button\)\);--u-wash:var\(--u-wash-pri\)\}/, "pressed: the solid pill in both modes, and its hover step");
  assert.match(css, /\n\.lsp-big\{container-type:inline-size\}\n@container \(max-width:520px\)\{\.lsp-big>\.cua-hd\{flex-wrap:wrap;row-gap:8px\}\.lsp-big>\.cua-hd>\.cua-h\{flex:1 1 0;max-width:max-content\}\.lsp-big>\.cua-hd>\.cua-tools\{flex:1 1 100%;flex-wrap:wrap\}/, "a narrow view's title keeps a row of its own, by the view's own width");
  assert.match(css, /@container \(max-width:520px\)\{\.lsp-big>\.cua-hd:has\(>\.lsp-said\)>\.cua-h\{flex:1 1 0\}\.lsp-big>\.cua-hd>\.lsp-said\{margin-inline-start:auto\}\}/, "what it says stands at the row's end, so its OS never moves");
  assert.doesNotMatch(css, /@media \(max-width:520px\)\{\.lsp-big/, "never the viewport's width");
  assert.match(t, /const \[takeover, setTakeover\] = createSignal\(false/);
  assert.match(t, /const closeBig = \(byHand = true\) => \{\s*setBig\(false\);\s*setTakeover\(false\);/, "closed");
  assert.match(t, /createEffect\(sessionId, \(_, was\) => void \(was !== undefined && \(endTakeover\(\), resetDevice\(\), giveBack\(\)\)\)\);/, "another session");
  assert.match(t, /createEffect\(active, \(on\) => void \(!on && \(endTakeover\(\), setHere\(null\), \(mine = null\)\)\)\);/, "no longer running");
  assert.match(t, /const endTakeover = \(\) => \{\s*if \(!untrack\(takeover\)\) return;\s*setTakeover\(false\);\s*if \(untrack\(big\)\) queueMicrotask\(\(\) => bigEl\?\.querySelector<HTMLElement>\("\.cua-big-x"\)\?\.focus/, "ended by itself: the focus goes to Close, never the body");
  assert.match(t, /setFoldSuppressed\(false\);\s*setTakeover\(false\);/, "another thread");
  assert.match(t, /<>\s*\{takeover\(\) \? \(\s*<div class="lsp-live-wrap" data-takeover="" [^>]*>\s*<iframe ref=\{\(el\) => \(\(bigFrame = el\), \(liveFrame = el\)\)\}/, "switched as Take over is pressed, even on the same address (Run Cloud's)");
  assert.match(t, /bigFrame\?\.isConnected && bigFrame\.focus\(\{ preventScroll: true \}\)/, "focused as it comes");
  assert.match(t, /document\.addEventListener\("securitypolicyviolation", \(e\) => \{\s*const refused = refusedProvider\(e\);\s*if \(refused && !untrack\(framesRefused\)\.has\(refused\)\) setFramesRefused/, "per provider");
});

test("the stand-in's live views are the demo's own pages on this origin, framed by the harness alone, never by liveEmbedUrl", () => {
  const t = code(liveSource());
  assert.match(t, /const HARNESS_EMBED_PATH = "\/__demo\/live-browser";/);
  assert.match(t, /const HARNESS_DEVICE_PATH = "\/__demo\/live-device";/);
  assert.match(t, /const HARNESS_DESKTOP_PATH = "\/__demo\/live-desktop";/);
  assert.match(t, /if \(u\.origin !== location\.origin\) return null;\s*if \(u\.pathname === HARNESS_EMBED_PATH\) return embedParams\(u, opts\);\s*if \(u\.pathname === HARNESS_DEVICE_PATH\) return runCloudEmbedParams\(u\);\s*if \(u\.pathname === HARNESS_DESKTOP_PATH\) \{\s*if \(opts\.interactive\) u\.searchParams\.set\("drive", "1"\);\s*return u\.href;\s*\}\s*return null;/);
  assert.match(t, /if \(f\) return id && !deadFixtureViews\.has\(id\) \? harnessEmbedUrl\(f\.embedUrls\?\.\[id\], opts\) : null;/);
  assert.equal(L.liveEmbedUrl("http://127.0.0.1:4100/__demo/live-browser?site=northwind", { interactive: false }), null);
  assert.equal(L.liveEmbedUrl("http://127.0.0.1:4100/__demo/live-device?platform=ios", { interactive: false }), null);
  const fx = readFileSync(resolve(SRC, "demo/sessionFixtures.ts"), "utf8");
  assert.match(fx, /embeds\[ID\.browser\] = "\/__demo\/live-browser\?site=northwind";/);
  assert.match(fx, /embeds\[ID\.ios\] = "\/__demo\/live-device\?platform=ios";/);
  assert.match(fx, /embeds\[ID\.android\] = "\/__demo\/live-device\?platform=android";/);
  assert.match(fx, /embedUrls: embeds/);
  const demo = readFileSync(resolve(HERE, "../demo/run.mjs"), "utf8");
  assert.match(demo, /if \(path === "\/__demo\/live-browser" && req\.method === "GET"\)/);
  assert.match(demo, /if \(path === "\/__demo\/live-device" && req\.method === "GET"\)/);
  assert.match(demo, /parent\.postMessage\(msg, location\.origin\)/, "the stand-in speaks to its framing page's origin alone");
  assert.match(demo, /e\.data\.type !== "run-cloud:audio-control"/);
});

test("the live view's CSS keeps to tokens, a finger's 44px, no bare 32px, no mid-dots", () => {
  const css = source("thread/cua-preview.css");
  const live = css.slice(css.indexOf("/* A session's live view (Browser Use's viewer, a Run Cloud simulator's stream)"));
  assert.ok(live.length > 100);
  assert.doesNotMatch(live, /#[0-9a-f]{3,8}\b/i, "colours by token alone");
  assert.doesNotMatch(live, /\b32px\b/);
  assert.doesNotMatch(live, /[·•]/);
  assert.match(css, /@media \(pointer:coarse\)\{[^\n]*\.lsp \.btn,\.lsp-big \.btn\{height:auto;min-height:var\(--u-tap,44px\)\}/, "Take over and Expand take a finger's 44px");
  const t = liveSource();
  assert.doesNotMatch(t, /[·•]/);
});

test("the contact sheet frames the live views: PiP, Watch, Take over and its sound, the phone's fold and Expand, the end, the switch, the picture alone", () => {
  const shots = readFileSync(resolve(HERE, "ni-p4-shots.mjs"), "utf8");
  for (const s of ["browser-live-pip", "browser-live-big-watch", "browser-live-big-takeover", "browser-live-fold-open", "browser-live-fold-expand", "ios-live-pip", "ios-live-fold-closed", "ios-live-fold-open", "ios-live-big-watch", "ios-live-big-takeover", "ios-live-big-landscape", "ios-live-ended", "ipad-live-pip", "ipad-live-big", "ipad-live-big-landscape", "ios-picture-fallback", "ios-browser-switch-browser", "ios-browser-switch"]) assert.match(shots, new RegExp(`await shot\\("${s}"`), s);
  assert.match(shots, /liveFrames/, "each shot says the frames it drew");
});

// ── Backlog (itm_01MADT38BPKWC2JE4J712MXMGH, #45427 r1/r2 + #45355): the pace eases, a return's drain, a lost tail, a wake in the back ──

test("r1 + r2 + #45355: a clean recovery's frames in order ease the pace; a return's window; a tail past the newest here is a gap", () => {
  assert.equal(L.CALM_PIPS, 3);
  const c = (count) => ({ count, since: NOW });
  assert.deepEqual(L.calmAfterPip(null, false, NOW), { calm: null, relax: false }, "nothing watched");
  assert.deepEqual(L.calmAfterPip(undefined, false, NOW), { calm: null, relax: false });
  assert.deepEqual(L.calmAfterPip(c(0), false, NOW + 1_000), { calm: c(1), relax: false });
  assert.deepEqual(L.calmAfterPip(c(1), false, NOW + 2_000), { calm: c(2), relax: false });
  assert.deepEqual(L.calmAfterPip(c(2), false, NOW + 3_000), { calm: c(3), relax: false }, "P2-1: three in order, but only 3s on: still watched");
  assert.deepEqual(L.calmAfterPip(c(9), false, NOW + 29_999), { calm: c(10), relax: false }, "never sooner than the pace's first wait");
  assert.deepEqual(L.calmAfterPip(c(9), false, NOW + 30_000), { calm: null, relax: true }, "enough frames and 30s of calm let the pace go");
  assert.deepEqual(L.calmAfterPip(c(1), false, NOW + 60_000), { calm: c(2), relax: false }, "a long while with too few frames: still watched");
  assert.deepEqual(L.calmAfterPip(c(9), true, NOW + 60_000), { calm: null, relax: false }, "a gap ends the watch, the pace kept");
  assert.deepEqual(L.calmAfterPip(c(9), false, NOW - 1), { calm: { count: 10, since: NOW - 1 }, relax: false }, "a clock that went back: the calm counts from now");
  assert.equal(L.RETURN_JOIN_MS, 5_000);
  assert.equal(L.inReturn(null, NOW), false, "no return");
  assert.equal(L.inReturn(NOW, NOW), true);
  assert.equal(L.inReturn(NOW - 4_999, NOW), true);
  assert.equal(L.inReturn(NOW - 5_000, NOW), false, "a while after: a glance's, paced");
  assert.equal(L.inReturn(NOW + 1_000, NOW), false, "a clock that went back");
  assert.equal(L.inReturn(Number.NaN, NOW), false);
  assert.deepEqual(L.tailGap(11, 13), { lastSeq: 11, nextSeq: 13 }, "12 never heard");
  assert.equal(L.tailGap(11, 12), null, "the next one: no gap");
  assert.equal(L.tailGap(11, 11), null, "the hub has nothing newer");
  assert.equal(L.tailGap(11, 4), null, "a hub that started its count anew is no gap");
  assert.equal(L.tailGap(null, 13), null, "nothing here");
  assert.equal(L.tailGap(11, null), null, "nothing read");
});

/**
 * A congested spell (a gap read at once, another 30s on: the wait doubled to 60s, its hole covered at the first try),
 * `inOrder` frames in order spread over `calmMs`, then an isolated gap a second later: the reads.
 */
async function calmRun(t, inOrder, calmMs) {
  const v = await wakeWorld(t);
  v.frame(false);
  v.frame();
  await v.settle();
  v.later(30_000);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 3, "a congested spell's gaps: read at their pace, the wait now 60s");
  for (let i = 0; i < inOrder; i++) {
    v.later(calmMs / inOrder);
    v.frame();
    await v.settle();
  }
  v.later(1_000);
  v.frame(false);
  v.frame();
  await v.settle();
  return v.reads();
}

test("r1: a hole read covered at the first try, then frames in order for 30s, let the pace go", async (t) => {
  assert.equal(await calmRun(t, 3, 30_000), 4, "the line well again: an isolated gap reads at once, never after the 60s left over");
});

test("r1 P2-1 (R1 #49654): frames in order alone are not yet well: under 30s of calm, the next gap waits on its pace", async (t) => {
  assert.equal(await calmRun(t, 5, 20_000), 3);
});

test("r1: two frames in order are not yet well, however long: the next gap waits on its pace", async (t) => {
  assert.equal(await calmRun(t, 2, 40_000), 3);
});

test("r1 P2-1 (R1 #49654): a line losing 1 frame in 5 at about 1/s keeps its hole reads 30s or more apart, the wait doubling", async (t) => {
  const v = await wakeWorld(t);
  const at = [];
  let seen = v.reads();
  for (let i = 1; i <= 800; i++) {
    v.later(1_000);
    v.frame(i % 5 !== 0);
    await v.settle();
    if (v.reads() > seen) {
      seen = v.reads();
      at.push(v.w.now);
    }
  }
  const gaps = at.slice(1).map((now, i) => now - at[i]);
  const want = [30_000, 60_000, 120_000, 240_000, 300_000];
  assert.ok(gaps.length >= want.length, `${gaps.length} paced reads`);
  want.forEach((w, i) => assert.ok(gaps[i] >= w && gaps[i] < w + 5_000, `wait ${i}: ${gaps[i]}ms, want ${w}ms`));
  assert.ok(gaps.every((g) => g >= 30_000), "never sooner than the pace's first wait");
});

test("r1: a hole read that fell short never eases the pace, however many frames in order follow", async (t) => {
  const v = await wakeWorld(t);
  v.frame(false);
  v.frame();
  v.frame(false);
  v.frame(false);
  await v.settle();
  assert.deepEqual(v.w.reads.at(-1), ["ses_a", 3], "fell short: 11 still missing");
  v.later(30_000);
  v.frame();
  await v.settle();
  assert.deepEqual(v.w.reads.at(-1), ["ses_a", 7], "the pace's next read covers it, with its shortfall");
  for (let i = 0; i < 5; i++) {
    v.later(7_000);
    v.frame();
    await v.settle();
  }
  v.later(1_000);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 3, "not a first-try recovery: the pace holds");
});

test("r2: on the iOS and Android apps, a gap the drain shows after the app's resume is that return's own, read at once, once", async (t) => {
  const v = await wakeWorld(t, { kind: "ios" });
  // A congested moment just before: a gap read, the pace set (30s).
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 2);
  v.later(2_000);
  v.hide();
  v.later(6_000);
  // The app's resume says the return while the page is still hidden; the line then drains past frames it missed.
  v.resumed();
  await v.settle();
  assert.equal(v.probes(), 1, "the return's probe: nothing past the newest yet");
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 3, "within the return's window: its hole at once, never paced, the page still hidden");
  assert.deepEqual(v.w.reads.at(-1), ["ses_a", 3]);
  v.later(1_000);
  v.show();
  await v.settle();
  assert.equal(v.reads(), 3, "shown late: nothing more");
  // Another gap a moment later is a live one again: paced.
  v.later(1_000);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 3, "once a return: the next gap keeps to the pace");
});

test("r2: a page already shown when the app's resume comes reads the drain's gap at once too", async (t) => {
  const v = await wakeWorld(t, { kind: "android" });
  v.frame(false);
  v.frame();
  await v.settle();
  v.later(2_000);
  v.hide();
  v.later(6_000);
  v.show();
  v.resumed();
  await v.settle();
  assert.equal(v.probes(), 1, "one return, one probe");
  v.later(2_000);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 3, "the drain lands inside the return's window: read at once");
  v.later(4_000);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 3, "past it: paced");
});

test("#45355: a burst's tail the hub dropped from an idle session is found by the return's probe and read once", async (t) => {
  const v = await wakeWorld(t);
  v.later(1_000);
  v.frame();
  v.frame(false);
  v.frame(false);
  await v.settle();
  assert.equal(v.reads(), 1, "no later frame shows the gap: nothing known while shown");
  v.hide();
  v.later(60_000);
  v.show();
  await v.settle();
  assert.deepEqual(v.w.reads.slice(-2), [["ses_a", 1], ["ses_a", 3]], "the hub's newest alone, then the hole between");
  assert.deepEqual(v.frames().map((f) => f.seq).slice(-3), [11, 12, 13]);
  v.later(10_000);
  v.hide();
  v.later(60_000);
  v.show();
  await v.settle();
  assert.equal(v.reads(), 2, "filled: the next return probes alone");
  assert.equal(v.probes(), 2);
});

test("#45355: a return with a gap open reads its hole alone, no probe first; a return before the line is back probes nothing", async (t) => {
  const v = await wakeWorld(t);
  v.later(1_000);
  v.hide();
  v.later(60_000);
  v.frame(false);
  v.frame();
  v.show();
  await v.settle();
  assert.equal(v.probes(), 0, "a hole read reads the hub's newest too");
  assert.equal(v.reads(), 2);
  v.later(10_000);
  v.hide();
  v.later(60_000);
  v.w.status = { line: "connecting", caughtUp: false };
  v.show();
  await v.settle();
  assert.equal(v.w.reads.length, 2, "the line not caught up: nothing, its catch-up reads the 40");
  v.w.status = { line: "open", caughtUp: true };
  v.w.newLine();
  v.w.caughtUp();
  await v.settle();
  assert.deepEqual(v.w.reads.at(-1), ["ses_a", 40]);
});

test("#45355: a catch-up while the page is hidden (a native shell's pillsyncwake) reads the strip's 40 only once it is shown", async (t) => {
  const v = await wakeWorld(t, { kind: "ios" });
  v.later(10_000);
  v.hide();
  v.later(60_000);
  v.w.newLine();
  v.w.caughtUp();
  await v.settle();
  assert.equal(v.w.reads.length, 1, "nothing read in the back");
  v.resumed();
  await v.settle();
  assert.deepEqual(v.w.reads.slice(1), [["ses_a", 40]], "the owed catch-up's 40 as the app comes back, no probe besides");
  v.show();
  v.fire("focus");
  await v.settle();
  assert.equal(v.w.reads.length, 2, "read once");
  // Owed while the line is not back yet: its own catch-up reads, once, as the page is shown.
  v.later(10_000);
  v.hide();
  v.later(60_000);
  v.w.newLine();
  v.w.caughtUp();
  v.w.status = { line: "connecting", caughtUp: false };
  await v.settle();
  v.show();
  await v.settle();
  assert.equal(v.w.reads.length, 2, "not caught up: nothing yet");
  v.w.status = { line: "open", caughtUp: true };
  v.w.newLine();
  v.w.caughtUp();
  await v.settle();
  assert.deepEqual(v.w.reads.slice(2), [["ses_a", 40]], "its catch-up reads, once");
  // A glance with a wake in it still reads what is owed.
  v.later(10_000);
  v.hide();
  v.later(1_000);
  v.w.newLine();
  v.w.caughtUp();
  await v.settle();
  assert.equal(v.w.reads.length, 3);
  v.show();
  await v.settle();
  assert.deepEqual(v.w.reads.slice(3), [["ses_a", 40]]);
});

test("m1 (R1 #49654): a return whose probe finds a tail still reads the drain's gap after it at once, once", async (t) => {
  const v = await wakeWorld(t);
  // A congested moment just before: a gap read, the pace set (30s).
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 2);
  v.later(2_000);
  v.hide();
  v.later(6_000);
  // A burst's tail the line never brought: the hub has it, nothing heard.
  v.frame(false);
  v.frame(false);
  v.show();
  await v.settle();
  assert.deepEqual(v.w.reads.slice(-2), [["ses_a", 1], ["ses_a", 3]], "the probe finds the tail, read at once as the return's own");
  // The drain's gap, inside the return's window: the window was not spent on the tail.
  v.later(2_000);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 4, "the drain's gap at once, past the pace");
  v.later(1_000);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 4, "the window skips the pace once: the next gap keeps to it");
});

test("m4 (R1 #49654): a catch-up landing after the app's resume but before the page says it is shown reads at once", async (t) => {
  const v = await wakeWorld(t, { kind: "ios" });
  v.later(10_000);
  v.hide();
  v.later(60_000);
  v.resumed();
  await v.settle();
  assert.equal(v.probes(), 1, "the return's probe");
  v.later(1_000);
  v.w.newLine();
  v.w.caughtUp();
  await v.settle();
  assert.deepEqual(v.w.reads.slice(-1), [["ses_a", 40]], "the app is in front: its 40, never owed");
  v.show();
  v.fire("focus");
  await v.settle();
  assert.equal(v.reads(), 2, "shown late: nothing owed, nothing more");
});

// ── Follow-up (itm_01MAENWTS2XFHW5W6ADZNF781B, #49890 m-a/m-b + the tile): a hide closes a return; a drain keeps the pace; the tile's return ──

test("#49890 m-a: a hide within a return's window closes it: a glance after it keeps to the gap's pace", async (t) => {
  const v = await wakeWorld(t);
  // A congested moment just before: a gap read, the pace set (30s).
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 2);
  v.later(2_000);
  v.hide();
  v.later(6_000);
  v.show();
  await v.settle();
  assert.equal(v.probes(), 1, "a return: its probe");
  // Put away again a moment later; the line drops a frame in the back; shown after a glance.
  v.later(1_000);
  v.hide();
  v.frame(false);
  v.frame();
  await v.settle();
  v.later(1_000);
  v.show();
  await v.settle();
  assert.equal(v.reads(), 2, "the window closed with the hide: a glance's gap waits on its pace");
  v.later(21_000);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 3, "its pace up: read");
});

test("#49890 m-a: a catch-up in the back after a hide within a return's window is owed, never read hidden", async (t) => {
  const v = await wakeWorld(t, { kind: "ios" });
  v.later(10_000);
  v.hide();
  v.later(60_000);
  v.resumed();
  v.show();
  await v.settle();
  assert.equal(v.probes(), 1, "the return's probe");
  v.later(1_000);
  v.hide();
  v.later(1_000);
  v.w.newLine();
  v.w.caughtUp();
  await v.settle();
  assert.equal(v.reads(), 1, "hidden again: the catch-up waits, never read in the back");
  v.later(1_000);
  v.show();
  await v.settle();
  assert.deepEqual(v.w.reads.at(-1), ["ses_a", 40], "owed: its 40 as the page is shown");
  assert.equal(v.reads(), 2);
});

test("#49890 m-b: a return's drain with no wait left reads at once and leaves the pace as it was; the next real gap paces anew", async (t) => {
  const v = await wakeWorld(t);
  // A gap read: the pace set (30s, from NOW).
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 2);
  v.later(40_000);
  v.hide();
  v.later(10_000);
  v.show();
  await v.settle();
  assert.equal(v.probes(), 1, "a return at NOW+50s: its probe");
  // The drain's gap, the pace's wait over (but within twice it, so a live read would double it to 60s).
  v.later(1_000);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 3, "the return's own drain: read at once");
  // 11s past the drain, a minute past the last live gap read: the pace starts anew (30s), never the 60s the drain
  // would have armed.
  v.later(10_000);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 4, "the next real gap: read, the pace anew");
  v.later(20_000);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 4, "within its 30s: paced");
  v.later(11_000);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 5, "30s on: read");
});

test("#49890 m-b: a return's window skips the pace once even with no wait left: the drain's next gap arms it", async (t) => {
  const v = await wakeWorld(t);
  v.later(1_000);
  v.hide();
  v.later(60_000);
  v.show();
  await v.settle();
  assert.equal(v.probes(), 1);
  v.later(1_000);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 2, "the drain's gap, no pace yet: read, the pace left alone");
  v.later(1_000);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 3, "the next gap, still within the window: a live one, read and paced");
  v.later(1_000);
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.reads(), 3, "never a run of unpaced reads within the window");
});

test("the tile, its strip closed: a return reads the hub's newest alone, so a last frame the line dropped shows; a glance reads nothing", async (t) => {
  const v = await wakeWorld(t, { limit: 1 });
  assert.deepEqual(v.w.reads, [["ses_a", 1]], "the tile's own first read: the newest alone");
  v.later(1_000);
  v.frame();
  v.frame(false);
  await v.settle();
  assert.equal(v.frames().at(-1).seq, 11, "the line never brought 12: the tile is stale");
  v.hide();
  v.later(2_000);
  v.show();
  v.fire("focus");
  await v.settle();
  assert.equal(v.w.reads.length, 1, "a glance and a bare focus read nothing");
  v.later(10_000);
  v.hide();
  v.later(60_000);
  v.show();
  v.fire("focus");
  await v.settle();
  assert.deepEqual(v.w.reads.slice(1), [["ses_a", 1]], "a return: the hub's newest alone, once");
  assert.equal(v.frames().at(-1).seq, 12, "the tile shows the last frame");
  assert.equal(v.reads(), 0, "never the strip's 40 nor a hole");
  v.later(10_000);
  v.hide();
  v.later(60_000);
  v.show();
  await v.settle();
  assert.equal(v.w.reads.length, 3, "each return probes once");
  v.dispose();
  assert.equal(v.doc.listeners, 0, "let go with the tile");
  assert.equal(v.win.listeners, 0);
});

test("the tile: a catch-up reads the newest alone; one a moment after on the same line reads nothing; one in the back is owed", async (t) => {
  const v = await wakeWorld(t, { kind: "ios", limit: 1 });
  v.later(30_000);
  v.resumed();
  await v.settle();
  assert.equal(v.w.reads.length, 1, "a resume after a sheet reads nothing");
  v.frame(false);
  v.w.newLine();
  v.w.caughtUp();
  await v.settle();
  assert.deepEqual(v.w.reads.slice(1), [["ses_a", 1]], "the line back: the newest alone");
  assert.equal(v.frames().at(-1).seq, 11);
  v.later(500);
  v.w.caughtUp();
  await v.settle();
  assert.equal(v.w.reads.length, 2, "same line, a moment after: nothing");
  v.later(10_000);
  v.hide();
  v.later(60_000);
  v.frame(false);
  v.w.newLine();
  v.w.caughtUp();
  await v.settle();
  assert.equal(v.w.reads.length, 2, "nothing read in the back");
  v.resumed();
  v.show();
  v.fire("focus");
  await v.settle();
  assert.deepEqual(v.w.reads.slice(2), [["ses_a", 1]], "owed: read once as the app comes back, no probe besides");
  assert.equal(v.frames().at(-1).seq, 12);
});

test("#51203 m1: a catch-up in the back while the tile has no session (its strip open) is never owed once it has one again", async (t) => {
  const v = await wakeWorld(t, { limit: 1 });
  const wake = async () => {
    v.w.newLine();
    v.w.caughtUp();
    await v.settle();
  };
  const glance = async () => {
    v.later(10_000);
    v.hide();
    v.later(1_000);
  };
  // Heard with none, the tile's session back before the page is shown.
  v.setSession(null);
  await v.settle();
  await glance();
  await wake();
  v.setSession("ses_a");
  await v.settle();
  v.show();
  v.fire("focus");
  await v.settle();
  assert.equal(v.w.reads.length, 1, "nothing owed: a glance reads nothing");
  // Owed to a session that went before the page was shown: gone with it.
  await glance();
  await wake();
  v.setSession(null);
  await v.settle();
  v.show();
  await v.settle();
  v.setSession("ses_a");
  await v.settle();
  v.fire("focus");
  await v.settle();
  assert.equal(v.w.reads.length, 1, "let go as the page is shown with none: a bare focus reads nothing");
  // With its session throughout, it is owed as before.
  await glance();
  await wake();
  v.show();
  await v.settle();
  assert.deepEqual(v.w.reads.slice(1), [["ses_a", 1]], "owed to the tile that has one");
});

test("the tile of a session its strip read in full: never a gap's hole; a return with a gap open probes the newest alone", async (t) => {
  const v = await wakeWorld(t, { limit: 1 });
  // The strip opened (its 40) and closed again.
  await v.Store.hydrateFrames("ses_a", 40, true);
  await v.settle();
  const before = v.w.reads.length;
  v.frame(false);
  v.frame();
  await v.settle();
  assert.equal(v.w.reads.length, before, "a live gap: the tile reads no hole (the strip reads its 40 as it opens)");
  v.later(10_000);
  v.hide();
  v.later(60_000);
  v.frame(false);
  v.show();
  await v.settle();
  assert.deepEqual(v.w.reads.slice(before), [["ses_a", 1]], "a return with a gap open: the newest alone, no hole after it");
  assert.equal(v.frames().at(-1).seq, 13);
});

test("the preview wires its tile's wake while its strip is closed, the strip's own while open; only the strip reads holes", () => {
  const store = code(liveSource());
  assert.match(store, /const tileWake = createMemo\(\(\) => \(props\.shotsOpen === sessionId\(\) \? null : sessionId\(\)\)\);\s*const lacking = useLiveViewRetry\(current\);\s*useFramesOnWake\(tileWake, 1, lacking\);/);
  assert.match(store, /const strip = limit >= STRIP_MOST;/);
  assert.match(store, /if \(!strip \|\| !id \|\| !gap \|\| reading\.has\(id\) \|\| !lineCaughtUp\(\)\) return;/, "a tile never reads a hole, nor moves the pace");
  assert.match(store, /else if \(next\.back && strip && gapped\.has\(id\)\) fill\(false\);\s*else if \(next\.back\) probe\(id\);/, "a tile's return with a gap open probes");
  assert.match(store, /if \(signal === "hidden"\) returnAt = null;/, "#49890 m-a");
  assert.match(store, /if \(!joined && inReturn\(returnAt, now\)\) joined = true;\s*else paced\.set\(id, nextGapPace\(paced\.get\(id\), now\)\);/, "#49890 m-b");
});

// ── #80824: a live view missed at the start (a slow line, a relay) is kept early, and asked for again ────────────────

const SIM_VIEW = (token) => `https://ios-prod-20.run.cloud/?device=d&token=${token}`;
const simRow = (id, more = {}) => ({ id, kind: "run_cloud_ios", state: "active", live_url: "https://ios-prod-20.run.cloud/", ...more });

/**
 * `wakeWorld` with the store's own waits (1s and more) held by hand: `tick(ms)` moves the clock and runs what came due.
 * `rows`: the sessions' whole rows. `retry()` draws the preview's own part for `session`; its `dispose` takes it down.
 */
async function liveWorld(t, rows = [simRow("ses_a")], { kind = "web", hidden = false } = {}) {
  const real = { set: globalThis.setTimeout, clear: globalThis.clearTimeout };
  const waits = new Map();
  let nth = 0;
  t.after(() => Object.assign(globalThis, { setTimeout: real.set, clearTimeout: real.clear }));
  const v = await wakeWorld(t, { kind, hidden, open: false, limit: 1, sessions: [] });
  globalThis.setTimeout = (fn, ms = 0, ...a) => {
    if (ms < 1_000) return real.set(fn, ms, ...a);
    const id = `held-${++nth}`;
    waits.set(id, { at: v.w.now + ms, fn });
    return id;
  };
  globalThis.clearTimeout = (id) => (waits.delete(id) ? undefined : real.clear(id));
  const solid = await import(SOLID);
  const setRows = async (next) => {
    v.w.setRows(next);
    await v.settle();
  };
  await setRows(rows);
  return {
    ...v, waits, setRows,
    tick: async (ms) => {
      // What was just changed first: a wait it begins counts from now.
      await v.settle();
      const end = v.w.now + ms;
      for (;;) {
        const due = [...waits].filter(([, w]) => w.at <= end).sort((x, y) => x[1].at - y[1].at)[0];
        if (!due) break;
        waits.delete(due[0]);
        v.w.now = due[1].at;
        due[1].fn();
        await v.settle();
      }
      v.w.now = end;
      await v.settle();
    },
    /** The preview's own part: its first read, its retries, its view; `wake`: its tile's wake too, wired as it wires it. */
    retry: async (row = rows[0], wake = false) => {
      const [current, setCurrent] = solid.createSignal(row);
      let part;
      solid.createRoot((dispose) => {
        const id = () => current()?.id ?? null;
        part = { dispose, setCurrent, view: v.Store.useLiveViewUrl(id), lacking: v.Store.useLiveViewRetry(current) };
        if (wake) v.Store.useFramesOnWake(id, 1, part.lacking);
      });
      void v.Store.hydrateFrames(row.id, 1, true);
      await v.settle();
      return part;
    },
  };
}

test("#80824: a session should have a live view while it runs, its provider streams it, and none is held or over", () => {
  for (const kind of ["run_cloud_ios", "run_cloud_android", "browser_use_cloud"]) {
    assert.equal(L.lacksLiveView({ kind, state: "active" }, false, false), true, kind);
    assert.equal(L.lacksLiveView({ kind, state: "active" }, true, false), false, "held");
    assert.equal(L.lacksLiveView({ kind, state: "active" }, false, true), false, "its viewer said it is over");
    for (const state of ["stopping", "stopped", "reaped", "teardown_failed"]) assert.equal(L.lacksLiveView({ kind, state }, false, false), false, state);
  }
  for (const kind of ["vault_unlock", "future_kind"]) assert.equal(L.lacksLiveView({ kind, state: "active" }, false, false), false, kind);
  assert.equal(L.lacksLiveView(null, false, false), false);
  assert.deepEqual([0, 1, 2, 3, 4, 99].map(L.liveRetryWait), [1_000, 2_000, 4_000, 8_000, null, null], "four, then no more");
});

test("#80824: views no row came for go by age, and the oldest first past the most held", () => {
  const at = (n, more = []) => new Map([...Array.from({ length: n }, (_, i) => [`s${i}`, NOW]), ...more]);
  assert.deepEqual(L.staleEarly(at(2), NOW + L.EARLY_LIVE_MS - 1), []);
  assert.deepEqual(L.staleEarly(at(2, [["late", NOW + 1]]), NOW + L.EARLY_LIVE_MS), ["s0", "s1"]);
  assert.deepEqual(L.staleEarly(at(L.EARLY_LIVE_MOST + 2), NOW), ["s0", "s1"]);
  assert.deepEqual(L.staleEarly(at(1), NOW - 1), ["s0"], "a clock that went back holds none longer");
});

test("#80824: a live view heard before its session's row is kept, there as the row draws, and goes with the session", async (t) => {
  const v = await liveWorld(t, [simRow("ses_b")]);
  v.w.liveUrl({ session_id: "ses_a", seq: 5, live_url: SIM_VIEW("early") });
  await v.settle();
  assert.equal(v.liveView(), SIM_VIEW("early"), "kept, though the rows have loaded without it");
  await v.setRows([simRow("ses_b"), simRow("ses_a")]);
  await v.tick(10 * L.EARLY_LIVE_MS);
  assert.equal(v.liveView(), SIM_VIEW("early"), "its row came: held while it runs");
  assert.equal(v.reads() + v.probes(), 0, "nothing had to be read");
  await v.setRows([simRow("ses_b")]);
  assert.equal(v.liveView(), null, "gone with its session");
  v.w.live = { live_url: SIM_VIEW("stale"), live_url_seq: 9 };
  await v.Store.hydrateFrames("ses_a", 1, true);
  await v.settle();
  assert.equal(v.liveView(), null, "a read that answers after the end never brings it back");
  assert.equal(v.waits.size, 0, "no wait left behind");
});

test("#80824: a live view no row ever comes for is let go by itself, and no more than the most are held", async (t) => {
  const v = await liveWorld(t, []);
  v.w.liveUrl({ session_id: "ses_a", seq: 1, live_url: SIM_VIEW("orphan") });
  await v.tick(L.EARLY_LIVE_MS - 1);
  assert.equal(v.liveView(), SIM_VIEW("orphan"));
  await v.tick(1);
  assert.equal(v.liveView(), null, "let go with nothing else heard");
  assert.equal(v.waits.size, 0);
  v.w.liveUrl({ session_id: "ses_a", seq: 2, live_url: SIM_VIEW("first") });
  for (let i = 0; i < L.EARLY_LIVE_MOST; i++) v.w.liveUrl({ session_id: `ses_${i}`, seq: 1, live_url: SIM_VIEW(i) });
  await v.settle();
  assert.equal(v.liveView(), null, "the oldest let go past the most held");
  await v.tick(L.EARLY_LIVE_MS);
  assert.equal(v.waits.size, 0);
});

test("#80824: the live views are heard from the rows' first reader on, before anything draws a session", async (t) => {
  const store = code(source("thread/sessionStore.ts"));
  assert.match(store, /export function useSessionRows\(\): Accessor<SessionRow\[\]> \{\s*hearFrames\(\);\s*createEffect\(link, \(\) => hearFrames\(\)\);/);
  assert.match(code(source("shell/SessionChromePill.tsx")), /const all = useLiveSessions\(\);/, "the chrome's pill, there from the start");
  const v = await liveWorld(t);
  assert.equal(typeof v.w.liveUrl, "function");
});

test("#80824: a first read that failed on a slow line is made again, 1s, 2s, 4s apart, until the live view comes", async (t) => {
  const v = await liveWorld(t);
  v.w.fail = 3;
  const p = await v.retry();
  assert.deepEqual([v.probes(), p.view(), p.lacking()], [1, null, true], "the first read failed");
  v.w.live = { live_url: SIM_VIEW("found"), live_url_seq: 3 };
  await v.tick(999);
  assert.equal(v.probes(), 1);
  await v.tick(1);
  assert.equal(v.probes(), 2, "after 1s");
  await v.tick(1_999);
  assert.equal(v.probes(), 2);
  await v.tick(1);
  assert.equal(v.probes(), 3, "2s after that");
  await v.tick(4_000);
  assert.deepEqual([v.probes(), p.view(), p.lacking()], [4, SIM_VIEW("found"), false], "the line well again");
  await v.tick(60_000);
  assert.deepEqual([v.probes(), v.waits.size], [4, 0], "no read once it is held");
  p.dispose();
});

test("#80824: a read before the hub had the live view is made again until it does; at most four times on one line", async (t) => {
  const v = await liveWorld(t);
  const p = await v.retry();
  assert.deepEqual([v.probes(), p.lacking()], [1, true], "it answered with no live view");
  await v.tick(1_000);
  assert.equal(v.probes(), 2);
  v.w.live = { live_url: SIM_VIEW("later"), live_url_seq: 3 };
  await v.tick(2_000);
  assert.deepEqual([v.probes(), p.view()], [3, SIM_VIEW("later")]);
  // Another session, whose hub never has one: four, then none until the line is back.
  v.w.live = null;
  await v.setRows([simRow("ses_a"), simRow("ses_b")]);
  p.setCurrent(simRow("ses_b"));
  await v.tick(10 * MIN);
  assert.deepEqual([v.probes(), v.waits.size], [7, 0], "spent");
  // A heartbeat of its row starts nothing anew; a catch-up does.
  p.setCurrent(simRow("ses_b", { frame_count: 4 }));
  await v.tick(MIN);
  assert.equal(v.probes(), 7);
  v.w.live = { live_url: SIM_VIEW("b"), live_url_seq: 1 };
  v.w.caughtUp();
  await v.tick(1_000);
  assert.equal(p.view(), SIM_VIEW("b"), "read again as the line came back");
  p.dispose();
});

test("#80824: the waits end as the view is heard, the session stops or another is shown, the viewer is over, or the preview goes", async (t) => {
  const ends = {
    "heard on the line": (v) => v.w.liveUrl({ session_id: "ses_a", seq: 9, live_url: SIM_VIEW("heard") }),
    "stopping": (v, p) => p.setCurrent(simRow("ses_a", { state: "stopping" })),
    "none shown": (v, p) => p.setCurrent(null),
    "unmounted": (v, p) => p.dispose(),
    "its viewer over": (v) => (v.w.liveUrl({ session_id: "ses_a", seq: 9, live_url: SIM_VIEW("over") }), v.Store.clearLiveUrl("ses_a")),
  };
  for (const [what, end] of Object.entries(ends)) {
    await t.test(what, async (t) => {
      const v = await liveWorld(t);
      const p = await v.retry();
      assert.equal(v.waits.size, 1, "one wait on its way");
      end(v, p);
      await v.settle();
      assert.equal(v.waits.size, 0, "let go");
      await v.tick(MIN);
      assert.equal(v.probes(), 1, "no read after");
      p.dispose();
    });
  }
  // While its read is out: nothing is armed as it ends.
  const v = await liveWorld(t);
  v.w.hold = true;
  const p = await v.retry();
  p.dispose();
  v.w.release();
  await v.settle();
  assert.equal(v.waits.size, 0);
});

test("#80824: a line down spends no wait on reads; its catch-up begins them anew", async (t) => {
  const v = await liveWorld(t);
  const p = await v.retry();
  v.w.status = { line: "offline", caughtUp: true };
  await v.tick(MIN);
  assert.deepEqual([v.probes(), v.waits.size], [1, 0]);
  v.w.status = { line: "open", caughtUp: true };
  v.w.caughtUp();
  await v.settle();
  // Only after the catch-up's own read: the retry's to find.
  assert.deepEqual([v.probes(), p.view()], [2, null]);
  v.w.live = { live_url: SIM_VIEW("back"), live_url_seq: 3 };
  await v.tick(1_000);
  assert.equal(p.view(), SIM_VIEW("back"));
  p.dispose();
});

test("#80824: a session drawn while the line still catches up keeps the live view read or heard for it", async (t) => {
  const v = await liveWorld(t, [simRow("ses_b")]);
  // The rows are loaded, then the line drops: its catch-up brings the new session's row, not all of them yet.
  v.w.loading(true);
  await v.setRows([simRow("ses_b"), simRow("ses_a")]);
  v.w.live = { live_url: SIM_VIEW("read"), live_url_seq: 3 };
  await v.Store.hydrateFrames("ses_a", 1, true);
  await v.settle();
  assert.equal(v.liveView(), SIM_VIEW("read"), "read for a session on screen");
  v.w.live = null;
  v.w.liveUrl({ session_id: "ses_a", seq: 4, live_url: SIM_VIEW("heard") });
  await v.tick(10 * L.EARLY_LIVE_MS);
  assert.equal(v.liveView(), SIM_VIEW("heard"), "held however long the catch-up takes");
  v.w.loading(false);
  await v.settle();
  assert.equal(v.liveView(), SIM_VIEW("heard"));
  await v.setRows([simRow("ses_b")]);
  assert.equal(v.liveView(), null, "and gone with it");
});

test("#80824: a wake reads for a session with no live view even a moment after a read; with one, it does not", async (t) => {
  for (const [lacks, probes] of [[true, 1], [false, 0]]) {
    await t.test(lacks ? "lacking" : "held", async (t) => {
      const v = await liveWorld(t);
      const solid = await import(SOLID);
      const dispose = solid.createRoot((d) => (v.Store.useFramesOnWake(() => "ses_b", 1, () => lacks), d));
      await v.setRows([simRow("ses_b")]);
      await v.Store.hydrateFrames("ses_b", 1, true);
      v.setSession(null);
      await v.settle();
      const before = v.probes();
      v.later(500);
      v.w.caughtUp();
      await v.settle();
      assert.equal(v.probes() - before, probes);
      dispose();
    });
  }
});

/** `liveWorld` with the preview's retry and its tile's wake alone, as it wires them (the harness's own wake asleep). */
async function previewWorld(t, more) {
  const v = await liveWorld(t, [simRow("ses_a")], more);
  v.setSession(null);
  const p = await v.retry(simRow("ses_a"), true);
  assert.deepEqual([v.probes(), p.lacking()], [1, true], "its first read, with no live view");
  return { v, p };
}

test("#81073: no wait for a live view reads in the back; shown again, the owed read goes, then the waits anew", async (t) => {
  const { v, p } = await previewWorld(t);
  v.hide();
  await v.settle();
  assert.equal(v.waits.size, 0, "the wait on its way let go");
  v.w.caughtUp();
  await v.tick(MIN);
  assert.deepEqual([v.probes(), v.waits.size], [1, 0], "a catch-up in the back reads nothing, a full minute on");
  // Shown: the wake's owed read, held here on a slow line; the waits only count from its end.
  v.w.hold = true;
  v.show();
  await v.settle();
  assert.deepEqual([v.probes(), v.waits.size], [2, 0], "the owed read, once, and no wait while it is out");
  await v.tick(MIN);
  assert.equal(v.probes(), 2);
  v.w.hold = false;
  v.w.release();
  await v.settle();
  assert.deepEqual([p.lacking(), v.waits.size], [true, 1], "it had no live view: the waits begin");
  for (const [i, ms] of L.LIVE_RETRY_MS.entries()) {
    if (i === L.LIVE_RETRY_MS.length - 1) v.w.live = { live_url: SIM_VIEW("back"), live_url_seq: 3 };
    await v.tick(ms - 1);
    assert.equal(v.probes(), 2 + i, `not before ${ms}ms`);
    await v.tick(1);
    assert.equal(v.probes(), 3 + i, `after ${ms}ms`);
  }
  assert.deepEqual([p.view(), p.lacking(), v.waits.size], [SIM_VIEW("back"), false, 0], "all four were there to spend");
  p.dispose();
});

test("#81073: a hide while the waits run lets them go until the page is shown, a retry's read out at the hide too", async (t) => {
  const { v, p } = await previewWorld(t);
  await v.tick(1_000);
  assert.equal(v.probes(), 2, "the first wait's read");
  await v.tick(1_500);
  v.hide();
  await v.tick(MIN);
  assert.deepEqual([v.probes(), v.waits.size], [2, 0], "the second never comes in the back");
  v.show();
  await v.settle();
  assert.equal(v.probes(), 3, "the return's own read");
  // The first wait again, its read out as the page hides (put away this time): its end arms nothing.
  v.w.hold = true;
  await v.tick(1_000);
  assert.equal(v.probes(), 4, "begun anew at 1s");
  v.doc.visibilityState = "hidden";
  v.fire("pagehide");
  v.w.hold = false;
  v.w.release();
  await v.tick(MIN);
  assert.deepEqual([v.probes(), v.waits.size], [4, 0]);
  v.w.live = { live_url: SIM_VIEW("restored"), live_url_seq: 3 };
  v.doc.visibilityState = "visible";
  v.fire("pageshow", { persisted: true });
  await v.settle();
  assert.equal(p.view(), SIM_VIEW("restored"), "read as the page is restored");
  await v.tick(MIN);
  assert.deepEqual([v.probes(), v.waits.size], [5, 0]);
  p.dispose();
});

test("#81073: a glance away (no read owed) begins the waits anew; a preview first drawn hidden waits for its showing", async (t) => {
  const { v, p } = await previewWorld(t);
  await v.tick(500);
  v.hide();
  v.later(1_000);
  v.show();
  await v.settle();
  assert.deepEqual([v.probes(), v.waits.size], [1, 1], "a glance owes no read: the first wait alone");
  await v.tick(999);
  assert.equal(v.probes(), 1);
  await v.tick(1);
  assert.equal(v.probes(), 2, "a whole 1s from the return");
  p.dispose();
  assert.equal(v.waits.size, 0);

  await t.test("drawn hidden", async (t) => {
    const { v, p } = await previewWorld(t, { hidden: true });
    await v.tick(MIN);
    assert.deepEqual([v.probes(), v.waits.size], [1, 0]);
    v.show();
    await v.settle();
    const before = v.probes();
    v.w.live = { live_url: SIM_VIEW("shown"), live_url_seq: 3 };
    await v.tick(1_000);
    assert.deepEqual([v.probes(), p.view()], [before + 1, SIM_VIEW("shown")]);
    p.dispose();
  });
});

test("#81073: on the iOS and Android apps, the app's resume begins the waits while the page still says hidden, and they run as long as the app is in front", async (t) => {
  for (const kind of ["ios", "android"]) {
    await t.test(kind, async (t) => {
      const { v, p } = await previewWorld(t, { kind });
      v.hide();
      v.w.caughtUp();
      await v.tick(MIN);
      assert.equal(v.probes(), 1, "none in the back");
      v.resumed();
      await v.settle();
      assert.deepEqual([v.probes(), v.waits.size], [2, 1], "the owed read, then the first wait");
      await v.tick(1_000);
      await v.tick(2_000);
      assert.equal(v.probes(), 4, "1s, then 2s");
      // Put away as the app says it, with the page hidden all along: none in the back.
      v.background();
      await v.tick(MIN);
      assert.deepEqual([v.probes(), v.waits.size], [4, 0]);
      v.resumed();
      await v.settle();
      const before = v.probes();
      for (const ms of L.LIVE_RETRY_MS.slice(0, -1)) await v.tick(ms);
      v.w.live = { live_url: SIM_VIEW(kind), live_url_seq: 3 };
      await v.tick(L.LIVE_RETRY_MS.at(-1));
      assert.deepEqual([v.probes(), p.view()], [before + 4, SIM_VIEW(kind)], "all four, past the return's 5s, the page still hidden");
      p.dispose();
    });
  }
  await t.test("one return, said twice", async (t) => {
    const { v, p } = await previewWorld(t, { kind: "ios" });
    v.hide();
    v.w.caughtUp();
    await v.tick(MIN);
    v.resumed();
    await v.tick(500);
    v.show();
    await v.tick(499);
    assert.equal(v.probes(), 2);
    await v.tick(1);
    assert.equal(v.probes(), 3, "the page's late `shown` never starts the first wait over");
    p.dispose();
  });
});

test("m1 (#83148): a preview and a strip opened after a return its page never said read as any in front; the late `shown` and `focus` add nothing", async (t) => {
  const v = await liveWorld(t, [simRow("ses_a")], { kind: "ios" });
  const stop = v.Foreground.startForeground(() => null);
  v.hide();
  v.later(MIN);
  v.resumed({ fromBackground: true });
  await v.tick(MIN);
  // Opened now, long past the return: the page still says hidden.
  const p = await v.retry(simRow("ses_a"), true);
  const first = v.probes();
  assert.equal(v.waits.size, 1, "the live view's waits begin");
  await v.tick(1_000);
  assert.equal(v.probes(), first + 1);
  v.w.newLine();
  v.w.caughtUp();
  await v.settle();
  assert.equal(v.probes(), first + 2, "a catch-up is read, never owed");
  // `focus` while in front is not passed on: nothing is ever owed there for it to let go.
  v.w.live = { live_url: SIM_VIEW("late"), live_url_seq: 3 };
  await v.tick(1_000);
  assert.deepEqual([v.probes(), p.view(), v.waits.size], [first + 3, SIM_VIEW("late"), 0]);
  v.fire("focus");
  v.show();
  v.fire("focus");
  await v.tick(MIN);
  assert.equal(v.probes(), first + 3);
  p.dispose();
  stop();
});

test("P2-1 (#83148): a strip's reads on a return go after the sync client is woken, by the page's word and by the app's", async (t) => {
  for (const [how, back] of [["shown", (v) => v.show()], ["resumed", (v) => v.resumed({ fromBackground: true })]]) {
    await t.test(how, async (t) => {
      // The strip listens before the signal is started with the client: the order is not who listened first.
      const v = await wakeWorld(t, { kind: "ios" });
      const at = [];
      const wake = (said) => () => at.push([said, v.w.reads.length]);
      const stop = v.Foreground.startForeground(() => ({ shown: wake("shown"), resumed: wake("resumed") }));
      v.later(10_000);
      v.hide();
      v.later(30_000);
      const before = v.w.reads.length;
      back(v);
      assert.deepEqual(at, [[how, before]], "woken with nothing read yet");
      await v.settle();
      assert.equal(v.w.reads.length, before + 1, "then the strip's read");
      stop();
    });
  }
});

test("#81073: the retry lets go of what it hears of the page and the app as the preview goes", async (t) => {
  const v = await liveWorld(t, [simRow("ses_a")], { kind: "ios" });
  const before = [v.doc.listeners, v.win.listeners, v.w.resume.size];
  const p = await v.retry();
  // The page and the app are heard once for everything that asks (`platform/foreground.ts`), the wake beside it too.
  assert.deepEqual([before, [v.doc.listeners, v.win.listeners, v.w.resume.size]], [[1, 3, 1], [1, 3, 1]]);
  v.dispose();
  assert.deepEqual([v.doc.listeners, v.win.listeners, v.w.resume.size], [1, 3, 1], "the retry still hears them");
  p.dispose();
  assert.deepEqual([v.doc.listeners, v.win.listeners, v.w.resume.size, v.w.background.size], [0, 0, 0, 0], "let go with the last");
  v.hide();
  v.show();
  await v.tick(MIN);
  assert.equal(v.waits.size, 0);
});
