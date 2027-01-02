// The prefilled, unsent briefs a View opens (Sidebar Pages S4): New view, Edit with agent (with what the member picked in
// it) and Fix with agent (after a crash or a View that never said it was ready). Each opens a new discussion (a thread
// at Home) whose composer carries the brief as `Not sent`: the member says what they want, picks the model and presses
// Start. Nothing is ever sent for them. The instruction is drawn for the member (`BriefHeader`), so it is in plain
// words (Sidebar Pages S6): no tool, id or kit. It is what an agent is sent, as the kind, the subject and the facts are, so
// all of them are in English whatever the app speaks (`inEnglish.ts`); the title and the question are the app's own. What an agent needs and a person never reads (the tool to publish with,
// the guide and kit, the View's id, a structural locator for the picked element) travels in `context`, never drawn.
//
// Security invariant: `context` is sent after `CONTEXT_MARK`, unseen by the member before Start and stripped from the
// drawn transcript, so it carries no View-authored text at all. A View's own words (the picked element's markup, quote
// and route, its thrown and console errors) never go into it: the agent reads the View's source with
// `sidebar_page_read` and what it reported with `sidebar_page_diagnostics`, where it is plainly the View's. The picked
// selector is rebuilt from a closed allow-list (`safeStructuralSelector`: known tags and `:nth-*` indexes only, no
// `#id`, no custom tag, never a verbatim byte), the slug and version are checked, and every other line is the app's.
// The one picked text that travels is `pickedWords`, cleaned and short, in the drawn facts the member sees.

import type { Brief } from "../route";
import type { Fault, Picked, PageError } from "../sidebar-pages/types";
import { endedSilent } from "../shell/frameGuard";
import { titleOf, type ViewRow } from "./model";
import "../i18n/catalogs/en/views";
import { t } from "../i18n/t";
import { inEnglish } from "../deliverables/inEnglish";
import { kit3Offered } from "./kit3Offered";

const READ_GUIDE = "Read `sidebar_page_guide` first";
const KIT_2 = `${READ_GUIDE} and keep to the kit (\`kit: 2\`).`;
/** What an agent is told of the guide for a new View: made with the newest kit the hub offers. */
const guideForNew = () => (kit3Offered() ? `${READ_GUIDE} and keep to the kit (\`kit: 3\`). Start from its Compose section and its skeleton.` : KIT_2);
/** And for an edit or a fix. A View made with kit 3 opens in no older app, so neither is told `kit: 3`, nor moves one to it by accident. */
const guideForKept = () => (kit3Offered() ? `${READ_GUIDE} and follow it. Keep the kit it was made with unless what I ask for needs kit 3.` : KIT_2);
const ASK = "If what I want is unclear, ask me before you publish.";

/** A sidebar's name in a brief's facts and words: its project's, or Home. */
const sidebarName = (projectName: string | null) => projectName?.trim() || "Home";

/** A shape a new View may start from: its name, its icon (the kit's), what it holds, and what the member is asked. */
export type StarterId = "workbench" | "tracker" | "dashboard" | "board" | "calendar" | "table" | "timeline";
export interface Starter {
  id: StarterId;
  title: string;
  icon: string;
  holds: string;
  prompt: string;
}

/** Drawn with kit 3, so offered only where the hub offers it. */
const WORKBENCH: Starter = { id: "workbench", get title() { return t("views.start.workbench"); }, icon: "layers", get holds() { return t("views.start.workbenchHolds"); }, get prompt() { return t("views.start.workbenchAsk"); } };

