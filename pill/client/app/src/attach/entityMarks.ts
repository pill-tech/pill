// After the words are painted (`md/Words.tsx`): what they name becomes a chip
// with its icon and live title that opens it. A link of the hub's
// (`pill-ref://kind/id`), a lone id in single backticks, and a bare id in the
// words; never anything in a fenced block (`<pre>`), an existing link or chip.
// An id that does not resolve (unknown, or not the member's) stays as written.
// A person (`pill-ref://person/mem_…`, or `member`) is a chip of its own kind
// (UNIFIED_SPEC 7.9, slice Wiki 3): the link's words are the name, and the
// member reading's own chip opens their place (Settings, under their name).
// While the words still stream, only the finished blocks are touched: the
// renderer patches its live tail by text and would undo (and fade in again)
// anything changed there. The tail is marked once the words are done.

import { entityIcon, entityOf, openEntity, remoteOf, resolveIds } from "./entities";
import { codeSpans, findIds, isEntityId, kindOfId, within } from "./entityIds";
import { chipLabel, chipState } from "./entityMeta";
import type { ChipState } from "./entityMeta";
import { status, the } from "../sync";
import { KIND_WORDS } from "../thread/composerModel";
import { go } from "../route";
import { turns } from "../turns";

const SVG = "http://www.w3.org/2000/svg";

/** Where marking never reaches: code blocks, links, chips, buttons, fields. */
const SKIP = "pre, code, a, button, [data-entity], input, textarea, [contenteditable]";

function icon(name: string): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("class", "ic s");
  svg.setAttribute("aria-hidden", "true");
  const turn = turns(name);
  if (turn !== undefined) svg.setAttribute("data-turns", turn);
  const use = document.createElementNS(SVG, "use");
  use.setAttribute("href", `#${name}`);
  svg.append(use);
  return svg;
}

/** The ring of something running now (`.run.mv`), as the sidebar draws it. */
function ring(): HTMLElement {
  const r = document.createElement("span");
  r.className = "run mv";
  r.setAttribute("aria-hidden", "true");
  r.append(document.createElement("i"));
  return r;
}

/**
 * The state a chip shows now: a task's status, a running thread's ring. From the row on the device (watched by the
 * words that hold the chip, so it is live), else from what the hub said.
 */
export function stateOfChip(kind: string, id: string): ChipState | null {
  if (kind !== "item" && kind !== "task" && kind !== "thread") return null;
  let row: Record<string, unknown> | null | undefined;
  try {
    row = the().row(kind === "task" ? "item" : kind, id);
  } catch {
    row = undefined;
  }
  let me: string | null = null;
  try {
    me = status()?.member ?? null;
  } catch {
    me = null;
  }
  return chipState(kind, row, row ? null : remoteOf(id), me);
}

/** A chip's insides: its state's mark (or its kind's icon), its title, and a task's status after it. */
function fill(el: HTMLElement, kind: string, title: string, state: ChipState | null = stateOfChip(kind, el.dataset.entity ?? "")): void {
  const t = document.createElement("span");
  t.className = "echt";
  t.textContent = title;
  const lead = state && state.look.icon === null ? ring() : icon(state?.look.icon ?? entityIcon(kind));
  const parts: Node[] = [lead, t];
  if (state?.labelled) {
    const l = document.createElement("span");
    l.className = "echs";
    l.textContent = state.look.label;
    parts.push(l);
  }
  el.replaceChildren(...parts);
  // The hover card (`EntityHover`) says more than a tooltip would: the browser's own is never drawn over it.
  el.removeAttribute("title");
  if (state) el.dataset.state = state.key;
  else delete el.dataset.state;
  el.setAttribute("aria-label", chipLabel(title, (KIND_WORDS[kind] ?? "reference").toLowerCase(), state && (state.labelled || state.key === "running") ? state.look.label : null));
}

/** Draws a chip again when its state changed (a task moved, a thread started or stopped running). */
export function refreshChip(el: HTMLElement): void {
  const kind = el.dataset.kind;
  const id = el.dataset.entity;
  if (!kind || !id) return;
  const state = stateOfChip(kind, id);
  if ((state?.key ?? "") === (el.dataset.state ?? "")) return;
  const title = el.querySelector(".echt")?.textContent || entityOf(id)?.title || KIND_WORDS[kind] || "Reference";
  fill(el, kind, title, state);
}

function chip(kind: string, id: string, title: string): HTMLButtonElement {
  const b = document.createElement("button");
  b.type = "button";
  b.className = "ech";
  b.dataset.kind = kind;
  b.dataset.entity = id;
  fill(b, kind, title);
  return b;
}

/** The in-app form a link of the hub's is drawn with: the renderer keeps no address of an unknown scheme. */
export const REF_HASH = "#pill-ref:";

const REF_LINK = /\]\(pill-ref:\/\/([a-z_]+)\/([a-z]+_[0-7][0-9A-HJKMNP-TV-Z]{25})\/?\)/g;

