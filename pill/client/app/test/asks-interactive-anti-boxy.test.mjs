// The setup editor and every proposal edited in place (design/asks-interactive.css) drawn flat, as the anti-boxy rule
// asks (rul_01MACWFTBZBF11Q0BDW97AMY11): its fields (`.aki-in`: Name, a role's When to use, a rule's words), the project's icon tile (`.aki-icon`) and the model's chip (`.u-mp-chip`, "Default model") stand off the
// surface under them by a tone step alone, never a line round them, at rest or in use. That step is the surface's own
// (`--step`, the boards' pair with `--surf`): an ask's page (the ground) and a thread's card (a panel) each
// say theirs, so nothing is drawn in the very colour of the card it sits on (#52471). Read from the stylesheet;
// test/sidebar-pages-kit-seg-shots.mjs measures it drawn on both (itm_01MAFH2S4GVYV51E9NWX8PFDWT).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const sheet = readFileSync(resolve(SRC, "design/asks-interactive.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
/** Windows' High Contrast, where a step cannot show and an edge must: held to rules of its own, below. */
const FORCED = /@media \(forced-colors: active\) \{([\s\S]*?)\n\}/g;
const forced = [...sheet.matchAll(FORCED)].map((m) => m[1]);
/** The sheet everywhere else, which draws no line. */
const css = sheet.replace(FORCED, "");

/** Every innermost rule (nested ones too) as [selectors, declarations]. */
const rulesOf = (text) => [...text.matchAll(/([^{}@;]+)\{([^{}]*)\}/g)].map((m) => [m[1].split(",").map((s) => s.trim()).filter(Boolean), m[2]]);
const rules = rulesOf(css);
/** The selector's subject: its last compound. */
const subject = (sel) => sel.split(/\s*[\s>+~]\s*/).filter(Boolean).at(-1) ?? "";
const FLAT = ["aki-in", "aki-icon", "u-mp-chip"];
const about = (cls) => rules.filter(([sels]) => sels.some((s) => new RegExp(`\\.${cls}(?![\\w-])`).test(subject(s))));
const decl = (body, prop) => [...body.matchAll(new RegExp(`(?:^|;|\\s)${prop}\\s*:\\s*([^;]+)`, "g"))].map((m) => m[1].trim());

test("no field, icon tile or model chip of the editor draws a line round itself: no border, ring or outline", () => {
  const lined = [];
  for (const cls of FLAT)
    for (const [sels, body] of about(cls))
      for (const m of body.matchAll(/(?:^|;|\s)((?:border(?:-(?:top|right|bottom|left|block|inline)(?:-(?:start|end))?)?(?:-(?:width|style|color))?)|box-shadow|outline(?:-\w+)?)\s*:\s*([^;]+)/g)) {
        const [, prop, value] = m;
        if (/^(?:0(?:px)?|none)(?:\s*!important)?$/.test(value.trim())) continue;
        // A clear border is a finger's room round what is painted (36 in 44), never a line.
        if (/^\d+px solid transparent$/.test(value.trim())) continue;
        lined.push(`${sels.join(", ")} { ${prop}: ${value.trim()} }`);
      }
  assert.deepEqual(lined, []);
});