/** The shapes any hub's New view offers. Each only words the brief: the member still says what goes in it, and presses Start. */
export const STARTERS: readonly Starter[] = [
  { id: "tracker", get title() { return t("views.start.tracker"); }, icon: "check-square", get holds() { return t("views.start.trackerHolds"); }, get prompt() { return t("views.start.trackerAsk"); } },
  { id: "dashboard", get title() { return t("views.start.dashboard"); }, icon: "bar-chart", get holds() { return t("views.start.dashboardHolds"); }, get prompt() { return t("views.start.dashboardAsk"); } },
  { id: "board", get title() { return t("views.start.board"); }, icon: "kanban", get holds() { return t("views.start.boardHolds"); }, get prompt() { return t("views.start.boardAsk"); } },
  { id: "calendar", get title() { return t("views.start.calendar"); }, icon: "calendar", get holds() { return t("views.start.calendarHolds"); }, get prompt() { return t("views.start.calendarAsk"); } },
  { id: "table", get title() { return t("views.start.table"); }, icon: "table", get holds() { return t("views.start.tableHolds"); }, get prompt() { return t("views.start.tableAsk"); } },
  { id: "timeline", get title() { return t("views.start.timeline"); }, icon: "activity", get holds() { return t("views.start.timelineHolds"); }, get prompt() { return t("views.start.timelineAsk"); } },
];

/** The shapes New view offers here. Where the hub offers kit 3 the workbench leads and the timeline goes (it is a table by
 *  date): six either way, so none stands alone in the grid. */
export const startersOffered = (): readonly Starter[] => (kit3Offered() ? [WORKBENCH, ...STARTERS.filter((x) => x.id !== "timeline")] : STARTERS);