/** Words with each `](pill-ref://kind/id)` link, outside code, in the in-app form (`](#pill-ref:kind/id)`). */
export function hashRefLinks(text: string): string {
  if (!text.includes("](pill-ref://")) return text;
  const code = codeSpans(text);
  return text.replace(REF_LINK, (all, kind: string, id: string, at: number) => (within(code, at) ? all : `](${REF_HASH}${kind}/${id})`));
}

/** A link of the hub's: `pill-ref://<kind>/<id>`, or its in-app form. A person's (`person` or `member`, a `mem_` id) is
 * kind `person`. */
export function refOfHref(href: string): { kind: string; id: string } | null {
  const m = /^(?:pill-ref:\/\/|#pill-ref:)([a-z_]+)\/([a-z]+_[0-7][0-9A-HJKMNP-TV-Z]{25})\/?$/.exec(href);
  if (!m) return null;
  if (PERSON_KINDS.has(m[1]!)) return m[2]!.startsWith("mem_") ? { kind: "person", id: m[2]! } : null;
  return kindOfId(m[2]!) === m[1] ? { kind: m[1]!, id: m[2]! } : null;
}

/** The words a link of the hub's may name a person by. */
const PERSON_KINDS = new Set(["person", "member"]);

/** What a person's chip is read as: "Person: <name>" (UNIFIED_SPEC 7.9). */
export const personLabel = (name: string): string => `Person: ${name}`;

/** The member reading, by id; none before the app knows. */
function meNow(): string | null {
  try {
    return status()?.member ?? null;
  } catch {
    return null;
  }
}

/** A person's name: the link's own words, else the member's row on the device (only the reader's is there). */
function personName(id: string, words: string): string {
  if (words) return words;
  try {
    const row = the().row("member", id) as Record<string, unknown> | null | undefined;
    const name = typeof row?.name === "string" ? row.name.trim() : "";
    if (name) return name;
  } catch {
    // No sync yet: the words stand.
  }
  return "Person";
}

/**
 * A person's chip: the person icon and the name, cut with an ellipsis. It is `data-person`, never `data-entity`: a
 * person is no entity the hub resolves, so no hover card asks for one. The member reading opens their own place (a
 * button); another member has no screen in the app yet, so their chip is the name alone, not a control.
 */
export function personChip(id: string, name: string, me: string | null = meNow()): HTMLElement {
  const mine = !!me && me === id;
  const el = document.createElement(mine ? "button" : "span");
  if (mine) el.setAttribute("type", "button");
  el.className = "ech";
  el.dataset.kind = "person";
  el.dataset.person = id;
  const t = document.createElement("span");
  t.className = "echt";
  t.textContent = name;
  el.replaceChildren(icon("i-user"), t);
  if (mine) el.setAttribute("aria-label", personLabel(name));
  else {
    // Not a control: its name is read from its words, the kind said first.
    const said = document.createElement("span");
    said.className = "u-sr";
    said.textContent = "Person: ";
    el.prepend(said);
  }
  return el;
}

/** Opens what a person's chip names: the member reading's own place. */
export function openPerson(id: string): void {
  if (id && id === meNow()) go({ project: null, screen: { kind: "settings" } });
}

/**
 * Marks what `root`'s words name. Ids not yet known are resolved in one batch and marked once they are; `again`
 * runs then (the words may have been painted anew meanwhile).
 */
/**
 * Whether a node is in the renderer's finished part: always, once the words are done; while they stream (`data-streaming`
 * on the root), only before its `<!--markdown-->` checkpoint, the live tail after it being the renderer's alone.
 */
export function settledIn(root: HTMLElement): (n: Node) => boolean {
  if (!root.hasAttribute("data-streaming")) return () => true;
  let mark: Node | null = null;
  for (let n = root.firstChild; n; n = n.nextSibling) {
    if (n.nodeType === Node.COMMENT_NODE && (n as Comment).data === "markdown") {
      mark = n;
      break;
    }
  }
  if (!mark) return () => false;
  const checkpoint = mark;
  return (n) => !!(checkpoint.compareDocumentPosition(n) & Node.DOCUMENT_POSITION_PRECEDING);
}

/** What an id looks like anywhere in words, its prefix aside: words with none name nothing by id. */
const ID_HINT = /_[0-9A-HJKMNP-TV-Z]{26}/;
/** A link of the hub's not made a chip yet, or a chip already drawn. */
const MARKED = 'a[href^="pill-ref://"], a[href^="#pill-ref:"], button.ech[data-entity]';

export function markEntities(root: HTMLElement, again: () => void = () => markEntities(root, () => {})): void {
  // Words with no link of the hub's, no chip and nothing shaped like an id (most of a reply, every piece of it as it
  // streams in) have nothing to mark: one read of their text, not a walk through every text in them.
  if (!root.querySelector(MARKED) && !ID_HINT.test(root.textContent ?? "")) return;
  const unknown = new Set<string>();
  const settled = settledIn(root);
  // A link of the hub's: always the member's (the hub wrote it for them), its words kept until its live title comes.
  for (const a of root.querySelectorAll<HTMLAnchorElement>('a[href^="pill-ref://"], a[href^="#pill-ref:"]')) {
    if (!settled(a)) continue;
    const ref = refOfHref(a.getAttribute("href") ?? "");
    if (!ref) continue;
    if (ref.kind === "person") {
      a.replaceWith(personChip(ref.id, personName(ref.id, a.textContent?.trim() ?? "")));
      continue;
    }
    const known = entityOf(ref.id);
    if (known === undefined) unknown.add(ref.id);
    if (!a.dataset.entity) {
      a.dataset.entity = ref.id;
      a.dataset.kind = ref.kind;
      a.classList.add("ech");
      a.setAttribute("role", "button");
      fill(a, ref.kind, known?.title || a.textContent?.trim() || KIND_WORDS[ref.kind] || "Reference");
    } else if (known?.title) {
      const t = a.querySelector(".echt");
      if (t && t.textContent !== known.title) fill(a, ref.kind, known.title);
      else refreshChip(a);
    }
  }
  // Chips already drawn: their titles and states follow what is known now.
  for (const b of root.querySelectorAll<HTMLButtonElement>("button.ech[data-entity]")) {
    const known = entityOf(b.dataset.entity!);
    const t = b.querySelector(".echt");
    if (known?.title && t && t.textContent !== known.title) fill(b, b.dataset.kind!, known.title);
    else refreshChip(b);
  }
  // A lone id in single backticks.
  for (const c of root.querySelectorAll<HTMLElement>("code:not(pre code):not([data-file]):not([data-entity])")) {
    if (!settled(c)) continue;
    if (c.closest("a, button, [data-entity]")) continue;
    const id = (c.textContent ?? "").trim();
    if (!isEntityId(id)) continue;
    const known = entityOf(id);
    if (known === undefined) unknown.add(id);
    if (known) c.replaceWith(chip(known.kind || kindOfId(id)!, id, known.title || KIND_WORDS[kindOfId(id)!] || id));
  }
  // Bare ids in the words.
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
    // The words first, then where they are: a text with no id in it is passed over without a look up the page.
    acceptNode: (n) => (!ID_HINT.test(n.nodeValue ?? "") || (n.parentElement?.closest(SKIP) && root.contains(n.parentElement.closest(SKIP))) ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT),
  });
  const texts: Text[] = [];
  for (let n = walker.nextNode(); n; n = walker.nextNode()) if (settled(n)) texts.push(n as Text);
  for (const node of texts) {
    const words = node.nodeValue ?? "";
    const hits = findIds(words, { skipCode: false });
    let at = 0;
    const parts: Array<string | HTMLElement> = [];
    for (const h of hits) {
      const known = entityOf(h.id);
      if (known === undefined) unknown.add(h.id);
      if (!known) continue;
      if (h.start > at) parts.push(words.slice(at, h.start));
      parts.push(chip(known.kind || h.kind, h.id, known.title || KIND_WORDS[h.kind] || h.id));
      at = h.end;
    }
    if (!parts.length) continue;
    if (at < words.length) parts.push(words.slice(at));
    node.replaceWith(...parts);
  }
  if (unknown.size) {
    void resolveIds([...unknown]).then((got) => {
      if (got.size && root.isConnected) again();
    });
  }
}

