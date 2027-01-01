// Ask Attached residuals (Review 2 of #20664): the Attached label on a captionless first row's line, a picture row's
// keyboard focus tinted as every other row's, and why media is not shown in a row's two words. The geometry itself is
// measured in a real browser by test/ask-attached-shots.mjs (its `captionless` state); this holds the rules in place.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const css = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8")).replace(/\/\*[\s\S]*?\*\//g, "");
/** A multi-line sheet (secret.css) as one line: no space around its punctuation, as the dense sheets are written. */
const squash = (s) => s.replace(/\s+/g, " ").replace(/\s*([{};,>])\s*/g, "$1").replace(/:\s+/g, ":");
/** The body of the at-rule that starts with `head`, to its own closing brace (never past it, never to the file's end). */
const block = (src, head) => {
  const at = src.indexOf(head);
  assert.ok(at >= 0, `${head} is in the sheet`);
  const open = src.indexOf("{", at);
  let depth = 0;
  for (let i = open; i < src.length; i++) {
    if (src[i] === "{") depth++;
    else if (src[i] === "}" && --depth === 0) return src.slice(open + 1, i);
  }
  assert.fail(`${head} is never closed`);
};

test("N1: the Attached label stands over its rows, as every part's label does, 8px clear of them", () => {
  const focus = css("design/asks-focus.css");
  assert.ok(focus.includes(".bd .akl>.akl-r{display:grid;grid-template-columns:minmax(0,1fr);row-gap:4px;min-width:0}"), "one edge: a label over its words");
  assert.ok(focus.includes(".bd .akl>.akl-r:has(>dd>.akl-at){row-gap:8px}"));
  assert.ok(!focus.includes("akl-atk{padding-top"), "no offset left over from the label column");
});

test("N2: a picture row's keyboard focus tints the row as every other row's does, never an outline", () => {
  const blocks = css("design/asks-blocks.css");
  const tint = "background:color-mix(in srgb,var(--u-text) 10%,var(--lge-bg))";
  assert.ok(blocks.includes(`.lge>.lge-item:has(>.lge-open:focus-visible){${tint}}`), "the other rows' tint");
  assert.ok(blocks.includes(`.lge>.lge-media:has(>.lge-pic:focus-visible){${tint}}`), "the picture row's, the same");
  // A picture that could not be read leaves its bare row holding the focus (AskAttached.tsx): tinted the same.
  assert.ok(blocks.includes(`.lge>.lge-item:focus-visible{${tint}}`), "a failed picture's bare row, the same");
});

