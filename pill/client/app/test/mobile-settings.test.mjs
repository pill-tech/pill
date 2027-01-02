// Mobile selectors, native Settings row actions and Places' machine rows (waves/active #19458, Tier 2).
//
// Without a page: the words a select shows for its value (selectLabel.ts); the stylesheets that draw a finger's select
// (its 16px words unpainted, the choice in 13px over it, a 36px pill in a 44px box), a Settings page's 36px buttons in
// their 44px boxes, the phone's ledger row for Where new runs start and the phone's machine rows; and the screens that
// put a row's actions behind a quiet More on the phone and keep their buttons on the desktop.
//
// The same in a headless Chrome is mobile-settings-live.test.mjs (it needs a browser and a hub, so CI's browser-free
// run leaves it to `npm test`).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const read = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"));
const J = JSON.stringify;
const flat = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\s+/g, " ");

// ------------------------------------------------------------------------------------------------ the select's words

const { selectedLabel } = await load("selectLabel");

test("a select's words: the chosen name, none or the placeholder for empty, the missing fallback, else the placeholder", () => {
  const options = [
    { value: "a", name: "Atlas" },
    { value: "b", name: "Borealis", disabled: true },
  ];
  const groups = [{ label: "Cloud", options: [{ value: "sandbox:1", name: "boat.dev" }] }];
  assert.equal(selectedLabel({ value: "a", options }), "Atlas");
  assert.equal(selectedLabel({ value: "b", options }), "Borealis", "a disabled option still names the value it holds");
  assert.equal(selectedLabel({ value: "sandbox:1", groups }), "boat.dev", "an option inside a group");
  assert.equal(selectedLabel({ value: "", options, none: "Anywhere with room" }), "Anywhere with room");
  assert.equal(selectedLabel({ value: "", options, placeholder: "Choose a provider" }), "Choose a provider");
  assert.equal(selectedLabel({ value: "", options, none: "Every project", placeholder: "Choose" }), "Every project", "none is the empty value's own choice");
  assert.equal(selectedLabel({ value: "gone", options, missing: { value: "gone", name: "No longer available" } }), "No longer available");
  assert.equal(selectedLabel({ value: "gone", options, placeholder: "Choose a provider" }), "Choose a provider");
  assert.equal(selectedLabel({ value: "gone", options }), "");
  assert.equal(selectedLabel({ value: "", options }), "");
});

test("a select whose current option is an ordinary \"\" option says that option, as the native control does (P1-2)", () => {
  // Files' Quick Go-To "Search in", Updates' machines filter, a channel's and a line's "Runs on", Read aloud's voice,
  // Usage's time zone and Auto-settle's Off: each an option of "" among the others, chosen by default.
  assert.equal(selectedLabel({ value: "", options: [{ value: "", name: "All locations" }, { value: "vol:1", name: "Macintosh HD" }] }), "All locations");
  assert.equal(selectedLabel({ value: "", options: [{ value: "", name: "All (3)" }, { value: "behind", name: "Update available (1)" }] }), "All (3)");
  assert.equal(selectedLabel({ value: "", options: [{ value: "", name: "The hub" }, { value: "nod_1", name: "Studio server" }] }), "The hub");
  assert.equal(selectedLabel({ value: "", options: [{ value: "", name: "Device default" }, { value: "Samantha", name: "Samantha" }] }), "Device default");
  assert.equal(selectedLabel({ value: "", groups: [{ label: "Hub", options: [{ value: "", name: "The hub's (Asia/Dubai)" }] }, { label: "Zones", options: [{ value: "UTC", name: "UTC" }] }] }), "The hub's (Asia/Dubai)");
  assert.equal(selectedLabel({ value: "", options: [{ value: "", name: "Off" }, { value: "1h", name: "After an hour" }], placeholder: "Choose" }), "Off", "an option of \"\" drawn after the placeholder is the one shown");
  assert.equal(selectedLabel({ value: "", options: [{ value: "", name: "Off" }], none: "Never" }), "Off", "and after none");
  assert.equal(selectedLabel({ value: "x", options: [{ value: "", name: "Off" }], missing: { value: "x", name: "No longer available" } }), "No longer available");
});

// ------------------------------------------------------------------------------------------------------ stylesheets