test("in High Contrast alone a field and the icon tile keep an edge, inside their fill and in the system's colours", () => {
  assert.equal(forced.length, 1, "one block, apart from every other rule");
  assert.doesNotMatch(css, /forced-colors|forced-color-adjust|\b(?:Field|FieldText|ButtonFace|ButtonText|ButtonBorder|GrayText)\b/, "none of it outside the block");
  const own = rulesOf(forced[0]);
  /** What the block says of `sel`, its rules one over the other. */
  const of = (sel) => Object.fromEntries(own.filter(([sels]) => sels.includes(sel)).flatMap(([, body]) => [...body.matchAll(/([\w-]+)\s*:\s*([^;]+);/g)].map((m) => [m[1], m[2].trim()])));
  const edge = (colour) => `inset 0 0 0 1px ${colour}`;
  assert.deepEqual(of(".aki-in"), { "--text-2": "GrayText", "forced-color-adjust": "none", background: "Field", color: "FieldText", "box-shadow": edge("ButtonBorder") });
  // Two classes: one alone loses its ink to the board's `.scr button`.
  assert.deepEqual(of(".aki-icon.aki-icon"), { "forced-color-adjust": "none", background: "ButtonFace", color: "ButtonText", "box-shadow": edge("ButtonBorder") });
  assert.deepEqual(of(".aki-in::placeholder"), { color: "GrayText", opacity: "1" });
  for (const sel of [".aki-in:disabled", ".aki-icon:disabled"]) assert.deepEqual(of(sel), { color: "GrayText", "box-shadow": edge("GrayText"), opacity: "1" }, sel);
  // Nothing else is said there: no outline (the focus takes it off), no colour of ours, nothing that moves a thing.
  assert.deepEqual([...new Set(own.flatMap(([sels]) => sels))].sort(), [".aki-icon.aki-icon", ".aki-icon:disabled", ".aki-in", ".aki-in::placeholder", ".aki-in:disabled"]);
  assert.doesNotMatch(forced[0], /outline|#[0-9a-f]{3,8}\b|rgba?\(|(?:^|[\s;{])(?:border|height|width|min-|max-|padding|margin)[\w-]*\s*:/i);
});

test("on the phone's frame a field stands 44px under a mouse too, and a text area keeps a finger's room", () => {
  const phone = css.match(/\nhtml\[data-u-at="phone"\] \{([\s\S]*?)\n\}/);
  assert.ok(phone, "the phone's own block");
  const own = rulesOf(phone[1]);
  const says = (sel, prop) => own.filter(([sels]) => sels.includes(sel)).flatMap(([, body]) => decl(body, prop));
  assert.deepEqual(says("input.aki-in", "min-height"), ["44px"]);
  assert.deepEqual(says(".aki-area", "padding-block"), ["10px"]);
});

test("a field and the icon tile are a step off the surface they sit on, on its own --step, in soft panel corners", () => {
  for (const cls of ["aki-in", "aki-icon"]) {
    const base = rules.find(([sels]) => sels.length === 1 && sels[0] === `.${cls}`);
    assert.ok(base, `.${cls} has its own rule`);
    assert.deepEqual(decl(base[1], "background"), ["var(--step, var(--u-control-g))"], `.${cls}: the surface's step`);
    assert.deepEqual(decl(base[1], "border"), ["0"], `.${cls}: no line`);
    assert.deepEqual(decl(base[1], "border-radius"), ["var(--u-r-panel)"], `.${cls}: soft corners`);
  }
});

test("a field of one line is a pill, as the kit's (.u-input); one of several keeps a panel's corners", () => {
  const radius = (sel) => rules.filter(([sels]) => sels.includes(sel)).flatMap(([, body]) => decl(body, "border-radius"));
  assert.deepEqual(radius("input.aki-in"), ["var(--u-r-pill)"]);
  assert.deepEqual([...radius(".aki-area"), ...radius("textarea.aki-in")], [], "a text area keeps .aki-in's own");
});

test("no surface hands the editors a step of its own: each takes the step of what it sits on", () => {
  assert.deepEqual(rules.filter(([, body]) => decl(body, "--step").length).map(([sels]) => sels.join(", ")), []);
});

test("a one-line proposal keeps a field's own height: 44px under a finger, no rule of its own over it", () => {
  assert.deepEqual(about("aki-prop-l"), []);
  const heights = rules.filter(([sels]) => sels.includes(".aki-in")).flatMap(([, body]) => decl(body, "min-height"));
  assert.deepEqual(heights, ["36px", "44px"], "a mouse's, then a finger's");
});

test("no mode hands a field or the icon a colour of its own over the surface's step (Light's paper-on-paper)", () => {
  const over = [];
  for (const cls of ["aki-in", "aki-icon"])
    for (const [sels, body] of about(cls)) if (sels.some((s) => /data-mode/.test(s)) && decl(body, "background(?:-color)?").length) over.push(sels.join(", "));
  assert.deepEqual(over, []);
});

test("the model's chip takes the step of the surface it sits on, so it shows on a thread's card", () => {
  for (const sel of [".aki-model-c > .u-mp-chip", ".aki-f-model > .u-mp-chip"]) {
    const steps = rules.filter(([sels]) => sels.includes(sel)).flatMap(([, body]) => decl(body, "--u-step"));
    assert.deepEqual(steps, ["var(--step, var(--u-control-g))"], sel);
  }
});

test("under a finger the chip beside the stepper paints as tall as it: 36 inside 44, its fill off the clear border", () => {
  // Twice: any finger's, and the phone's frame, whose own tap height is 44 already.
  const chip = rules.filter(([sels]) => sels.includes(".aki-f-model > .u-btn.u-mp-chip")).map(([, body]) => ["border-block", "border-radius", "background-clip"].map((p) => decl(body, p)[0]));
  assert.deepEqual(chip, Array(2).fill(["4px solid transparent", "18px / 22px", "padding-box"]));
});

test("the editor's fields and icon still carry the classes drawn flat here", () => {
  const editor = readFileSync(resolve(SRC, "asks/ProposalEditor.tsx"), "utf8");
  assert.match(editor, /class="aki-in"/, "a one-line field");
  assert.match(editor, /class="aki-in aki-area"/, "a field of several lines");
  assert.match(editor, /class="aki-icon"/, "the icon tile");
  assert.match(editor, /class="aki-f aki-f-model"/, "the model's field");
});

test("the setup editor rules no lines: its name and its team stand apart by space, and its note by its tone", () => {
  const lined = [];
  for (const [sels, body] of rules)
    if (sels.some((x) => /\.aki-(?:ps|sec|role|note|pal)/.test(x)))
      for (const m of body.matchAll(/(?:^|;|\s)(border(?:-\w+)*|box-shadow|outline)\s*:\s*([^;]+)/g)) if (!/radius/.test(m[1])) lined.push(`${sels.join(", ")} { ${m[1]}: ${m[2].trim()} }`);
  assert.deepEqual(lined, []);
});

test("Open Project setup is a pill, 44px under a finger", () => {
  const go = rules.filter(([sels]) => sels.includes(".aki-go > a.btn"));
  assert.ok(go.some(([, body]) => decl(body, "border-radius")[0] === "var(--u-r-pill)"));
  assert.ok(go.some(([, body]) => decl(body, "min-height")[0] === "44px"));
});

test("Project and Team are heads of one height: Edited and Reset come and go in Project's with nothing moved", () => {
  const head = rules.filter(([sels]) => sels.includes(".aki-sec-h"));
  assert.deepEqual(head.flatMap(([, body]) => decl(body, "height")), ["20px"], "the head's own line, under a finger too");
  const editor = readFileSync(resolve(SRC, "asks/ProjectSetupEditor.tsx"), "utf8");
  assert.match(editor, /class="aki-sec-h">\s*<h4 class="aki-h" id=\{fid\("project-h"\)\}>\s*Project\s*<\/h4>\s*<EditedMark /, "they stand in Project's head");
  assert.match(editor, /class="aki-sec-h">\s*<h4 class="aki-h" id=\{fid\("team-h"\)\}>\s*Team\s*<\/h4>/, "Team's is drawn the same");
});

test("the icon and the name are 44px under a mouse and a finger alike, the name still named to a screen reader", () => {
  const of = (sel, prop) => rules.filter(([sels]) => sels.includes(sel)).flatMap(([, body]) => decl(body, prop));
  assert.deepEqual([of(".aki-ps-h > .aki-icon", "width"), of(".aki-ps-h > .aki-icon", "height"), of(".aki-ps-h input.aki-in", "min-height")], [["44px"], ["44px"], ["44px"]]);
  const editor = readFileSync(resolve(SRC, "asks/ProjectSetupEditor.tsx"), "utf8");
  assert.match(editor, /<LineField id=\{fid\("name"\)\} label="Name" hideLabel /);
  assert.match(editor, /<ModelField label="Model" hideLabel /);
});

test("an ask's facts keep one value edge: every list's labels take the same 96px", () => {
  const blocks = readFileSync(resolve(SRC, "design/asks-blocks.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.match(blocks, /\.kv\.rbk-kv>div\{grid-template-columns:96px minmax\(0,1fr\);column-gap:12px\}/);
  assert.match(blocks, /\.rbk-kv dt\{min-width:0;overflow-wrap:anywhere\}/);
});

test("a pal stands beside its name and help, as tall as the two and as the project's icon", () => {
  const of = (prop) => rules.filter(([sels]) => sels.includes(".aki-pal")).flatMap(([, body]) => decl(body, prop));
  assert.deepEqual([of("align-self"), of("width"), of("height")], [["start"], ["44px"], ["44px"]]);
  assert.match(readFileSync(resolve(SRC, "asks/ProjectSetupEditor.tsx"), "utf8"), /<RoleBotAvatar [^>]*size=\{44\}/);
});

// ── A proposed rule or role (ProposalCard.tsx, itm_01MAH1BYRSSHRWYJEN7DRYNEKW) ─────────────────────────────────────

test("a proposed rule or role rules no lines and casts no shadow, at rest or edited; a card's parts stand apart by space", () => {
  const ours = /\.(?:aki-(?:card|act|words|toks?|m|m-[nq]|was|facts|role-id|f-name)|akq-act)(?![\w-])/;
  const seen = rules.filter(([sels]) => sels.some((x) => ours.test(x)));
  assert.ok(seen.length >= 15, `its own rules: ${seen.length}`);
  const lined = [];
  for (const [sels, body] of seen)
    for (const m of body.matchAll(/(?:^|;|\s)(border(?:-(?:top|right|bottom|left|block|inline))?(?:-(?:width|style|color))?|box-shadow|outline(?:-\w+)?)\s*:\s*([^;]+)/g)) if (!/^0$/.test(m[2].trim())) lined.push(`${sels.join(", ")} { ${m[1]}: ${m[2].trim()} }`);
  assert.deepEqual(lined, []);
  const between = rules.find(([sels]) => sels.includes(".bd article.ask.ask > .pt:has(> .aki-card) + .pt:has(> .aki-card)"));
  assert.deepEqual(decl(between[1], "border-top"), ["0"], "no line between a bundle's rule and its role");
});

test("what a role runs on reads as pills a step off the card, never sharp nor in a colour of their own", () => {
  const tok = rules.find(([sels]) => sels.length === 1 && sels[0] === ".aki-tok")[1];
  assert.deepEqual([decl(tok, "border-radius"), decl(tok, "background")], [["var(--u-r-pill)"], ["var(--step, var(--u-control-g))"]]);
  for (const [sels, body] of rules) if (sels.some((x) => /\.aki-(?:card|facts|words|tok)/.test(x))) assert.doesNotMatch(body, /#[0-9a-f]{3,8}\b|rgb|orange/i, sels.join(", "));
});

test("Edit, Edited and Reset stand on a line of one height and never move what is under it; 44px under a finger", () => {
  const act = rules.filter(([sels]) => sels.includes(".aki-act .lk.lk"));
  assert.deepEqual(act.flatMap(([, b]) => [...decl(b, "min-width"), ...decl(b, "min-height")]), ["44px", "44px"]);
  assert.deepEqual(rules.filter(([sels]) => sels.includes(".bd .akq > .akq-act")).flatMap(([, b]) => decl(b, "height")), ["26px"], "a question's own line");
  // In the question's own last column, one or two: a column of its own squeezed the card and cut its words off.
  assert.deepEqual(rules.filter(([sels]) => sels.includes(".bd .akq > .akq-act")).flatMap(([, b]) => decl(b, "grid-column")), ["-2 / -1"]);
  const editor = readFileSync(resolve(SRC, "asks/ProposalEditor.tsx"), "utf8");
  assert.equal((editor.match(/\bwatch\(t\);/g) ?? []).length, 2, "every growing field is fitted again as its width changes");
  const card = readFileSync(resolve(SRC, "asks/ProposalCard.tsx"), "utf8");
  assert.match(card, /<div class="aki-sec-h">/, "on a card, the setup editor's own head (20px)");
  // Read or edited, the card brings no margin of its own to move by.
  assert.deepEqual(rules.filter(([sels]) => sels.includes(".aki-card.aki-card")).flatMap(([, b]) => decl(b, "margin-block")), ["0"]);
});

test("its facts keep one value edge, never past every ask's 96px of labels; a role's name is never smaller than its words", () => {
  const of = (sel, prop) => rules.filter(([sels]) => sels.includes(sel)).flatMap(([, b]) => decl(b, prop));
  assert.deepEqual([of(".aki-facts", "grid-template-columns"), of(".aki-facts > div", "grid-template-columns")], [["fit-content(96px) minmax(0, 1fr)"], ["subgrid"]]);
  assert.deepEqual([of(".aki-card .aki-role-n", "font"), of(".aki-words", "font")], [["var(--t-read, var(--u-t-read))"], ["var(--t-read, var(--u-t-read))"]]);
});

test("a bundle's changes stand further apart than anything inside one, on a card", () => {
  // By the whole selector: one with a list inside `:is()` is cut at its comma above.
  const px = (sel, prop) => Number.parseFloat(rules.filter(([sels]) => sels.join(", ") === sel).flatMap(([, b]) => decl(b, prop))[0]);
  const inside = px(".aki-card.aki-card", "gap");
  const own = px(".bd article.ask.ask > .pt > .aki-card", "margin-top");
  assert.ok(px(".bd article.ask.ask > .pt:has(> .aki-card) + .pt:has(> .aki-card)", "margin-top") + own >= 3 * inside, "on a card, under the last one's buttons");
});

test("on a narrow card the model and how many at once fill the fields' width, one line or two, words on the fields' edge", () => {
  const of = (sel, prop) => rules.filter(([sels]) => sels.includes(sel)).flatMap(([, b]) => decl(b, prop));
  assert.deepEqual([of(".aki-card .aki-ctl > .aki-f", "flex"), of(".aki-card .aki-f-model > .u-btn.u-mp-chip", "width"), of(".aki-card .aki-f-n > .nst", "display")], [["1 1 auto"], ["100%"], ["flex"]]);
  assert.equal(of(".aki-card .aki-f-model > .u-btn.u-mp-chip", "padding-inline")[0].split(" ")[0], of(".aki-in", "padding")[0].split(" ")[1]);
  assert.deepEqual(of(".aki-card .aki-area", "min-height"), ["0"], "its words set its height, with even room over and under");
});

test("what a field would be is one tone, what it was the other", () => {
  assert.deepEqual(rules.filter(([sels]) => sels.includes(".aki-facts dd:not([data-lines]):has(> .aki-was) > .aki-m .aki-m-q")).flatMap(([, b]) => decl(b, "color")), ["inherit"]);
});

test("a chip keeps no room for a harness it does not have: the mark is drawn only where there is one", () => {
  const picker = readFileSync(resolve(SRC, "kit/ModelPicker.tsx"), "utf8");
  assert.match(picker, /<Show when=\{value\(\)\.model && \(markIdOf\(chipHarness\(\)\) \|\| chipIcon\(\)\)\}>\s*<HarnessMark harness=\{chipHarness\(\)\} icon=\{chipIcon\(\)\} \/>/);
  assert.doesNotMatch(sheet, /u-mp-mk/, "no rule here hides an empty one");
});

test("a model chip's words start where its button's do: 12 in, said again for the phone over the kit's own 14", () => {
  const says = rules.filter(([sels]) => sels.includes(".aki-model-c > .u-btn.u-mp-chip")).flatMap(([, body]) => decl(body, "padding-inline"));
  assert.deepEqual(says, ["12px 8px", "12px 8px"]);
});

test("an empty comment is one line under a finger: 44px tall, its words and its placeholder in the interface's type", () => {
  const fixes = readFileSync(resolve(SRC, "design/asks-fixes.css"), "utf8");
  assert.match(fixes, /@media \(pointer:coarse\)\{\.anote>textarea\{min-height:44px;padding-block:12px\}\}/);
  assert.match(fixes, /\n\.anote>textarea\{[^}]*font:var\(--u-t-ui\);/);
  assert.doesNotMatch(fixes, /\.anote>textarea(?:::placeholder)?\{[^}]*font-size/);
  // On the phone's card it fits only with its buttons side by side, their 44px targets kept.
  assert.match(fixes, /\n\.phn \.anote\{gap:0;padding-inline:12px 4px\}\n/);
});