test("N3: askMedia says why in two words, never a sentence", () => {
  // Its words (`mediaWords.ts`) sit apart from what reads it, so the first screen carries them alone.
  const src = ["asks/askMedia.ts", "asks/mediaWords.ts"].map((p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"))).join("\n");
  assert.ok(!src.includes('"Not available."') && !src.includes("can't be shown here"), "no sentence left");
  assert.ok(src.includes('export const NOT_SHOWN = (): string => "Preview unsupported";'));
  assert.ok(src.includes('"Playback unavailable" : "Preview unavailable"'));
});

test("#24147 + #24394 P2-1: the ask's answer bar docks on the pane's very foot past its padding and an iPad's safe area, Tab never under it", () => {
  const app = css("design/app.css");
  const focus = css("design/asks-focus.css");
  const safe = "var(--u-safe-b,0px)";
  // The pane's padding the sticky bar is measured inside (24px, and an iPad's home indicator on the wide frame): the
  // rules move together.
  assert.ok(app.includes(".app.r27>.main{overflow-y:auto;overscroll-behavior:contain;padding-bottom:24px}"), "the pane keeps 24px under its last line");
  assert.ok(app.includes(`.app.r27:where(:not(.phn))>.main{padding-bottom:calc(24px + ${safe})}`), "and the wide frame's pane an iPad's safe area too");
  assert.ok(focus.includes(".bd .akb{position:sticky;bottom:0;"), "the bar is sticky at the foot");
  const dock = ".bd .app.r27:not(.phn,.phn *)>.main.akv :is(.akb,.akn-foot)";
  assert.ok(
    focus.includes(`${dock}{bottom:calc(-24px - ${safe});margin-bottom:calc(-24px - ${safe});padding:10px max(16px,calc((100% - 752px)/2)) max(12px,${safe});border-radius:0}`),
    "docked on the edge past the safe area, the ask ends there, its foot 12px or the home indicator's room, its controls on the ask's column, a notice's foot the same",
  );
  assert.ok(!focus.includes(`${dock}{bottom:-24px;margin-bottom:-24px}`), "no fixed 24px left over");
  // #32141: every control in the ask reached by Tab clears the bar and the safe area under it, an Attached row's and
  // any other (a question's option or field, a link, a block's button, a summary, a player, a file question's chip),
  // only while a bar is docked (an answered ask, a pinned file's single verdict: none); never the docked bars' own
  // controls (a margin there scrolls the pane to its end), nor a sheet's over the pane, nor a pinned file Expanded or in
  // Compare (fixed over the window), nor one in a box that scrolls of its own (a margin scrolls every box it is in): a
  // diff, a page shown, a preview, a change, and a pinned file's own scrollers, the very list ask-view.css hands a
  // wheel on from. Measured in a browser by test/ask-tab-clearance.test.mjs.
  const bars = ":is(.akb,.akn-foot,.um-secret-stick>.um-secret-bar)";
  const ctl = ":is(a[href],button,input,select,textarea,summary,audio[controls],video[controls])";
  const over = '.akp-file:is([data-placement="compare"],[data-placement="fullpage"])';
  const pinScrollers = ":is(.dlv-canvas,.dlv-office-docwrap,.dla-long-scroll,.dla-media-v,.dlv-notes-scroll,.pdfe-thumbs,.dla-grid,.dla-md,.dla-code-host,.dla-diff,.dla-raw,.dla-plain,.dlva-rows)";
  const docked = `:not(:is(.akb,.akn-foot,.um-secret-stick>.um-secret-bar,dialog,[role$=dialog],.pz-d,.vpw,.pgr-c,.chg,${over.replace(/"/g, "")},.akp-file ${pinScrollers}) *)`;
  // The pane says whether a bar is docked (its own `:has()`); the controls read it, no `:has()` left of their tags
  // (css-has-perf.test.mjs), and are 0 undocked.
  assert.ok(
    focus.includes(`.bd .app.r27:not(.phn,.phn *)>.main.akv:has(${bars}){--akv-tab-mb:calc(200px + ${safe})}`) &&
      focus.includes(`.bd .app.r27:not(.phn,.phn *)>.main.akv ${ctl}${docked}{scroll-margin-bottom:var(--akv-tab-mb,0px)}`),
    "any control reached by Tab clears the bar and the safe area under it, while a bar is docked",
  );
  // The pin's scrollers are the ones ask-view.css hands a wheel on from: one list, kept in step.
  const view = squash(css("asks/ask-view.css"));
  assert.ok(view.includes(`.akp-file:not([data-placement="compare"]):not([data-placement="fullpage"]) ${pinScrollers}{overscroll-behavior-y:auto}`), "the pin's own scrollers, as ask-view.css lists them");
  // A file question's chips clear the bar: its list is a plain grid, never a scroller of its own.
  assert.ok(!/\.akfu-l[,)]/.test(focus.match(/\.main\.akv :is\(a\[href\][^{]*\{scroll-margin-bottom/)?.[0] ?? "x"), "a file question's chips are not left out");
  assert.doesNotMatch(squash(css("design/asks-files.css")), /\.akfu-l\{[^}]*overflow-y/, "the file list never scrolls itself");
  assert.ok(!focus.includes(".main.akv .akl-at>li :is(a[href],button){scroll-margin-bottom"), "no Attached-only rule left beside it");
  assert.equal(focus.match(/--akv-tab-mb:calc\(200px/g)?.length, 1, "one clearance, never two to keep in step");
  assert.equal(focus.match(/scroll-margin-bottom:/g)?.length, 1, "one clearance rule");
  // Nor a second in another sheet: Note on the whole deliverable (asks-pages.css) clears the bar by this rule.
  assert.ok(!/scroll-margin/.test(css("design/asks-pages.css")), "no clearance of its own in asks-pages.css");
  // The phone's bar ends the ask (static) and is pinned to the viewport's foot (b22e1c37eb), untouched.
  assert.ok(focus.includes(".bd .phn .akv .akb{position:static;margin-top:0;margin-bottom:-16px;padding-block:10px max(12px,var(--u-safe-b,0px))}"), "the phone's bar ends the ask over the one safe area, never 12px on top of it (12px, the keys up: --u-safe-b is 0)");
  assert.ok(focus.includes(".bd .app.r27.phn>.main.akv>.akv-a>:is(.akb,.akn-foot){order:2}"), "the bar (and Notice Focus's foot) after the spacer, on the pane's foot");
});

test("an ask's answer bar and a notice's foot run their pane end to end, their controls on the page's own column, nothing stacked under what Always grants", () => {
  const view = css("asks/ask-view.css");
  const split = css("design/inbox-split.css");
  const focus = css("design/asks-focus.css");
  const page = ":is([data-ask],[data-notice])";
  const feet = ":is(.akb,.akn-foot)";
  const pane = `.bd .app.r27:not(.phn)>.main.akv${page}`;
  assert.ok(view.includes(`${pane}{padding-inline:0}`), "the pane keeps no sides of its own");
  assert.ok(
    view.includes(`${pane}>:is(.akv-nav,.sy-off,.akv-ld,.akv-nf),${pane}>.akv-a>:not(${feet}){box-sizing:border-box;width:calc(100% - 32px);max-width:752px;margin-inline:auto}`),
    "every other row holds the 752px column, 16px in",
  );
  // Beside the Inbox's list: that same column in the middle of the pane, never one of the split's own from its start.
  const ib = ".bd .app.r27.ib-on>.main.akv.akv";
  assert.ok(!split.includes(`${ib}>`) && !split.includes(`${ib}:is([data-ask]`) && !/--akv-in|752px|768px/.test(split), "the split says no column");
  assert.ok(split.includes(`${ib}{justify-self:end;box-sizing:border-box;width:calc(100% - var(--ib-l))}`), "no sides of the pane's own there either");
  // The phone's notice foot as its ask's bar: 10px over, 12px or the safe area under, never one on top of the other.
  assert.ok(view.includes(".bd .phn .akv .akn-foot{bottom:-16px;margin-inline:calc(-1 * var(--phx,16px));margin-bottom:-16px;padding:10px 16px max(12px,var(--u-safe-b,0px))}"));
  // A secret's bar steps back over the column's own start alone: a question has no label column to step over.
  assert.ok(view.includes("margin-inline-start:calc(-1*var(--akv-in))") && !/--akv-lab|var\(--lab\)/.test(view + focus));
  // Each asks its own width: the words their column, the bar its controls' room (the fold at 700px).
  assert.ok(focus.includes(".bd :is(.akv-b,.akn-words,.akn-links,.akv .akb){container:akask/inline-size}"));
  assert.ok(!/\.akv-a\{[^}]*container/.test(focus), "never the whole ask, as wide as the pane now");
  assert.ok(css("design/asks-fixes.css").includes(".bd .akb>.ask-alw.ask-alw{padding-block:0;text-align:center}"), "the bar's gap and foot are its room, the middle its place");
});

test("#32045: a secret part's docked bar stays within its own part (no ask-wide hoist), its reasons beside it", () => {
  // The words-mode field lives in the bar and is found beside the part: an ask-wide hoist would break that.
  assert.match(asEnglish(readFileSync(resolve(SRC, "asks/SecretPart.tsx"), "utf8")), /parentElement\?\.querySelector[^\n]*\.um-secret-bar textarea/, "focusSecretIn finds the words field beside its part");
  const raw = readFileSync(resolve(SRC, "design/secret.css"), "utf8");
  assert.ok(raw.replace(/\s+/g, " ").includes("waves 32045 and 32062"), "the decision is written beside the rule");
  assert.doesNotMatch(raw, /#[0-9a-f]{3,8}\b/i, "no item number written as #nnnnn: secret-ask.test.mjs reads it as a colour");
  const secret = squash(css("design/secret.css"));
  assert.ok(!/um-secret-bar\{[^}]*position:fixed/.test(secret), "never fixed to the pane, out of its part");
});

test("#24394 P2-2: a secret ask's own sticky bar docks as the page's bar does, never over what follows it", () => {
  const secret = squash(css("design/secret.css"));
  const safe = "var(--u-safe-b,0px)";
  const wide = ".bd .app.r27:not(.phn,.phn *)>.main.akv";
  assert.ok(secret.includes(".bd .akv .um-secret-stick>.um-secret-bar{position:sticky;bottom:0;z-index:3;}"), "sticky as the page's one bar");
  assert.ok(
    secret.includes(`${wide} .um-secret-stick>.um-secret-bar{bottom:calc(-24px - ${safe});padding-bottom:max(12px,${safe});}`),
    "on the desktop frame: on the pane's very foot, its buttons clear of the home indicator",
  );
  // The ask ends at the bar only when the bar is its last box: "What it rests on" (an ask with blocks) keeps its place.
  assert.ok(
    secret.includes(`${wide}>.akv-a>.akv-b:last-child>.akv-parts:last-child>.akv-pt:last-child>.akq-b>.um-secret-stick:last-child>.um-secret-bar{margin-bottom:calc(-24px - ${safe});}`),
    "the end margin only when nothing follows the bar",
  );
  assert.ok(!/\.um-secret-stick>\.um-secret-bar\{[^}]*margin-bottom/.test(secret.replace(/\.akv-b:last-child[^{]*\{[^}]*\}/g, "")), "never a bare end margin over a following box");
  assert.ok(secret.includes(".bd .phn .akv .um-secret-stick>.um-secret-bar{position:static;}"), "the phone's bar stays in flow");
  // Light keeps Dark's steps, as the page's own bar does (ask-view.css): the tray a step past the panel, its field the ground.
  assert.ok(
    secret.includes(':is(html[data-mode="paper"] .bd,.pd[data-mode="paper"]) .akv .um-secret-wrap:not(.um-secret-inl)>.um-secret-bar{background:color-mix(in srgb,var(--u-text) 9%,var(--u-ground));--step:var(--u-ground);--u-step:var(--u-ground);}'),
    "the Light tray stands off the ground",
  );
  assert.ok(css("asks/ask-view.css").includes(':is(html[data-mode="paper"] .bd,.pd[data-mode="paper"]) .akv :is(.akb,.akn-foot){background:color-mix(in srgb,var(--u-text) 9%,var(--u-ground));--step:var(--u-ground)}'), "the page's own bar, the same");
});

test("#47112 Note-G: a picture and a recording or clip each ask again whether it plays once read again, never stuck on why", () => {
  const src = asEnglish(readFileSync(resolve(SRC, "asks/AskAttached.tsx"), "utf8"));
  /** The body of the component `name`, to the next top-level function. */
  const body = (name) => {
    const at = src.indexOf(`function ${name}(`);
    assert.ok(at >= 0, `${name} is in AskAttached.tsx`);
    const next = src.slice(at + 1).search(/\n(export )?function /);
    return next < 0 ? src.slice(at) : src.slice(at, at + 1 + next);
  };
  for (const name of ["PictureDrawn", "PlayedEvidence"]) {
    const b = body(name);
    assert.ok(b.includes("const [broken, setBroken] = createSignal(false"), `${name} keeps whether it plays`);
    assert.ok(b.includes("createEffect(url, () => void setBroken(false));"), `${name} asks again of each one read`);
  }
});

test("#47112 Minor-1: each focus the row moves itself is read from the page, and waits for its return while it is away", () => {
  const src = asEnglish(readFileSync(resolve(SRC, "asks/AskAttached.tsx"), "utf8"));
  /** What stands from `from` up to `to`, both there and in that order: never an empty slice that holds anything true. */
  const between = (from, to) => {
    const start = src.indexOf(from), end = src.indexOf(to);
    assert.ok(start >= 0, `${JSON.stringify(from)} is in AskAttached.tsx`);
    assert.ok(end > start, `${JSON.stringify(to)} is in AskAttached.tsx, after ${JSON.stringify(from)}`);
    return src.slice(start, end);
  };
  const helper = between("const moveTo = ", "const rowLeft = ");
  assert.ok(helper.includes("el.focus({ preventScroll: true });"), "it moves the focus");
  assert.ok(helper.includes("if (document.activeElement !== el) return false;"), "it reads where the focus landed");
  assert.ok(helper.includes("if (!document.hasFocus()) switchedAway(el, left);"), "it waits for the page's return while away");
  assert.ok(src.includes("picFocused = moveTo(pic, picLeft);"), "the picture's focus, taken back, is known");
  assert.ok(src.includes("openFocused = moveTo(to, openLeft);"), "its name's focus, taken, is known");
  assert.ok(src.includes("if (!moveTo(row, letRowGo)) letRowGo();"), "the bare row, taken while away, lets its tabindex go on return");
  // No bare `.focus()` left in the row's moves: each goes through the one reading.
  const moves = between("// Whether a press waited is read with the fault", "  return (\n    <li ref={row}");
  assert.equal([...moves.matchAll(/\.focus\(/g)].length, 0, "every move goes through moveTo");
});