const POLISH = flat(read("design/r5c-polish.css"));
const SETTINGS = flat(read("design/settings2.css"));
const OVER = flat(read("design/first-over-settings.css"));
const PLACES = flat(read("design/places2.css"));
const APP_CSS = flat(read("design/app.css"));
const UNIFIED = flat(read("design/unified.css"));
const ROLES = flat(read("design/roles.css"));

/** The declarations of the one rule with exactly this selector, inside `scope` (an at-rule's prelude) or at the top. */
function rule(css, selector, scope = "") {
  const at = scope ? css.indexOf(scope) : 0;
  assert.ok(at >= 0, `no ${scope}`);
  const body = scope ? css.slice(at) : css;
  const i = body.indexOf(`${selector}{`);
  assert.ok(i >= 0, `no rule ${selector}${scope ? ` in ${scope}` : ""}`);
  const start = i + selector.length + 1;
  return Object.fromEntries(
    body
      .slice(start, body.indexOf("}", start))
      .split(";")
      .map((d) => d.trim())
      .filter(Boolean)
      .map((d) => [d.slice(0, d.indexOf(":")).trim(), d.slice(d.indexOf(":") + 1).trim()]),
  );
}

test("no field is given a 16px floor under a finger, and no rule of this wave sets a select's type", () => {
  assert.doesNotMatch(APP_CSS, /font-size:\s*16px\s*!important/, "a field keeps its own type (index.html's maximum-scale=1 is what stops iOS's zoom)");
  const polish = POLISH.slice(POLISH.indexOf(".sel.pd-sel.pd-sel>.sel-v{display:none}"), POLISH.indexOf(".acx .acx-mh>.q:empty"));
  const places = PLACES.slice(PLACES.indexOf('html[data-u-at="phone"] .plc2 .pdef>.pdefr{min-height:var(--u-row)'));
  assert.ok(polish.length > 200 && places.length > 200, "the wave's blocks");
  for (const [name, css] of [["r5c-polish.css", polish], ["places2.css", places]]) {
    for (const m of css.matchAll(/([^{}]*select[^{}]*)\{([^}]*)\}/g)) assert.doesNotMatch(m[2], /font(-size)?:/, `${name}: ${m[1].trim()} sets a select's type`);
  }
});