export function newViewBrief(project: string | null, projectName: string | null, starter?: Starter | null): Brief {
  // The shape as the agent reads it: its name and what it holds, in English.
  const shape = starter ? { name: inEnglish(`views.start.${starter.id}`), holds: inEnglish(`views.start.${starter.id}Holds`) } : null;
  return {
    project,
    kind: "New view",
    title: starter ? t("views.brief.newOf", { what: starter.title.toLowerCase() }) : t("views.brief.newOne"),
    facts: [["Sidebar", sidebarName(projectName)], ...(shape ? ([["Start from", shape.name], ["Holds", shape.holds]] as Array<[string, string]>) : [])],
    instruction: `Make a new View for the ${sidebarName(projectName)} sidebar from what I describe${shape ? `, as a ${shape.name.toLowerCase()}` : ""}, and publish it. ${ASK}`,
    prompt: starter?.prompt ?? t("views.brief.newAsk"),
    context: [`Publish it with \`sidebar_page_upsert\`${project ? ` on this project's sidebar (\`${project}\`)` : " (`home: true`)"}.`, guideForNew()].join("\n"),
    contextNote: null,
  };
}

/** Control characters (`Cc`: C0, DEL, C1), each read as a space. */
const CONTROL = /\p{Cc}/gu;
/**
 * Characters a reader never sees: every format character (`Cf`: soft hyphen, zero-width, bidi marks and overrides, the
 * Arabic letter mark, Unicode Tags `U+E0000..E007F`), every default-ignorable one (variation selectors, Hangul fillers,
 * the combining grapheme joiner) and any lone surrogate (`Cs`).
 */
const INVISIBLE = /[\p{Cf}\p{Default_Ignorable_Code_Point}\p{Cs}]/gu;

/** A picked element's words, short, for the brief's facts: no control or invisible character, at most 80. */
export function pickedWords(p: Picked | null | undefined): string {
  const raw = typeof p?.quote === "string" ? p.quote : "";
  const q = Array.from(raw.replace(CONTROL, " ").replace(INVISIBLE, "").replace(/\s+/g, " ").trim());
  if (!q.length) return "";
  return q.length > 80 ? `${q.slice(0, 79).join("").trimEnd()}…` : q.join("");
}

/** Any of these anywhere refuses a picked selector: controls, invisibles (as `INVISIBLE`), quotes, escapes, brackets. */
const SELECTOR_REFUSED = /[\p{Cc}\p{Cf}\p{Default_Ignorable_Code_Point}\p{Cs}`'"\\[\]{}]/u;
/** One structural step: a tag and, at most, its `:nth-of-type(n)` or `:nth-child(n)` index. */
const SELECTOR_STEP = /^([a-z][a-z0-9-]*)(?::nth-(of-type|child)\(([1-9]\d{0,4})\))?$/i;
const SELECTOR_MAX_STEPS = 12;
const SELECTOR_MAX_LENGTH = 160;

/** The tags a picked locator may name: standard HTML5 and SVG structure, and the kit's icon. Never a custom tag. */
const SAFE_TAGS: ReadonlySet<string> = new Set([
  // HTML5
  "a", "abbr", "address", "article", "aside", "audio", "b", "bdi", "blockquote", "body", "br", "button", "canvas",
  "caption", "cite", "code", "col", "colgroup", "data", "dd", "del", "details", "dfn", "dialog", "div", "dl", "dt", "em",
  "fieldset", "figcaption", "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hgroup", "hr",
  "i", "img", "input", "ins", "kbd", "label", "legend", "li", "main", "mark", "menu", "meter", "nav", "ol", "optgroup",
  "option", "output", "p", "picture", "pre", "progress", "q", "s", "samp", "search", "section", "select", "small",
  "source", "span", "strong", "sub", "summary", "sup", "table", "tbody", "td", "textarea", "tfoot", "th", "thead", "time",
  "tr", "track", "u", "ul", "var", "video", "wbr",
  // SVG (as `tagName.toLowerCase()` gives them)
  "svg", "g", "defs", "symbol", "use", "path", "circle", "ellipse", "line", "polyline", "polygon", "rect", "text", "tspan",
  "textpath", "image", "marker", "mask", "pattern", "clippath", "lineargradient", "radialgradient", "stop",
  "foreignobject",
  // The kit's own
  "pill-icon",
]);

/**
 * A picked element's selector rebuilt from a closed allow-list, or `""`: never a verbatim byte of what the View's frame
 * sent. Refused outright: anything but a string, empty, or holding a control, invisible, quote, backtick, backslash,
 * bracket or brace. Steps are parted by plain spaces alone (all the frame writes): any other space is part of a step,
 * so it refuses the selector, or goes with a dropped `#id`. A leading `#id` step (the one place the frame writes one)
 * is dropped with its combinator; a `#` any later, or any step but a known tag with at most an `:nth-of-type` or
 * `:nth-child` index, refuses it all. The last 12 steps are kept, then whole steps are trimmed from the left until it
 * is at most 160 characters.
 */
export function safeStructuralSelector(raw: unknown): string {
  if (typeof raw !== "string" || SELECTOR_REFUSED.test(raw)) return "";
  const parts = raw.replace(/^ +| +$/g, "").split(/( *> *| +)/);
  let steps = parts.filter((_, i) => i % 2 === 0);
  let joins = parts.filter((_, i) => i % 2 === 1).map((c) => (c.includes(">") ? " > " : " "));
  if (steps[0]?.startsWith("#")) {
    steps = steps.slice(1);
    joins = joins.slice(1);
  }
  const rebuilt: string[] = [];
  for (const step of steps) {
    const [, rawTag, nth, n] = SELECTOR_STEP.exec(step) ?? [];
    const tag = rawTag?.toLowerCase();
    if (!tag || !SAFE_TAGS.has(tag)) return "";
    rebuilt.push(nth ? `${tag}:nth-${nth.toLowerCase()}(${Number(n)})` : tag);
  }
  let from = Math.max(0, rebuilt.length - SELECTOR_MAX_STEPS);
  const join = (at: number) => rebuilt.slice(at).map((s, i) => (i ? (joins[at + i - 1] ?? " ") : "") + s).join("");
  while (from < rebuilt.length && join(from).length > SELECTOR_MAX_LENGTH) from++;
  return from < rebuilt.length ? join(from) : "";
}

/** A View's slug as the app keeps it (`[a-z0-9-]`, at most 64), else `view`. */
const safeSlug = (slug: unknown) => (typeof slug === "string" && /^[a-z0-9-]{1,64}$/.test(slug) ? slug : "view");
/** A View's version as the hub keeps it (a safe, non-negative whole number), else 0. */
const safeVersion = (version: unknown) => (typeof version === "number" && Number.isSafeInteger(version) && version >= 0 ? version : 0);

export function editViewBrief(v: ViewRow, projectName: string | null, picked: Picked | null): Brief {
  const title = titleOf(v, inEnglish);
  const ver = safeVersion(v.version);
  const sel = picked ? safeStructuralSelector(picked.selector) : "";
  const context = [
    `View: ${v.id} (version ${ver}, slug \`${safeSlug(v.slug)}\`).`,
    sel ? `Picked element locator: \`${sel}\`.` : "",
    `Read it with \`sidebar_page_read\` (\`page\`: ${v.id}, \`html\`: true), then publish the new version over it with \`sidebar_page_upsert\` (\`page\`: ${v.id}).`,
    guideForKept(),
  ]
    .filter(Boolean)
    .join("\n");
  return {
    project: v.project,
    kind: "Edit view",
    subject: title,
    title: t("views.brief.changeTitle", { title: titleOf(v) }),
    facts: [
      ["Sidebar", sidebarName(projectName)],
      ["Version", `v${ver}`],
      ...(picked ? ([["Picked", pickedWords(picked) || "An element with no words"]] as Array<[string, string]>) : []),
    ],
    instruction: `Change the View “${title}” as I describe, then publish the new version over it. ${ASK}`,
    prompt: picked ? t("views.brief.whatShouldChangeAboutWhatYou") : t("views.brief.changeAsk", { title: titleOf(v) }),
    context,
    contextNote: null,
  };
}

/** `silent`: it stopped answering, with no error told: it hung, or went somewhere, and which is not known. */
export type FaultKind = "timeout" | "crash" | "navigation" | "silent";

const FAULT_KINDS: ReadonlySet<string> = new Set<string>(["timeout", "crash", "navigation", "silent"] satisfies FaultKind[]);

/**
 * What an agent is told a View's fault was. One ended for no answer alone (`endedSilent`: it stopped answering, or its
 * second load was never vouched for) is never told as one that tried to leave, nor as one that threw.
 */
export const faultKind = (f: Fault | null): FaultKind => (f?.kind === "timeout" ? "timeout" : f?.kind === "navigation" ? (endedSilent(f.detail) ? "silent" : "navigation") : "crash");

/**
 * `errors` is counted, never quoted: what a View threw or logged is its own text, read by the agent through
 * `sidebar_page_diagnostics` (where `ViewScreen` reports it in full), never carried unseen in `context`.
 */
export function fixViewBrief(v: ViewRow, projectName: string | null, kind: FaultKind, errors: readonly PageError[]): Brief {
  const title = titleOf(v, inEnglish);
  const ver = safeVersion(v.version);
  const safeKind: FaultKind = typeof kind === "string" && FAULT_KINDS.has(kind) ? kind : "crash";
  const errCount = Array.isArray(errors) ? errors.length : 0;
  // Nothing is claimed of a silent one: what was seen is in the diagnostics the context names.
  const what = safeKind === "timeout" ? "It did not finish loading" : safeKind === "navigation" ? "It tried to leave its frame" : safeKind === "crash" ? "It stopped with an error" : null;
  const context = [
    `View: ${v.id} (version ${ver}, slug \`${safeSlug(v.slug)}\`).`,
    `Fault: ${safeKind}${errCount ? ` (${errCount} ${errCount === 1 ? "error" : "errors"} reported)` : ""}.`,
    `Read what it reported with \`sidebar_page_diagnostics\` (\`page\`: ${v.id}), then read its source with \`sidebar_page_read\` (\`page\`: ${v.id}, \`html\`: true) and publish the fixed version with \`sidebar_page_upsert\` (\`page\`: ${v.id}).`,
    guideForKept(),
  ].join("\n");
  return {
    project: v.project,
    kind: "Fix view",
    subject: title,
    title: t("views.brief.fixTitle", { title: titleOf(v) }),
    facts: [
      ["Sidebar", sidebarName(projectName)],
      ["Version", `v${ver}`],
      ...(what ? ([["What happened", what]] as Array<[string, string]>) : []),
    ],
    instruction: `The View “${title}” failed where it ran. Find the cause and publish a fixed version.`,
    prompt: t("views.brief.anythingToAddAboutWhatYou"),
    context,
    contextNote: null,
  };
}