// A press on a chip in any painted words opens what it names; a link of the hub's is never followed as an address.
if (typeof document !== "undefined") {
  document.addEventListener("click", (e) => {
    const person = (e.target as Element | null)?.closest?.<HTMLElement>("[data-markdown='root'] button[data-person]");
    if (person) {
      e.preventDefault();
      openPerson(person.dataset.person!);
      return;
    }
    const el = (e.target as Element | null)?.closest?.<HTMLElement>("[data-markdown='root'] [data-entity]");
    if (!el) {
      // A link not yet made a chip is never followed: its in-app form is no place in the app.
      const a = (e.target as Element | null)?.closest?.<HTMLAnchorElement>(`a[href^="${REF_HASH}"]`);
      const ref = a ? refOfHref(a.getAttribute("href") ?? "") : null;
      if (a) e.preventDefault();
      // A person is never an entity to resolve or a thread to open: only the reader's own place opens.
      if (ref?.kind === "person") return openPerson(ref.id);
      if (ref) void openEntity(ref.kind, ref.id);
      return;
    }
    e.preventDefault();
    void openEntity(el.dataset.kind ?? kindOfId(el.dataset.entity!) ?? "thread", el.dataset.entity!);
  });
  document.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" && e.key !== " ") return;
    const el = (e.target as Element | null)?.closest?.<HTMLElement>("[data-markdown='root'] a[data-entity]");
    if (!el) return;
    e.preventDefault();
    void openEntity(el.dataset.kind ?? "thread", el.dataset.entity!);
  });
}