test("a finger's select: its own words unpainted, a 36px pill in a 44px box, the choice drawn over it in 13px", () => {
  assert.deepEqual(rule(POLISH, ".sel.pd-sel.pd-sel>.sel-v"), { display: "none" }, "a mouse never sees .sel-v");
  const coarse = "@media (pointer:coarse){ :root .sel.pd-sel";
  const ink = rule(POLISH, ":root .sel.pd-sel.pd-sel.pd-sel>select", coarse);
  assert.deepEqual(ink, { "-webkit-text-fill-color": "transparent", "text-shadow": "none" }, "every Select's own words unpainted, its color kept");
  const sel = rule(POLISH, ":root .sel.pd-sel.pd-sel.pd-sel:not(:where(.awcmp) .asel)>select", coarse);
  assert.equal(sel.height, "44px");
  assert.equal(sel["border-block"], "4px solid transparent");
  assert.equal(sel["background-clip"], "padding-box");
  assert.equal(sel["border-radius"], "18px/22px", "the painted 36 has true 18px round ends");
  assert.equal(sel.color, undefined, "the select keeps its own ink: the fault colour still says a choice waits (ruling 47)");
  assert.equal(sel.border, undefined, "no whole border set: a page's own rules on its sides stand");
  // #26944: the pill is as wide as its 13px words, never the 16px select's (nor WebKit's longest option): the select's
  // width is contained, with no intrinsic width of its own (WebKit's menu list ignores a bare inline-size containment
  // before Safari 26.2 and on field-sizing:fixed selects), in one grid cell with the words, which it fills.
  assert.equal(sel.contain, "inline-size");
  assert.equal(sel["contain-intrinsic-inline-size"], "0");
  assert.equal(sel["grid-area"], "1/1");
  assert.equal(sel.width, "100%", "the select takes the whole pill's tap");
  assert.equal(sel.position, undefined, "in flow: every page's own min-width on the select still stands");
  const box = rule(POLISH, ":root .sel.pd-sel.pd-sel.pd-sel:not(:where(.awcmp) .asel)", coarse);
  assert.equal(box.display, "inline-grid");
  assert.equal(box["grid-template-columns"], "minmax(0,1fr)");
  assert.equal(box.width, undefined, "a page's full-width select (.plc .pdefs, .db .snz-row) keeps its width");
  const flow = rule(POLISH, ":root .sel.pd-sel.pd-sel.pd-sel:not(:where(.awcmp) .asel)>.sel-v", coarse);
  assert.equal(flow["grid-area"], "1/1");
  assert.equal(flow.position, "relative", "the words in flow size the pill, painted over the select");
  // Settings → Harnesses (`.u-set-col.acx.hx-page`, no `.s10g`) caps a long custom API provider's name under a finger too.
  assert.equal(rule(POLISH, ":root :is(.s10g,.acx) .sel.pd-sel.pd-sel.pd-sel.hx-sel", coarse)["max-width"], "min(320px,100%)");
  assert.doesNotMatch(POLISH, /:root \.s10g \.sel\.pd-sel\.pd-sel\.pd-sel\.hx-sel\{/, "no .s10g-only coarse cap left behind");
  // Under a mouse too (#26944 Step 4b): the pill capped with its select, outside any media query, on both pages; a cap
  // on the select alone let a `field-sizing:content` pill measure the whole name and stand its chevron past the select.
  const top = POLISH.slice(0, POLISH.indexOf("@media"));
  assert.equal(rule(top, ":is(.s10g,.acx) .sel.pd-sel.pd-sel.hx-sel")["max-width"], "min(320px,100%)", "the pill's cap under every pointer");
  assert.equal(rule(top, ":is(.s10g,.acx) .sel.pd-sel.pd-sel.hx-sel>select")["max-width"], "min(320px,100%)", "its select's cap, the same");
  assert.doesNotMatch(POLISH, /(?:^|[}\s])\.s10g \.sel\.pd-sel\.pd-sel\.hx-sel>select\{/, "no .s10g-only select cap left behind");
  // Step 4c: the row's end it stands in capped too (a `flex:none` end measured the name's whole width, the pill's own
  // percentage cap set aside there, and stood the pill 120px short of the row's end at 1440), the pill flush at its end.
  assert.equal(rule(top, ":is(.s10g,.acx) .u-row-e:has(>.sel.pd-sel.hx-sel)")["max-width"], "min(320px,var(--u-row-e-cap))", "the row's end capped with its pill, by the token alone");
  assert.equal(rule(top, ":is(.s10g,.acx) .sel.pd-sel.pd-sel.hx-sel")["margin-inline-start"], "auto", "the pill flush at the row's end");
  const ACCOUNTS = flat(read("design/accounts.css"));
  const USAGE = flat(read("design/r5b-accounts-usage.css"));
  // #34309 m2: one 62% for every row's end, the pill's end among them (`--u-row-e-cap`), never three copies to drift.
  assert.match(flat(read("design/unified.css")), /:root \{[^}]*--u-row-e-cap: 62%;/, "unified.css: the row's end cap, said once on the root");
  assert.doesNotMatch(ACCOUNTS + POLISH, /--u-row-e-cap\s*:/, "never said again in a page's own sheet");
  assert.equal(rule(ACCOUNTS, ".u-set-col .u-row .u-row-e ")["max-width"], "var(--u-row-e-cap)", "accounts.css: a Settings row's end by the token");
  assert.equal(rule(ACCOUNTS, ".acx .acx-rows .u-row-e ")["max-width"], "var(--u-row-e-cap)", "accounts.css: an account row's end by the token");
  assert.doesNotMatch(ACCOUNTS, /u-row-e \{[^}]*max-width: 62%/, "accounts.css: no row's end with its own 62% left behind");
  assert.equal(rule(ACCOUNTS, ".acx .hx-sel ")["max-width"], "min(320px, 100%)", "accounts.css: the pill never wider than its select's cap");
  assert.equal(rule(USAGE, ".s10g .hx-sel")["max-width"], "min(320px,100%)", "r5b-accounts-usage.css: the same");
  for (const [name, css] of [["accounts.css", ACCOUNTS], ["r5b-accounts-usage.css", USAGE], ["r5c-polish.css", POLISH]])
    assert.doesNotMatch(css, /hx-sel ?\{ ?max-width: ?100% ?;? ?\}/, `${name}: no uncapped hx-sel pill`);
  const v = rule(POLISH, ":root .sel.pd-sel.pd-sel.pd-sel>.sel-v", coarse);
  assert.equal(v.display, "block");
  assert.equal(v.font, "var(--u-t-ui,var(--t-ui))", "the interface's 13px");
  assert.equal(v["pointer-events"], "none", "a press goes through to the native select");
  assert.equal(v["text-overflow"], "ellipsis");
  assert.equal(rule(POLISH, ":root .sel.pd-sel.pd-sel.pd-sel[data-fault]>.sel-v", coarse).color, "var(--u-fault)");
  // P1-1: only the phone's LChoice row says the choice itself; a tablet's (the desk frame) is a pill that needs .sel-v.
  assert.equal(rule(POLISH, 'html[data-u-at="phone"] .us-row.us-pick .sel.pd-sel.pd-sel.pd-sel>.sel-v', coarse).display, "none");
  assert.doesNotMatch(POLISH, /[{}]\s*\.us-row\.us-pick \.sel\.pd-sel\.pd-sel\.pd-sel>\.sel-v\{/, "no frame-blind hide of LChoice's words");
  // Right to left the chevron moves to the start-side end: by the words' direction (`inset-inline`), so a CSS `direction`
  // turns it as a `dir` attribute does, and by `dir` above a page's own physical `right` (Step 3 QA: Roles' phone RTL).
  const ic = rule(POLISH, ".sel.pd-sel.pd-sel>.ic");
  assert.equal(ic["inset-inline"], "auto 11px");
  assert.equal(ic.right, undefined, "no physical right on the shared chevron");
  assert.deepEqual(rule(POLISH, ".sel.pd-sel.pd-sel:is([dir=rtl],[dir=rtl] *)>.ic"), { right: "auto", left: "11px" });
  const rlIc = rule(ROLES, ".rlp .rl-at .sel.pd-sel.pd-sel>.ic");
  assert.equal(rlIc["inset-inline"], "auto 11px", "the run-target pill's chevron is logical");
  assert.equal(rlIc.right, undefined);
  assert.doesNotMatch(ROLES, /\.rl-at[^{]*:dir\(rtl\)>\.ic\{/, "no :dir-only flip left on the run-target chevron");
  // …and under a mouse the room the select leaves for it is on that same side: logical, never a physical right pad.
  const desk = rule(POLISH, ".sel.pd-sel.pd-sel>select");
  assert.equal(desk["padding-inline"], "12px 32px");
  assert.equal(desk["padding-block"], "0");
  assert.equal(desk.padding, undefined, "no physical `padding:0 32px 0 12px` left");
  assert.doesNotMatch(ROLES, /padding:0 32px 0 12px/, "the run-target pill (roles.css) is logical too");
});

test("Select draws the choice's words beside its native select, hidden from a screen reader", () => {
  const tsx = read("Select.tsx");
  assert.match(tsx, /<span class="sel-v" lang=\{shown\(\)\?\.lang\} aria-hidden="true" data-disabled=\{props\.disabled \? "" : undefined\}>\s*\{selectedLabel\(props\)\}\s*<\/span>/);
  // Dimmed words say they wait, as the select does by :disabled, so a contrast check reads them as a disabled control's.
  assert.match(read("settings/Form.tsx"), /<span class="us-row-e" data-disabled=\{props\.disabled \? "" : undefined\}>/, "LChoice's row end");
  assert.match(read("settings/Updates.tsx"), /<span class="us-row-e" data-disabled=\{live\(rollout\(\)\) \? "" : undefined\}>/, "Release track's row end");
  assert.match(tsx, /import \{ selectedLabel \} from "\.\/selectLabel";/);
});

test("a Settings page's buttons under a finger or on a phone: 36 painted in a 44 box, 40 when the column's width; a mouse unchanged", () => {
  const sel = ":root :is(.us-page,.pjp,.rlp) :is(.u-btn,.btn):not(.u-mp-chip,.u-mp-place)";
  const coarse = rule(SETTINGS, sel, "@media (pointer:coarse){ :root :is(.us-page");
  const phone = rule(SETTINGS, 'html[data-u-at="phone"] :is(.us-page,.pjp,.rlp) :is(.u-btn,.btn):not(.u-mp-chip,.u-mp-place)');
  for (const [where, d] of [["coarse", coarse], ["phone", phone]]) {
    assert.equal(d.height, "44px", where);
    assert.equal(d["min-height"], "44px", where);
    assert.equal(d["border-block"], "4px solid transparent", where);
    assert.equal(d["background-clip"], "padding-box", where);
    assert.equal(d["border-radius"], "18px/22px", where);
    assert.equal(d["padding-inline"], "14px", where);
    assert.equal(d["min-width"], "56px", where);
  }
  const wide = rule(SETTINGS, 'html[data-u-at="phone"] :is(.us-page,.pjp,.rlp) :is(.u-btn.wide,.us-acts>.u-btn,.um-int-intro-act>.u-btn,.us-danger>.u-btn,.u-sheet-f>.u-btn,.u-phone-foot>.u-btn).u-btn');
  assert.deepEqual(wide, { "border-block-width": "2px", "border-radius": "20px/22px" });
  // The desktop's measures stand: the kit's button is --u-tap tall (32 under a mouse).
  assert.match(UNIFIED, /\.u-btn \{[^}]*height: var\(--u-tap\);/);
  assert.match(UNIFIED, /--u-tap: 32px;/);
  // Every new button rule is a finger's or a phone's.
  const block = SETTINGS.slice(SETTINGS.indexOf("@media (pointer:coarse){ :root :is(.us-page"));
  for (const m of block.matchAll(/([^{}]*\.(?:u-btn|btn)[^{}]*)\{/g)) {
    const s = m[1].trim();
    if (s.startsWith("@media") || s.startsWith(":root") || s.startsWith('html[data-u-at="phone"]')) continue;
    assert.fail(`a button rule a mouse meets: ${s}`);
  }
});

test("the phone's choice rows dim while they wait; sheet and confirm feet paint 40 in a 44 box (P2-4, M11)", () => {
  assert.deepEqual(rule(SETTINGS, 'html[data-u-at="phone"] .us-row.us-pick:has(select:disabled) :is(.us-pick-v,.us-pick-c)'), { opacity: "var(--u-dim,.45)" });
  const foot = rule(OVER, 'html[data-u-at="phone"] :is(.u-sheet-f,.pcf .pcfb)>:is(.u-btn,.btn)');
  assert.equal(foot.height, "44px");
  assert.equal(foot["border-block"], "2px solid transparent");
  assert.equal(foot["border-radius"], "20px/22px");
  assert.equal(foot["background-clip"], "padding-box");
  // A More whose every action waits is itself dimmed (M1).
  assert.match(read("settings/DetailParts.tsx"), /const idle = \(\) => props\.disabled \|\| props\.items\.every\(\(i\) => i === "-" \|\| !!i\.disabled\);/);
});

test("Where new runs start on the phone: one ledger row, the choice on the ground, the select the whole row", () => {
  const P = 'html[data-u-at="phone"] .plc2 .pdef';
  assert.deepEqual(rule(PLACES, `${P}>.pdefr`), { "min-height": "var(--u-row)", padding: "0" });
  const s = rule(PLACES, `${P} .pdefs .sel.pd-sel.pd-sel.pd-sel>select`);
  assert.equal(s.height, "44px");
  assert.equal(s.background, "transparent");
  assert.equal(s["border-radius"], "0");
  assert.equal(s["border-block-width"], "0");
  // Its chevron on the row's end by the words' own direction, so right to left (a `dir` attribute or a CSS `direction`)
  // it sits at the start-side end, in the 28px the select and `.sel-v` leave it, never over the choice (#28179).
  const ic = rule(PLACES, `${P} .pdefs .sel.pd-sel.pd-sel.pd-sel>.ic`);
  assert.deepEqual(ic, { "inset-inline": "auto -3.1px" }, "its chevron's ink on the row's end, logical");
  assert.doesNotMatch(PLACES, /\.pdefs[^{]*:dir\(rtl\)>\.ic\{/, "no :dir-only physical flip left on the row's chevron");
  assert.equal(s["padding-inline"], "0 28px", "the select leaves the chevron's 28px at its end");
  assert.equal(rule(PLACES, `${P} .pdefs .sel.pd-sel.pd-sel.pd-sel>.sel-v`)["padding-inline"], "0 28px", "and so do its words");
  // The picker keeps its address and its label (Places.tsx).
  const tsx = read("settings/Places.tsx");
  assert.match(tsx, /<section class="us-sec pdef" aria-labelledby="def-h" id="pl-def" data-sec-name="Where new runs start">/);
  assert.match(tsx, /<label for="pl-def-t">Where new runs start<\/label>/);
  assert.match(tsx, /<PlaceTargetPicker id="pl-def-t"/);
});

test("the phone's machine row: one aligned grid, its facts parted by room, never a dot", () => {
  const R = 'html[data-u-at="phone"] .plc2 .pls-nodes .nds>li.ndr-p';
  const an = rule(PLACES, `${R} .pnm-p>.an`);
  assert.equal(an.display, "grid");
  assert.equal(an["grid-template-columns"], "20px minmax(0,1fr) auto");
  assert.equal(an["min-height"], "56px");
  assert.equal(an.padding, "10px 0");
  const meta = rule(PLACES, `${R} .pmeta`);
  assert.equal(meta.gap, "2px 10px");
  assert.equal(meta["flex-wrap"], "wrap");
  assert.equal(rule(PLACES, `${R} .an>.pnm-t`).display, "grid", "the name and its facts in one column: the facts start on the name's edge");
  assert.equal(rule(PLACES, `${R} .an>.cv`)["grid-column"], "4");
  const tsx = read("settings/Places.tsx");
  const phoneRow = tsx.slice(tsx.indexOf("const phoneRow = () =>"), tsx.indexOf("// The list's row (UX-06)"));
  assert.ok(phoneRow.length > 200, "the phone's row");
  assert.doesNotMatch(phoneRow, /·|•|u-dot|status-dot/, "no dots between the facts");
  assert.match(phoneRow, /<span class="one">\s*<bdi>\{shownName\(\)\}<\/bdi>\s*<\/span>/, "the name in the row's button, where every test finds it");
  assert.match(phoneRow, /<LMore \{\.\.\.mo\(\)\} \/>/);
  assert.match(tsx, /<Show when=\{!phone\(\)\} fallback=\{phoneRow\(\)\}>/);
});

test("a row's actions on the phone are behind a quiet More; the desktop keeps its buttons", () => {
  const parts = read("settings/DetailParts.tsx");
  assert.match(parts, /triggerClass="u-ib us-more" trigger=\{<Ic i="i-more" class="u-ic" \/>\}/);
  assert.match(parts, /align="end"/);
  assert.match(parts, /<Show when=\{withChev && !props\.more && !props\.press\}>/, "a More, or a press of its own, stands in for a row's chevron");
  assert.match(parts, /more=\{r\(\)\.more\}/, "the phone's rows of a table carry it; the desktop's table never draws it");
  const places = read("settings/Places.tsx");
  // Machines: Pause or Resume or Turn on, then Turn off in the fault colour; none offline or with the hub paused.
  const nm = places.slice(places.indexOf("const nodeMore = "), places.indexOf("const NodeRow = "));
  assert.match(nm, /if \(!online\(n\) \|\| !hubUp\(\)\) return undefined;/);
  assert.match(nm, /\{ value: "off", label: "Turn off", danger: true \}/);
  assert.match(nm, /if \(v === "off"\) return turnOff\(n\);/, "through Turn off's own confirm");
  // An Isolated VM's Stop, in its own area.
  assert.match(read("settings/IsolatedVms.tsx"), /more=\{phone\(\) \? \{ label: `More for \$\{vmName\(x\(\)\.vm\)\}`, items: \[\{ value: "stop", label: "Stop", danger: true/);
  // The hub's and this machine's State buttons are the kit's.
  const acts = places.slice(places.indexOf("const hubActs = "), places.indexOf("// ---------------------------------------------------------- a node's row"));
  assert.doesNotMatch(acts, /class="btn/);
  assert.equal((acts.match(/class="u-btn( pri)?"/g) ?? []).length, 6);
  const dev = read("settings/Devices.tsx");
  assert.match(dev, /const signsOut = \(x: Row\) => d\.mine\(x\) && x\.id !== d\.self\(\);/, "only this member's other devices");
  assert.match(dev, /phone\(\) && signsOut\(x\)\s*\?/);
  assert.match(dev, /\{ value: "out", label: "Sign out", danger: true \}/);
  assert.match(dev, /<SignOutConfirm d=\{asked\(\)\} open=\{!!asking\(\)\}/, "through a confirm, as the device's page");
  const sbx = read("settings/Sandboxes.tsx");
  assert.match(sbx, /s\.can_wake === true && state === "sleeping" \? \[\{ value: "wake", label: "Wake" \}\]/);
  assert.match(sbx, /if \(stopAsks\(s, resumes\(\)\)\) return void setStopping\(\{ s, name \}\);/);
  const upd = read("settings/Updates.tsx");
  assert.match(upd, /<div class="us-row us-pick">\s*<LWords name="Release track"/);
  assert.match(upd, /<span class="us-row-v us-pick-v" aria-hidden="true">/);
});
