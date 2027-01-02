// Track #9, a machine's live telemetry on its page (waves/active #45262), read as text (no page, so CI runs it): the
// page reads `node.telemetry` only while it is open, shown and the machine online, every 2.5 s, and stops on leaving;
// a machine that cannot answer draws nothing; high load is the fault tone with the fault mark and "High", never a dot;
// no mid-dot or "Node" reaches the screen; the cards sit on flat tone steps (no border, no shadow, soft radii); and no
// small fill can read as a status dot (the bars' fills are clipped square inside pill tracks, history is one path).
// Its reads are run against refusals in machine-telemetry-refused.test.mjs; the page itself is drawn and measured in
// machine-telemetry-shots.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (p) => readFileSync(resolve(SRC, p), "utf8");
/** Source without comments, so a comment's words are never taken for what is drawn, its words by key in English. */
const code = (p) =>
  asEnglish(source(p))
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/(^|[^:"'`\\])\/\/[^\n]*/g, "$1");
const TSX = code("settings/MachineTelemetry.tsx");
const CSS = source("settings/machineTelemetry.css").replace(/\/\*[\s\S]*?\*\//g, "");
/** The declarations of the one top-level rule for exactly this selector. */
function rule(sel) {
  const esc = sel.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const found = [...CSS.matchAll(new RegExp(`(?:^|\\})\\s*${esc}\\s*\\{([^{}]*)\\}`, "g"))];
  assert.equal(found.length, 1, `one rule for ${sel}: ${found.length}`);
  return found[0][1];
}

test("reads node.telemetry every 2.5 s only while open, shown and online, and stops on leaving", () => {
  assert.match(TSX, /read<Telemetry>\("node\.telemetry", \{ node \}\)/);
  assert.match(TSX, /export const TELEMETRY_POLL_MS = 2500;/);
  assert.match(TSX, /setInterval\(\(\) => void ask\(\), TELEMETRY_POLL_MS\)/);
  // Hidden window: asks nothing.
  assert.match(TSX, /document\.visibilityState !== "hidden"/);
  assert.match(TSX, /addEventListener\("visibilitychange", onVisibility\)/);
  assert.match(TSX, /removeEventListener\("visibilitychange", onVisibility\)/);
  // Live only when online and shown; every change stops the old timer first; leaving the page stops it.
  // Keyed on one string (the machine, or none): a row or health change that leaves it the same restarts nothing.
  assert.match(TSX, /\(\) => \(props\.online && shown\(\) \? props\.nodeId : ""\)/);
  assert.match(TSX, /\(node\) => \{\s*stop\(\);\s*mute = false;\s*failed = 0;\s*setSaid\(""\);\s*if \(!node\) return;/);
  assert.match(TSX, /onCleanup\(\(\) => \{\s*stop\(\);/);
  // One read out at a time.
  assert.match(TSX, /if \(out \|\| mute\) return;/);
});

test("a machine that cannot answer says so in a word, and one from before telemetry is asked no more", () => {
  assert.match(TSX, /a\?\.available === false/);
  // One from before telemetry is asked no more: muted and its timer stopped at once (unmuted when the page reads afresh).
  assert.match(TSX, /if \(a\.why === "update_needed"\) \{\s*mute = true;\s*stop\(\);\s*setSaid\("update"\);\s*\}/);
  // A few failed reads in a row and the last sample goes, never frozen as if live.
  assert.match(TSX, /export const STALE_AFTER = 3;/);
  assert.match(TSX, /\+\+failed >= STALE_AFTER\) \{\s*setSample\(null\);\s*setSaid\("stale"\);/);
  // One the hub refuses for good is asked no more either, at the first refusal.
  assert.match(TSX, /if \(permanentRefusal\(e\)\) \{\s*mute = true;\s*stop\(\);\s*setSample\(null\);\s*setSaid\("stale"\);\s*return;\s*\}/);
  // Offline: no figures, even with a sample held from before.
  assert.match(TSX, /const live = \(\) => \(props\.online \? sample\(\) : null\);/);
  // On its own page it never draws nothing: one of four short states (us-none), never a sentence or a toast.
  assert.match(TSX, /!props\.online \? "Offline" : said\(\) === "update" \? "Update required" : said\(\) === "stale" \? "Unavailable" : !live\(\) \|\| !cards\(\)\.length \? "Checking…" : ""/);
  assert.match(TSX, /<Show when=\{quiet\(\) \? null : live\(\)\} fallback=\{<LEmpty text=\{quiet\(\)\} \/>\}>/);
  assert.match(TSX, /setSaid\("update"\)/);
  assert.match(TSX, /setSaid\("stale"\)/);
  assert.doesNotMatch(TSX, /toast|Couldn't read/);
});

test("a history is the minute its label says: as many bars as the machine keeps, at its own time between them", () => {
  const proto = readFileSync(resolve(SRC, "../../../crates/proto/src/telemetry.rs"), "utf8");
  const said = (name) => Number(new RegExp(`pub const ${name}: \\w+ = ([\\d_]+);`).exec(proto)?.[1].replaceAll("_", ""));
  const slots = Number(/const SLOTS = (\d+);/.exec(TSX)?.[1]);
  assert.equal(slots, said("TELEMETRY_HISTORY"));
  assert.equal(slots * said("TELEMETRY_INTERVAL_MS"), 60_000);
  // However many they are, they fill the card's whole width: the box is as many units wide as there are bars.
  assert.match(TSX, /<svg class="mtl-spark" viewBox=\{`0 0 \$\{SLOTS\} 24`\} preserveAspectRatio="none"/);
  assert.match(rule(".mtl-spark"), /width:\s*100%/);
});

test("a part the machine cannot say has no card", () => {
  for (const part of ["cpu", "memory", "gpu", "disk", "network", "battery"]) assert.match(TSX, new RegExp(`if \\(tel\\.${part}\\b`), part);
  assert.doesNotMatch(TSX, /"N\/A"|"Not available"/);
  // "Unavailable" is the page's own state when reads keep failing, never a card's.
  assert.equal(TSX.match(/"Unavailable"/g)?.length, 1);
});

test("high load is the fault tone with the fault mark and a word, never a dot", () => {
  assert.match(TSX, /export const HIGH_PCT = 80;/);
  assert.match(TSX, /<Ic i="i-fault" class="ic s" \/>/);
  assert.match(TSX, /f === "high" \? "High" : "Low"/);
  assert.match(rule(".mtl-flag"), /color:\s*var\(--u-fault\)/);
  assert.match(rule(".mtl-card[data-flag] .mtl-v"), /color:\s*var\(--u-fault\)/);
  assert.doesNotMatch(TSX + CSS, /\bdot\b|-dot|border-radius:\s*50%/i);
});

test("no mid-dot, no prose fragments, and Machine never Node on screen", () => {
  assert.doesNotMatch(TSX, /\u00b7/);
  // Words a person reads: string literals and JSX text.
  const words = [...TSX.matchAll(/"([^"\n]*[A-Za-z][^"\n]*)"|>([^<>{}\n]*[A-Za-z][^<>{}\n]*)</g)].map((m) => (m[1] ?? m[2]).trim());
  for (const w of words) {
    assert.doesNotMatch(w, /\bNodes?\b/, w);
    assert.doesNotMatch(w, /\b(Used by|is using|are using|Not used yet)\b/, w);
  }
});

test("cards on flat tone steps: no border, no shadow, soft radii; no hue but the fault tone", () => {
  const card = rule(".mtl-card");
  assert.match(card, /border-radius:\s*var\(--u-r-panel\)/);
  assert.match(card, /background:\s*var\(--u-panel\)/);
  assert.doesNotMatch(CSS.replace(/\.mtl-apps > li \{[^}]*\}/, ""), /\bborder:\s*(?!0)[^;]*solid|box-shadow/);
  assert.doesNotMatch(CSS, /#[0-9a-f]{3,8}\b|rgb\(|hsl\(|orange/i);
});

test("no small fill can read as a status dot", () => {
  // Bars' and meters' fills are square inside a clipped pill track.
  for (const [track, fill] of [[".mtl-bar", ".mtl-bar > i"], [".mtl-meter", ".mtl-meter > i"], [".mtl-stack", ".mtl-part"]]) {
    const t = rule(track);
    assert.match(t, /overflow:\s*hidden/, track);
    assert.match(t, /border-radius:\s*var\(--u-r-pill\)/, track);
    assert.doesNotMatch(rule(fill), /border-radius/, fill);
  }
  // A legend's key is a short bar, never a round swatch.
  const sw = rule(".mtl-sw");
  assert.match(sw, /width:\s*14px/);
  assert.match(sw, /height:\s*4px/);
  // History: one path of bars, never a circle or a rect.
  assert.match(TSX, /<path class="mtl-spark-bars" d=\{d\(\)\} \/>/);
  assert.doesNotMatch(TSX, /<circle|<rect|<ellipse/);
});

test("a card's facts take a column each, never a dead third column", () => {
  const kv = rule(".mtl-kv");
  assert.match(kv, /grid-auto-flow:\s*column/);
  assert.match(kv, /grid-auto-columns:\s*minmax\(0, 1fr\)/);
  assert.doesNotMatch(kv, /repeat\(3/);
});

test("the phone's app lists keep their head, so CPU and 1 min are named", () => {
  assert.doesNotMatch(CSS, /\.mtl-ah\s*\{\s*display:\s*none/);
  assert.match(CSS, /html\[data-u-at="phone"\] \.mtl-ah > span:nth-child\(4\)\s*\{[^}]*grid-column:\s*3/);
});

test("two cards a row on the desktop and a tablet, one on a phone; the phone picks Memory or Power", () => {
  assert.match(rule(".mtl-grid"), /grid-template-columns:\s*repeat\(2, minmax\(0, 1fr\)\)/);
  assert.match(rule('html[data-u-at="phone"] .mtl-grid'), /grid-template-columns:\s*minmax\(0, 1fr\)/);
  assert.match(TSX, /<SegmentedControlItem value="memory">Memory<\/SegmentedControlItem>/);
  assert.match(TSX, /<SegmentedControlItem value="power">Power<\/SegmentedControlItem>/);
  assert.match(rule('.mtl-seg-pick > [data-slot="segmented-control-item"]'), /min-height:\s*44px/);
});

test("a machine's page links to Resource usage, a page of its own; the machine's page reads nothing", () => {
  const places = code("settings/Places.tsx");
  assert.match(places, /import \{ MachineTelemetry \} from "\.\/MachineTelemetry";/);
  // Mounted once, on the resource-usage route alone, under "On <machine>".
  assert.equal(places.split("<MachineTelemetry ").length - 1, 1, "mounted once");
  // and, its address opened directly too, for the owner alone.
  assert.match(places, /\) : b === "resource-usage" && !rest\.length \? \(\s*<Show when=\{usageOffered\(\)\}>\s*<LPage lead=\{`On \$\{machineName\(n\(\)\)\}`\}>\s*<MachineTelemetry nodeId=\{str\(n\(\)\.id\)\} online=\{online\(n\(\)\)\} \/>\s*<\/LPage>\s*<\/Show>/);
  // The machine's page: a row in its Machine section that opens it (Back returns to the row), never the cards inline.
  const row = places.indexOf('<LRow name="Resource usage" value={online(n()) ? undefined : awaySaid(awayWord(n()))} onOpen={() => props.go("places", [str(n().id), "resource-usage"])} detailKey="resource-usage" />');
  assert.ok(row > 0, "the row");
  // Where the hub offers it, and to the owner alone: the hub refuses anyone else the read.
  assert.match(places, /const usageOffered = \(\): boolean => hasFeature\("machine_resource_usage"\) && placeRows\(\)\.mine\(\)\?\.role === "owner";/);
  assert.match(places, /const mine = useRow\("member", \(\) => status\(\)\?\.member \?\? null\);/);
  assert.match(places.slice(0, row), /<Show when=\{usageOffered\(\)\}>\s*$/);
  assert.ok(places.lastIndexOf('<LSection name="Machine"', row) > 0 && places.indexOf("</LRows>", row) > row && places.indexOf("<PlaceWork place={pl()}", row) > row, "in the Machine section");
  // Its title, held to the same (run in machine-telemetry-refused.test.mjs).
  assert.match(places, /b === "resource-usage" \? usageTitle\(\) : "Not found"/);
});

test("no outer heading above the cards: the page's own title names it", () => {
  assert.doesNotMatch(TSX, /<LSection name="Live usage"/);
  assert.match(TSX, /<div class="mtl-grid" data-mtl="cards" role="group" aria-label="Live usage">/);
});
