// A Word file's tracked changes and margin comments as the document editor shows and edits them, with no page: the
// changes as cards (one for each stretch a person typed or struck, however many revisions Word cut it into), where each
// stands in the words drawn, who made it and in what colour, the comments as threads, and how an edit is written while
// changes are being tracked. Offsets come from the engine in code points of a paragraph's current text (deleted words
// are no part of it) and are turned to the UTF-16 the page counts in.

import { cellParas, holdsSymbol, paragraphHeld, trackedRuns, unxml, utf16Offset, wordAt, type DrawnRun, type EngineChange, type EngineDocBlock, type LinkedPiece, type StruckRuns } from "./docModel";
import { codePointOffset, heldWords, placeBeside, placesOf, reachesInto, respan, spansText, tellingApart, textDiff, type CellSpan, type CellWrite, type HeldWords } from "./officeOps";
import type { DocBlock, DocComment, DocTable, OfficePatch, RevisionKind, TrackedChanges, TrackedRevision } from "./officeTypes";
import "../../i18n/catalogs/en/deliverables";
import { localeNow } from "../../i18n/current";
import { timeWords } from "../../i18n/timeWords";
import { t } from "../../i18n/t";

export type MarkupView = "all" | "simple" | "clean";
export type ChangeGroup = "insert" | "delete" | "move" | "format" | "table";

// ------------------------------------------------------------------------------------------------- words

export const REDLINE_WORDS = {
  get track() { return t("deliverables.redline.track"); },
  get trackTip() { return t("deliverables.redline.trackChanges"); },
  get review() { return t("deliverables.bar.review"); },
  get comment() { return t("deliverables.diff.comment"); },
  get close() { return t("deliverables.redline.closeReview"); },
  get changes() { return t("deliverables.pr.changes"); },
  get comments() { return t("deliverables.feature.comments"); },
  get wordComments() { return t("deliverables.redline.wordComments"); },
  get markup() { return t("deliverables.redline.markup"); },
  get all() { return t("deliverables.redline.all"); },
  get simple() { return t("deliverables.redline.simple"); },
  get clean() { return t("deliverables.redline.clean"); },
  get open() { return t("deliverables.note.isOpen"); },
  get accept() { return t("deliverables.accept"); },
  get reject() { return t("deliverables.reject"); },
  get acceptAll() { return t("deliverables.redline.acceptAll"); },
  get rejectAll() { return t("deliverables.redline.rejectAll"); },
  get resolve() { return t("deliverables.note.resolve"); },
  get reopen() { return t("deliverables.note.reopen"); },
  get resolved() { return t("deliverables.note.resolved"); },
  get reply() { return t("deliverables.note.reply"); },
  get remove() { return t("deliverables.ed.delete"); },
  get removeReply() { return t("deliverables.redline.deleteReply"); },
  get removeThread() { return t("deliverables.redline.deleteThread"); },
  get cancel() { return t("deliverables.cancel"); },
  get noChanges() { return t("deliverables.redline.noTrackedChanges"); },
  get noComments() { return t("deliverables.redline.noComments"); },
  get noOpenComments() { return t("deliverables.redline.noOpenComments"); },
  get unnamed() { return t("deliverables.redline.unknown"); },
  get previous() { return t("deliverables.compare.previousChange"); },
  get next() { return t("deliverables.compare.nextChange"); },
  get insideChange() { return t("deliverables.redline.settleFirst"); },
  get holdsMore() { return t("deliverables.redline.acceptFirst"); },
  get settleInWord() { return t("deliverables.redline.settleInWord"); },
  get cannotEdit() { return t("deliverables.refusal.unsupported"); },
  get changeGone() { return t("deliverables.redline.changeGone"); },
  get wordsMoved() { return t("deliverables.redline.wordsChanged"); },
} as const;

/** What a card's chip says of a change. */
export const GROUP_WORDS: Readonly<Record<ChangeGroup, string>> = { get insert() { return t("deliverables.ed.insert"); }, get delete() { return t("deliverables.ed.delete"); }, get move() { return t("deliverables.redline.move"); }, get format() { return t("deliverables.ed.format"); }, get table() { return t("deliverables.ed.table"); } };

const GROUP_OF: Readonly<Record<RevisionKind, ChangeGroup>> = {
  insertion: "insert",
  deletion: "delete",
  move_from: "move",
  move_to: "move",
  run_format_change: "format",
  paragraph_format_change: "format",
  table_format_change: "table",
  table_row_format_change: "table",
  table_cell_format_change: "table",
  section_format_change: "format",
  table_grid_change: "table",
  cell_insertion: "table",
  cell_deletion: "table",
  cell_merge: "table",
  paragraph_mark_insertion: "insert",
  paragraph_mark_deletion: "delete",
  paragraph_mark_move_to: "move",
  paragraph_mark_move_from: "move",
};

/** What a change with no words of its own is, in place of them. */
const WORDLESS: Readonly<Partial<Record<RevisionKind, string>>> = {
  get run_format_change() { return t("deliverables.redline.textFormatting"); },
  get paragraph_format_change() { return t("deliverables.redline.paragraphFormatting"); },
  get section_format_change() { return t("deliverables.redline.pageLayout"); },
  get table_format_change() { return t("deliverables.redline.tableFormatting"); },
  get table_row_format_change() { return t("deliverables.redline.rowFormatting"); },
  get table_cell_format_change() { return t("deliverables.redline.cellFormatting"); },
  get table_grid_change() { return t("deliverables.redline.columnWidths"); },
  get cell_insertion() { return t("deliverables.redline.cellAdded"); },
  get cell_deletion() { return t("deliverables.redline.cellRemoved"); },
  get cell_merge() { return t("deliverables.redline.cellsMerged"); },
  get paragraph_mark_insertion() { return t("deliverables.redline.paragraphBreakAdded"); },
  get paragraph_mark_deletion() { return t("deliverables.redline.paragraphBreakRemoved"); },
  get paragraph_mark_move_to() { return t("deliverables.redline.paragraphBreakMovedHere"); },
  get paragraph_mark_move_from() { return t("deliverables.redline.paragraphBreakMovedAway"); },
};

/** The part of the file a change outside the body is in, in a person's words. */
export function partWords(part: string | null | undefined): string | null {
  if (!part) return null;
  const name = part.slice(part.lastIndexOf("/") + 1).toLowerCase();
  if (name.startsWith("header")) return t("deliverables.redline.header");
  if (name.startsWith("footer")) return t("deliverables.redline.footer");
  if (name.startsWith("footnotes")) return t("deliverables.redline.footnote");
  if (name.startsWith("endnotes")) return t("deliverables.redline.endnote");
  return t("deliverables.redline.otherPart");
}

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/**
 * A revision's or a comment's day, short (`Dec 14`; with its year when that is not this one). Word writes the author's
 * own wall clock and marks it `Z`, so the day is the one written, never moved by where it is read.
 */
export function shortDate(iso: string | null | undefined, now = new Date()): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})T/.exec(iso ?? "");
  const month = m ? MONTHS[Number(m[2]) - 1] : undefined;
  if (!m || !month) return "";
  const thisYear = Number(m[1]) === now.getFullYear();
  const say = timeWords(localeNow());
  if (say) return say(thisYear ? "date" : "dateOfYear", { YYYY: m[1]!, M: Number(m[2]), D: Number(m[3]) });
  return `${month} ${Number(m[3])}${thisYear ? "" : `, ${m[1]}`}`;
}

// ------------------------------------------------------------------------------------------------- who

/** The colours an author may have (`css/redline.css` `--rl-ink` and the rest, by `data-author`). */
export const AUTHOR_COLOURS = 6;
export const authorName = (author: string | null | undefined): string => author?.trim() || REDLINE_WORDS.unnamed;

/**
 * Each author's colour: the one their name gives, or the next one free where another has it. The same for the same
 * people whatever order they come in, and mostly kept as one more joins.
 */
export function authorColours(names: Iterable<string>): Map<string, number> {
  const out = new Map<string, number>();
  const taken = new Set<number>();
  for (const name of [...new Set(names)].sort()) {
    let h = 0;
    for (const ch of name) h = (h * 31 + ch.codePointAt(0)!) >>> 0;
    let k = h % AUTHOR_COLOURS;
    if (taken.size < AUTHOR_COLOURS) while (taken.has(k)) k = (k + 1) % AUTHOR_COLOURS;
    taken.add(k);
    out.set(name, k);
  }
  return out;
}

/** Who writes a tracked edit or a comment here, and when. */
export interface Stamp {
  author: string;
  date: string;
}

/**
 * The member's name as Word takes an author (a line, at most 255 characters), else `You`; and the time as Word writes
 * it: the clock where it is written, marked `Z`. `shortDate` reads every date so, Word's own and these alike: an edit
 * made at two in the morning is that day's, wherever it is east or west of UTC.
 */
export function stampOf(name: string | null | undefined, now = new Date()): Stamp {
  const author = [...(name ?? "").replace(/[\s\p{Cc}\ufffe\uffff]+/gu, " ").trim()].slice(0, 255).join("").trim();
  const clock = new Date(now.getTime() - now.getTimezoneOffset() * 60_000);
  return { author: author || "You", date: clock.toISOString().replace(/\.\d{3}Z$/, "Z") };
}

/** A name's initials, as Word shows them beside a comment: the first letters of its first and last words. */
export function initialsOf(name: string): string {
  const words = name.split(/\s+/).filter((w) => /\p{L}/u.test(w));
  const first = (w: string | undefined) => /\p{L}/u.exec(w ?? "")?.[0]?.toUpperCase() ?? "";
  return first(words[0]) + (words.length > 1 ? first(words[words.length - 1]) : "");
}

// ------------------------------------------------------------------------------------------------- the changes

/** One change as the review lists it. */
export interface ChangeCard {
  /** The card's own, kept as other changes are settled: never the file's id alone (Word may repeat one), never shown. */
  key: string;
  /** The revisions it settles, by the file's own ids. */
  ids: string[];
  kind: RevisionKind;
  group: ChangeGroup;
  /** Who made it, as shown and asked for: two spellings that differ in the spaces round them are one name. */
  author: string;
  /** The same as the file writes it, to the space: what the engine goes by. Null where the file names nobody. */
  by: string | null;
  /**
   * What settling it settles, by author: its own revisions, and with them every other card's the file gives the same id,
   * which the engine cannot tell apart. `linked` counts those cards, this one among them.
   */
  settles: { ids: string[]; by: string | null }[];
  linked: number;
  date: string;
  /** The words put in, struck or moved; empty for one with none (`label` says what it is). */
  text: string;
  label: string;
  /** Header, Footer, Footnote…: outside the body, where it is only settled with the rest. */
  part: string | null;
  at: TrackedRevision["location"];
}

const len = (s: string): number => [...s].length;
const samePlace = (a: TrackedRevision["location"], b: TrackedRevision["location"]): boolean =>
  a.block_index === b.block_index && a.para_id === b.para_id && a.row === b.row && a.col === b.col && a.para_index === b.para_index && a.part === b.part;

const isMark = (k: RevisionKind): boolean => k.startsWith("paragraph_mark_");
/** The change of words a paragraph mark's own goes with. */
const MARK_OF: Readonly<Partial<Record<RevisionKind, RevisionKind>>> = {
  paragraph_mark_insertion: "insertion",
  paragraph_mark_deletion: "deletion",
  paragraph_mark_move_to: "move_to",
  paragraph_mark_move_from: "move_from",
};
/** An author as the engine takes one; a blank one names nobody. */
const rawAuthor = (author: string | null | undefined): string | null => (author?.trim() ? author : null);

/**
 * The changes, in the document's order, as cards. What one person typed in one go comes as many revisions (each pause
 * saves, and a run's formatting cuts one in two): those that touch and say the same of the same words are one card. A
 * paragraph put in or struck whole goes with its own mark as one card, as Word shows it; a mark beside words that are
 * only some of the paragraph's is a card of its own, or settling one word would join two paragraphs.
 */
export function changeCards(changes: TrackedChanges | null | undefined): ChangeCard[] {
  const found: ChangeCard[] = [];
  /** Where the last card's words end. */
  let end = 0;
  for (const r of changes?.revisions ?? []) {
    const by = rawAuthor(r.author);
    const wholeRow = !r.text && r.location.row !== undefined && r.location.col === undefined && (r.kind === "insertion" || r.kind === "deletion");
    const card: ChangeCard = {
      key: "",
      ids: r.id ? [r.id] : [],
      kind: r.kind,
      group: GROUP_OF[r.kind] ?? "format",
      author: authorName(r.author),
      by,
      settles: [],
      linked: 1,
      date: r.date ?? "",
      text: r.text,
      label: r.text ? "" : wholeRow ? (r.kind === "insertion" ? t("deliverables.redline.rowAdded") : t("deliverables.redline.rowRemoved")) : (WORDLESS[r.kind] ?? t("deliverables.redline.change")),
      part: partWords(r.location.part),
      at: r.location,
    };
    if (wholeRow) card.group = "table";
    const last = found[found.length - 1];
    const at = r.location.char_offset;
    if (last && r.text && last.text && last.kind === r.kind && at !== undefined && last.at.char_offset !== undefined && at === end && last.by === by && samePlace(last.at, r.location)) {
      last.ids.push(...card.ids);
      last.text += r.text;
      if (card.date > last.date) last.date = card.date;
    } else found.push(card);
    end = (at ?? 0) + (addsText(r.kind) ? len(r.text) : 0);
  }

  // A mark is listed ahead of its paragraph's words, and stands after them: `char_offset` is all the paragraph holds.
  const gone = new Set<ChangeCard>();
  found.forEach((mark, k) => {
    if (!isMark(mark.kind) || mark.at.char_offset === undefined) return;
    const worded: ChangeCard[] = [];
    for (let j = k + 1; j < found.length && samePlace(found[j]!.at, mark.at); j++) if (found[j]!.text) worded.push(found[j]!);
    const words = worded.length === 1 ? worded[0]! : null;
    const whole = words && words.at.char_offset === 0 && mark.at.char_offset === (addsText(words.kind) ? len(words.text) : 0);
    if (!whole || MARK_OF[mark.kind] !== words.kind || words.by !== mark.by) return;
    words.ids.unshift(...mark.ids);
    gone.add(mark);
  });
  const out = found.filter((c) => !gone.has(c));

  // The first revision's own id, told apart where the file repeats one: a card stays itself as others are settled.
  const seen = new Map<string, number>();
  for (const c of out) {
    const own = `${c.at.part ?? ""}:${c.ids[0] ?? ""}:${c.kind}`;
    const n = seen.get(own) ?? 0;
    seen.set(own, n + 1);
    c.key = n ? `${own}:${n}` : own;
  }

  // Cards the engine settles together: the same id by the same person; an id some change that names nobody has, all of it.
  const body = out.filter((c) => !c.part && c.ids.length);
  const bare = new Set(body.filter((c) => c.by === null).flatMap((c) => c.ids));
  const group = new Map<ChangeCard, ChangeCard[]>(body.map((c) => [c, [c]]));
  const holder = new Map<string, ChangeCard>();
  for (const c of body)
    for (const id of c.ids) {
      const name = bare.has(id) ? id : `${id}\u0000${c.by}`;
      const other = holder.get(name);
      if (!other) holder.set(name, c);
      else if (group.get(other) !== group.get(c)) {
        const all = [...group.get(other)!, ...group.get(c)!];
        for (const x of all) group.set(x, all);
      }
    }
  for (const [c, all] of group) {
    c.linked = all.length;
    const by = new Map<string | null, Set<string>>();
    for (const x of all) for (const id of x.ids) put(by, bare.has(id) ? null : x.by, () => new Set<string>()).add(id);
    c.settles = [...by].map(([name, ids]) => ({ ids: [...ids], by: name }));
  }
  return out;
}

/**
 * The card `was` in the document as it is now. Words put right in your own change are withdrawn and typed again, under
 * a new id: it is then the same person's change of the same kind, starting where it did, and none of those there
 * `before` the edit. Null where it is gone, or another beside it was rewritten in the same edit: which is which is not
 * guessed. No id says so by itself: the engine gives one let go of to the next change made.
 */
export function cardAgain(cards: readonly ChangeCard[], was: ChangeCard, before: readonly ChangeCard[]): ChangeCard | null {
  /** `c` as it stood: its key, its author and its words. */
  const stood = (c: ChangeCard) => cards.find((x) => x.key === c.key && x.by === c.by && x.text === c.text);
  const same = stood(was);
  if (same) return same;
  const from = was.at.char_offset;
  if (!was.text || from === undefined) return null;
  const here = (c: ChangeCard) =>
    c.kind === was.kind && c.by === was.by && !!c.text && c.part === was.part && c.at.row === was.at.row && c.at.col === was.at.col && c.at.para_index === was.at.para_index && (was.at.para_id && c.at.para_id ? c.at.para_id === was.at.para_id : c.at.block_index === was.at.block_index);
  if (before.some((c) => c.key !== was.key && here(c) && !stood(c))) return null;
  const known = new Set(before.map(stood));
  return cards.find((c) => !known.has(c) && here(c) && c.at.char_offset === from) ?? null;
}

/** Whether the words of a change of this kind are part of the document's text now. */
const addsText = (k: RevisionKind): boolean => k === "insertion" || k === "move_to";
const takesText = (k: RevisionKind): boolean => k === "deletion" || k === "move_from";

/** Whether the card's own change may be settled by itself: only the body's are named by id. */
export const settledAlone = (c: ChangeCard): boolean => !c.part && c.ids.length > 0;

/** Accepts or rejects one card, and those linked to it (`linked`). Its author narrows it: a file may give one id to two people's. */
export function settleCardOps(c: ChangeCard, accept: boolean): OfficePatch[] {
  if (!settledAlone(c)) return [];
  return c.settles.map(({ ids, by }) => ({ op: accept ? "docx_accept_revisions" : "docx_reject_revisions", revision_ids: ids, ...(by !== null ? { author: by } : {}) }));
}

/**
 * Accepts or rejects every change, or every one of `author`'s (null: all), however the file spells the name. Changes
 * that name nobody go by their ids: never one that would take a named person's with it.
 */
export function settleAllOps(cards: readonly ChangeCard[], author: string | null, accept: boolean): OfficePatch[] {
  const op = accept ? "docx_accept_revisions" : "docx_reject_revisions";
  if (author === null) return cards.length ? [{ op, all: true }] : [];
  const theirs = cards.filter((c) => c.author === author);
  const names = [...new Set(theirs.map((c) => c.by).filter((by): by is string => by !== null))];
  const named = new Set(cards.filter((c) => c.by !== null).flatMap((c) => (c.part ? [] : c.ids)));
  const ids = [...new Set(theirs.filter((c) => c.by === null && settledAlone(c)).flatMap((c) => c.ids))].filter((id) => !named.has(id));
  return [...names.map((by): OfficePatch => ({ op, author: by })), ...(ids.length ? [{ op, revision_ids: ids } as OfficePatch] : [])];
}

/** The authors of the cards and how many each has, by name. */
export function authorsOf(cards: readonly ChangeCard[]): { name: string; count: number }[] {
  const n = new Map<string, number>();
  for (const c of cards) n.set(c.author, (n.get(c.author) ?? 0) + 1);
  return [...n].map(([name, count]) => ({ name, count })).sort((a, b) => a.name.localeCompare(b.name));
}

const count = (n: number): string => n.toLocaleString("en-US");
/** The changes counted by what they are: `5 ins · 3 del · 2 authors`; past what the engine lists, how many are shown. */
export function summaryTokens(cards: readonly ChangeCard[], changes: TrackedChanges | null | undefined): string[] {
  if (changes?.revisions_truncated) {
    const total = changes.insertions_count + changes.deletions_count + changes.moves_count + changes.formatting_changes_count;
    return [t("deliverables.redline.shown", { n: count(changes.revisions?.length ?? 0) }), t("deliverables.redline.total", { n: count(total) })];
  }
  const of = (g: ChangeGroup) => cards.filter((c) => c.group === g).length;
  const authors = authorsOf(cards).length;
  return (
    [
      [of("insert"), "deliverables.redline.count.ins"],
      [of("delete"), "deliverables.redline.count.del"],
      [of("move"), "deliverables.redline.count.moved"],
      [of("format"), "deliverables.redline.count.format"],
      [of("table"), "deliverables.redline.count.table"],
      [authors, authors === 1 ? "deliverables.redline.count.authorOne" : "deliverables.redline.count.authorMany"],
    ] as const
  )
    .filter(([n]) => n > 0)
    .map(([n, key]) => t(key, { n: count(n) }));
}

/** The card after (or before) `key` in `cards`, round past the ends; the first (or last) from none. */
export function stepCard(cards: readonly ChangeCard[], key: string | null, dir: 1 | -1): ChangeCard | null {
  if (!cards.length) return null;
  const at = cards.findIndex((c) => c.key === key);
  if (at < 0) return cards[dir === 1 ? 0 : cards.length - 1]!;
  return cards[(at + dir + cards.length) % cards.length]!;
}

// ------------------------------------------------------------------------------------------------- the comments

export interface CommentThread {
  root: DocComment;
  replies: DocComment[];
}

/** The comments as threads, in the document's order: each root with its replies; one whose root is gone stands alone. */
export function commentThreads(comments: readonly DocComment[] | null | undefined): CommentThread[] {
  const list = comments ?? [];
  const byId = new Map(list.map((c) => [c.id, c]));
  const rootOf = (c: DocComment): DocComment => {
    let at = c;
    for (let k = 0; k < 100; k++) {
      const up = at.parent_id ? byId.get(at.parent_id) : undefined;
      if (!up || up === at) break;
      at = up;
    }
    return at;
  };
  const threads = new Map<string, CommentThread>();
  for (const c of list) if (rootOf(c) === c) threads.set(c.id, { root: c, replies: [] });
  for (const c of list) {
    const root = rootOf(c);
    if (root !== c) threads.get(root.id)?.replies.push(c);
  }
  const place = (t: CommentThread) => {
    const a = t.root.anchor;
    return a ? [a.block_index, a.row ?? -1, a.col ?? -1, a.para_index ?? -1, a.start] : [Number.MAX_SAFE_INTEGER];
  };
  return [...threads.values()].sort((a, b) => {
    const [x, y] = [place(a), place(b)];
    for (let k = 0; k < Math.max(x.length, y.length); k++) if ((x[k] ?? 0) !== (y[k] ?? 0)) return (x[k] ?? 0) - (y[k] ?? 0);
    return 0;
  });
}

/** Where a new comment goes, and the words it is on. */
export interface CommentPlace {
  block: number;
  paraId: string | null;
  cell: { row: number; col: number; para: number } | null;
  /** UTF-16, in the paragraph's (or the cell's paragraph's) text. */
  from: number;
  to: number;
  quote: string;
}

/**
 * Where a comment on `from..to` of a paragraph goes: those words, else (a caret) all of the paragraph's; null where
 * there are none to comment on.
 */
export function commentPlace(block: number, paraId: string | null, cell: CommentPlace["cell"], text: string, from: number, to: number): CommentPlace | null {
  const [lo, hi] = [Math.max(0, Math.min(from, to)), Math.min(text.length, Math.max(from, to))];
  const words = text.slice(lo, hi).trim() ? { from: lo, to: hi } : { from: 0, to: text.length };
  const quote = text.slice(words.from, words.to);
  return quote.trim() ? { block, paraId, cell, ...words, quote } : null;
}

export function addCommentOps(at: CommentPlace, text: string, said: string, who: Stamp): OfficePatch[] {
  const initials = initialsOf(who.author);
  return [
    {
      op: "docx_add_comment",
      block_index: at.block,
      ...(at.paraId ? { para_id: at.paraId } : {}),
      ...(at.cell ? { row: at.cell.row, col: at.cell.col, para_index: at.cell.para } : {}),
      start: codePointOffset(text, at.from),
      end: codePointOffset(text, at.to),
      expect_text: at.quote,
      author: who.author,
      ...(initials ? { initials } : {}),
      date: who.date,
      text: said,
    },
  ];
}

export function replyOps(root: DocComment, said: string, who: Stamp): OfficePatch[] {
  const initials = initialsOf(who.author);
  return [{ op: "docx_reply_comment", parent_comment_id: root.id, author: who.author, ...(initials ? { initials } : {}), date: who.date, text: said }];
}

// ------------------------------------------------------------------------------------------------- on the page

/** What stands on a paragraph's (or a cell's) words: UTF-16 offsets in the text drawn. */
export interface Mark {
  what: "ins" | "del" | "move-to" | "move-from" | "comment";
  from: number;
  /** For words struck, and for symbols put in with no words, `from`: they are no part of the text. */
  to: number;
  /** The card's key, or the comment's id. */
  key: string;
  /** The author's colour. */
  colour: number;
  /** For what was put in: its revisions and who made them, which a symbol among the words is matched by. */
  ids?: string[];
  by?: string | null;
  /** The words struck. */
  text?: string;
  /** The same with the symbols among them, in order, where there are any. */
  parts?: DrawnRun[];
  /** Of the symbols kept where it was struck, how many are before it; unsaid, all. */
  after?: number;
}

/** Everything a paragraph, or a table's cell, is drawn with. */
export interface PlaceMarks {
  marks: Mark[];
  /** The cards of the changes in it, words or none: what its change bar opens. */
  cards: string[];
  /** One of them has no words to mark (its formatting): the bar stands beside it in All too. */
  wordless: boolean;
  /** Its own mark was put in, or struck, with it. */
  added: boolean;
  struck: boolean;
}

export interface TableMarks {
  cells: Map<string, PlaceMarks>;
  rows: Map<number, "added" | "struck">;
  cards: string[];
}

export interface RedlineMarks {
  paragraphs: Map<number, PlaceMarks>;
  tables: Map<number, TableMarks>;
}

const nothing = (): PlaceMarks => ({ marks: [], cards: [], wordless: false, added: false, struck: false });
const put = <K, V>(m: Map<K, V>, k: K, make: () => V): V => {
  let v = m.get(k);
  if (!v) m.set(k, (v = make()));
  return v;
};

/**
 * Where paragraph `index` of a cell starts in the cell's text (its paragraphs joined by `\n`), and that paragraph's own
 * text and drawing; null where a `\n` may be a line break and the drawing does not say which. Of a row the engine counts
 * other `cells` in, a cell that reads as the text says where its paragraphs start, and no more: what it draws may be another's.
 */
export function cellParaAt(drawn: EngineDocBlock | null | undefined, row: number, col: number, text: string, index: number, cells?: number): { start: number; text: string; drawn?: EngineDocBlock } | null {
  const paras =
    cellParas(drawn, row, col, text, cells) ??
    cellParas(drawn, row, col, text)?.map((p) => ({ index: p.index, text: p.text })) ??
    (text.includes("\n") ? null : [{ index: 0, text }]);
  if (!paras?.[index]) return null;
  let start = 0;
  for (let k = 0; k < index; k++) start += paras[k]!.text.length + 1;
  return { ...paras[index]!, start };
}

/** Whether a run's tracked change (`tc`) is one of these revisions, by this person. */
const madeBy = (made: { ids?: readonly string[]; by?: string | null }, tc: EngineChange): boolean =>
  (tc.id ? !!made.ids?.includes(tc.id) : !made.ids?.length) && authorName(tc.author) === authorName(made.by);

const saidBy = (s: StruckRuns): string => s.runs.map((r) => r.text).join("");

/**
 * What a card struck at `from`, as the runs have it, taken out of `struck` (a file may give one id to two changes);
 * nothing where they do not read as its words.
 */
function takeStruck(struck: StruckRuns[], c: ChangeCard, from: number): StruckRuns[] {
  const out: StruckRuns[] = [];
  let said = "";
  for (const s of struck) {
    if (s.at !== from || !s.tc.mv !== (c.kind === "deletion") || !madeBy(c, s.tc)) continue;
    if ((out.length && said === c.text) || !c.text.startsWith(said + saidBy(s))) break;
    said += saidBy(s);
    out.push(s);
  }
  if (said !== c.text) return [];
  for (const s of out) struck.splice(struck.indexOf(s), 1);
  return out;
}

/** Struck by one card with no symbol kept between: one strike, however many revisions it came as. */
const joined = (own: readonly StruckRuns[]): StruckRuns[] =>
  own.reduce<StruckRuns[]>((out, s) => {
    const last = out.at(-1);
    if (last?.after === s.after) out[out.length - 1] = { ...last, runs: [...last.runs, ...s.runs] };
    else out.push(s);
    return out;
  }, []);

/**
 * Every change and open comment where it stands in the document drawn. `shown` is a resolved comment looked at now,
 * marked as an open one is. A place that no longer reads as the engine's offsets say is left unmarked, never guessed.
 */
export function redlineMarks(
  doc: { blocks: readonly DocBlock[]; tables: readonly DocTable[]; tracked_changes?: TrackedChanges | null } | null | undefined,
  cards: readonly ChangeCard[],
  threads: readonly CommentThread[],
  colours: ReadonlyMap<string, number>,
  drawn: (block: number) => EngineDocBlock | null | undefined = () => undefined,
  shown: string | null = null,
): RedlineMarks {
  const out: RedlineMarks = { paragraphs: new Map(), tables: new Map() };
  const blocks = new Map((doc?.blocks ?? []).map((b) => [b.block_index, b]));
  const tables = new Map((doc?.tables ?? []).map((t) => [t.block_index, t]));
  const colourOf = (name: string) => colours.get(name) ?? 0;
  /** What a paragraph's runs say of its changes, less what a card has already taken: a cell's marks are all its paragraphs'. */
  const runsOf = new Map<EngineDocBlock | PlaceMarks, ReturnType<typeof trackedRuns>>();
  const tableOf = (block: number) => put(out.tables, block, () => ({ cells: new Map(), rows: new Map(), cards: [] }) as TableMarks);

  /** The marks of a place, the text its offsets are in, and what to add to them to reach the text drawn. */
  const placeOf = (at: { block_index?: number; row?: number; col?: number; para_index?: number }): { marks: PlaceMarks; text: string | null; base: number; drawn?: EngineDocBlock | null } | null => {
    if (at.block_index === undefined) return null;
    if (at.row !== undefined && at.col !== undefined) {
      const t = tables.get(at.block_index);
      if (!t) return null;
      const row = (t.cells ?? t.preview)[at.row];
      const text = row?.[at.col];
      const marks = put(tableOf(at.block_index).cells, `${at.row}:${at.col}`, nothing);
      const para = text === undefined ? null : cellParaAt(drawn(at.block_index), at.row, at.col, text, at.para_index ?? 0, row!.length);
      return { marks, text: para?.text ?? null, base: para?.start ?? 0, drawn: para?.drawn };
    }
    const b = blocks.get(at.block_index);
    return b?.kind === "paragraph" ? { marks: put(out.paragraphs, at.block_index, nothing), text: b.text, base: 0, drawn: drawn(at.block_index) } : null;
  };

  for (const c of cards) {
    if (c.part || c.at.block_index === undefined) continue;
    if (c.at.row !== undefined || blocks.get(c.at.block_index)?.kind === "table") tableOf(c.at.block_index).cards.push(c.key);
    if (c.at.row !== undefined && c.at.col === undefined) {
      if (c.kind === "insertion" || c.kind === "deletion") tableOf(c.at.block_index).rows.set(c.at.row, c.kind === "insertion" ? "added" : "struck");
      continue;
    }
    const p = placeOf(c.at);
    if (!p) continue;
    p.marks.cards.push(c.key);
    const words = addsText(c.kind) || takesText(c.kind);
    if (!words || p.text === null || c.at.char_offset === undefined) {
      if (!c.text) p.marks.wordless = true;
      continue;
    }
    const from = utf16Offset(p.text, c.at.char_offset);
    const mark = { from: p.base + from, to: p.base + from, key: c.key, colour: colourOf(c.author) };
    const runs = put(runsOf, p.drawn ?? p.marks, () => trackedRuns(p.drawn, p.text!));
    if (takesText(c.kind)) {
      const what = c.kind === "deletion" ? "del" : "move-from";
      const kept = runs.symbols.some((s) => s.at === from);
      const own = takeStruck(runs.struck, c, from);
      if (own.some((s) => kept || s.runs.some((r) => r.sym))) {
        for (const s of joined(own)) {
          // Words and symbols struck together are of the sizes the file has, or one line would step from one to the next;
          // among a cell's words, which take no look of their own, a symbol has the cell's too.
          const plain = c.at.row !== undefined && s.runs.some((r) => !r.sym);
          p.marks.marks.push({ what, ...mark, text: saidBy(s), ...(s.runs.some((r) => r.sym) ? { parts: s.runs.map((r, k) => ({ ...r, css: plain ? "" : r.sym ? besideWords(s.runs, k) : faceOf(r.css) })) } : {}), ...(kept ? { after: s.after } : {}) });
        }
      } else if (c.text) p.marks.marks.push({ what, ...mark, text: c.text });
      else p.marks.wordless = true;
    } else if (c.text ? p.text.startsWith(c.text, from) : runs.symbols.some((s) => s.at === from && s.tc?.k === "ins" && madeBy(c, s.tc)))
      p.marks.marks.push({ what: c.kind === "insertion" ? "ins" : "move-to", ...mark, to: mark.from + c.text.length, ids: c.ids, by: c.by });
    else if (!c.text) p.marks.wordless = true;
  }
  for (const r of doc?.tracked_changes?.revisions ?? []) {
    if (r.location.part || (r.kind !== "paragraph_mark_insertion" && r.kind !== "paragraph_mark_deletion" && r.kind !== "paragraph_mark_move_from")) continue;
    const p = placeOf(r.location);
    if (!p) continue;
    if (r.kind === "paragraph_mark_insertion") p.marks.added = true;
    else p.marks.struck = true;
  }

  for (const { root } of threads) {
    const a = root.anchor;
    if (!a || (root.resolved && root.id !== shown)) continue;
    const colour = colourOf(authorName(root.author));
    const mark = (p: ReturnType<typeof placeOf>, from: number, to: number) => {
      if (!p || p.text === null) return;
      let [lo, hi] = [from, Math.min(to, p.text.length)];
      // On no words of its own (they were written over since): the word it stands at.
      if (lo >= hi && !a.end_block_index) ({ from: lo, to: hi } = wordAt(p.text, lo) ?? { from: 0, to: 0 });
      if (hi > lo) p.marks.marks.push({ what: "comment", from: p.base + lo, to: p.base + hi, key: root.id, colour });
    };
    const first = placeOf(a);
    const text = first?.text ?? "";
    if (a.end_block_index === undefined) {
      mark(first, utf16Offset(text, a.start), utf16Offset(text, a.end));
      continue;
    }
    mark(first, utf16Offset(text, a.start), text.length);
    for (let k = a.block_index + 1; k <= a.end_block_index; k++) {
      const p = placeOf({ block_index: k });
      if (p?.text) mark(p, 0, k === a.end_block_index ? utf16Offset(p.text, a.end) : p.text.length);
    }
  }
  return out;
}

/** Whether a paragraph goes once its struck mark is accepted: no words left in it, nor a symbol, which is none of them. */
export const goesWithMark = (text: string, engine: EngineDocBlock | null | undefined, marks: Pick<PlaceMarks, "struck"> | null | undefined): boolean => !text && !!marks?.struck && !holdsSymbol(engine);

/** Whether two places are drawn alike: a paragraph is drawn again only for marks of its own that changed. */
export const sameMarks = (a: unknown, b: unknown): boolean => a === b || JSON.stringify(a) === JSON.stringify(b);

/** A piece of a paragraph as drawn: some of its text, or words struck, which stand at a point and are no part of it. */
export interface RedlinePiece extends LinkedPiece {
  struck?: Mark;
  added?: Mark;
  /** The comments on it, by id. */
  comments: string[];
}

/** A run's face and size alone, of its `style` text: what words struck beside it are set in, in their own colour. */
const faceOf = (css: string): string => css.split(";").filter((d) => /^\s*font-(?:family|size|weight|style)\s*:/.test(d)).join(";");

/** The look of a symbol struck, run `at` of `runs`: its own size, and the font of the words struck by it, which its line is set by. */
function besideWords(runs: readonly DrawnRun[], at: number): string {
  const words = runs.slice(0, at).filter((r) => !r.sym).at(-1) ?? runs.slice(at).find((r) => !r.sym);
  return [faceOf(runs[at]!.css), words?.css.split(";").find((d) => /^\s*font-family\s*:/.test(d))].filter(Boolean).join(";");
}

/**
 * A paragraph's pieces (its runs, cut at its links) cut again where a mark starts or ends, the words struck put where
 * they were, in the face of the run they stood before (else after; `face` in a paragraph with no other words). The text
 * of the pieces that are no strike is always `text`, whole and in order. A symbol among them has no text: one its run
 * says was put in takes the mark that touches it and is its own change's, whoever's words are beside it; a comment's only
 * with words on both sides of it; and what was struck beside it stands on the side the file has it, else after it.
 */
export function redlinePieces(pieces: readonly LinkedPiece[], text: string, marks: readonly Mark[], face = ""): RedlinePiece[] {
  const from = pieces.length && pieces.map((p) => p.text).join("") === text ? pieces : text ? [{ text, css: "" }] : [];
  const struck = marks.filter((m) => m.what === "del" || m.what === "move-from");
  const spans = marks.filter((m) => m.to > m.from);
  const added = marks.filter((m) => m.what === "ins" || m.what === "move-to");
  const cuts = [...new Set(marks.flatMap((m) => [m.from, m.to]))].sort((a, b) => a - b);
  const out: RedlinePiece[] = [];
  /** Draws what was struck at `at` and is not yet drawn: before a symbol (`seen` of them passed), only what the file has there. */
  const strike = (at: number, css: string, seen = Infinity) => {
    for (const m of struck) if (m.from === at && !done.has(m) && (m.after ?? Infinity) <= seen && done.add(m)) out.push({ text: "", css: faceOf(css), struck: m, comments: spans.filter((s) => s.what === "comment" && s.from <= at && at < s.to).map((s) => s.key) });
  };
  const done = new Set<Mark>();
  let at = 0;
  let seen = 0;
  const last = from.filter((p) => !p.sym).at(-1)?.css ?? face;
  for (const [k, p] of from.entries()) {
    if (p.sym) {
      strike(at, from.slice(k).find((x) => !x.sym)?.css ?? last, seen++);
      const tc = p.sym.tc?.k === "ins" ? p.sym.tc : null;
      const ins = tc && added.find((m) => m.from <= at && at <= m.to && madeBy(m, tc));
      out.push({ ...p, ...(ins ? { added: ins } : {}), comments: spans.filter((m) => m.what === "comment" && m.from < at && at < m.to).map((m) => m.key) });
      continue;
    }
    const end = at + p.text.length;
    let start = at;
    for (const c of [...cuts.filter((x) => x > at && x < end), end]) {
      strike(start, p.css);
      const ins = added.find((m) => m.from <= start && c <= m.to);
      out.push({ ...p, text: text.slice(start, c), ...(ins ? { added: ins } : {}), comments: spans.filter((m) => m.what === "comment" && m.from <= start && c <= m.to).map((m) => m.key) });
      start = c;
    }
    at = end;
    seen = 0;
  }
  strike(at, last);
  return out;
}

// ------------------------------------------------------------------------------------------------- writing

/** The words of one paragraph as an edit meets them: its text, the words put in, and where words were struck (code points). */
interface Ground {
  text: string;
  /** Its links' words, and those a comment is on: an edit that may be beside them is. */
  held?: readonly HeldWords[];
  added: { from: number; to: number; id: string; own: boolean }[];
  struck: number[];
}

type InPlace = { block: number; cell?: { row: number; col: number; para: number } };
type Tracked = { track_changes?: boolean; author?: string; date?: string };
/** `start..end` of a paragraph's text (code points) written over by `length` others. */
interface Written {
  start: number;
  end: number;
  length: number;
}

/** Your own words withdrawn and typed again: what has to hold of the document they leave (`rewritesKept`). */
export interface Rewrite {
  at: InPlace;
  /** The insertions withdrawn. */
  ids: string[];
  /** Where the one typed in their place stands, and its words. */
  from: number;
  words: string;
  /** Every edit of the paragraph in this step, in the order written, and what it then reads. */
  edits: Written[];
  after: string;
}

/** What an edit is staged as. */
export interface RedlinePlan {
  ops: OfficePatch[];
  rewrites: Rewrite[];
  /** Paragraphs of your own withdrawn whole: each one's block, and its revisions. */
  withdrawn: { block: number; ids: string[] }[];
  /** The same step with those struck instead, for where withdrawing one would take more than its words. */
  struck: OfficePatch[];
  /** It reaches into words put in that are not yours to rewrite: the engine refuses it. */
  blocked: boolean;
  /**
   * Words of your own are typed again with it only to keep it out of a comment beside them: where they may not be (they
   * are of more than one look), the same edit planned `apart` leaves them as they are.
   */
  mayPart: boolean;
}

const inPlace = (at: InPlace, l: { block_index?: number; row?: number; col?: number; para_index?: number }): boolean =>
  l.block_index === at.block && (at.cell ? l.row === at.cell.row && l.col === at.cell.col && (l.para_index ?? 0) === at.cell.para : l.row === undefined);

const groundOf = (revisions: readonly TrackedRevision[], at: InPlace, text: string, me: string): Ground => {
  const here = revisions.filter((r) => !r.location.part && r.location.char_offset !== undefined && !!r.text && inPlace(at, r.location));
  return {
    text,
    added: here.filter((r) => addsText(r.kind)).map((r) => ({ from: r.location.char_offset!, to: r.location.char_offset! + len(r.text), id: r.id, own: r.kind === "insertion" && r.author === me && !!r.id })),
    struck: here.filter((r) => takesText(r.kind)).map((r) => r.location.char_offset!),
  };
};

/**
 * What writes `after` over a paragraph that holds tracked changes, or while changes are tracked. The engine writes no
 * edit inside words a revision put in, nor across a place where words were struck. So:
 *
 *  - Your own words not accepted yet are yours to rewrite, as in Word: their insertion is withdrawn and what they read
 *    now is typed in its place, still one insertion and never a deletion of what nobody else has seen. Exactly in its
 *    place: worked out again from what is read, a repeated letter would put it one along, inside the next pause's words.
 *  - An edit across struck words is written a stretch at a time, from the end back, so each offset still holds.
 *  - Another person's insertion is theirs: an edit that reaches into it is left for the engine to refuse (`blocked`).
 *
 * Not tracking, words of yours stay tracked while the edit is inside them alone; any other edit is a plain one.
 *
 *  - Words typed on where yours end and a comment starts would go in the comment: yours are withdrawn and typed again
 *    with them, before it. So is an edit taken to be among yours rather than in a comment beside them. Either may be
 *    planned `apart` instead, yours left as they are (`RedlinePlan.mayPart`).
 *
 * `made`: where the edit says it was made, for one that may have been made in more than one place.
 *
 * `round`: `g` is one stretch of its paragraph, beside a symbol (`planCell`). Words of yours are then typed again beside
 * the ones withdrawn, before those go: with nothing left to hold their place, the engine puts them past the symbol.
 */
function wordsOps(at: InPlace, g: Ground, after: string, track: boolean, who: Stamp, { round, made, apart = false }: { round?: Round; made?: { start: number; end: number }; apart?: boolean } = {}): { ops: OfficePatch[]; edit: Written | null; rewrite: Rewrite | null; blocked: boolean; mayPart: boolean } {
  const first = textDiff(g.text, after);
  if (!first) return { ops: [], edit: null, rewrite: null, blocked: false, mayPart: false };
  const text = [...g.text];
  const all = placesOf(text, first);
  const held = tellingApart(g.held ?? [], all);
  const links = held.filter((h) => !h.comment);
  /** Your own words typed on where they end at a symbol, or start at one: put in beside them, others would land past it. */
  const typedOn = (a: Ground["added"][number], x: number) => track && a.own && ((!!round?.after && x === a.to && x === text.length) || (!!round?.before && x === a.from && x === 0));
  /** Your own words typed on where they end and a comment starts. At a link's end too, what is typed is past both. */
  const toComment = (a: Ground["added"][number], x: number) => track && a.own && x === a.to && held.some((h) => h.comment && h.start === x) && !links.some((h) => h.end === x);
  const reachedBy = (d: { start: number; end: number }, on = !apart) => g.added.filter((a) => (d.start === d.end ? (a.from < d.start && d.start < a.to) || typedOn(a, d.start) || (on && toComment(a, d.start)) : a.from < d.end && d.start < a.to)).sort((a, b) => a.from - b.from);
  const from = all.find((d) => d.start === made?.start && d.end === made.end) ?? placeBeside(text, held, all);
  /** Whether `d` is in some of these words where the place the edit is taken to be is in none. */
  const astray = (of: readonly HeldWords[], d: (typeof all)[number]) => !reachesInto(text, of, from) && reachesInto(text, of, d);
  // Beside a link, no other place is looked at that is in one. In a comment's words one is, in a paragraph, before the edit is refused.
  const others = g.added.length ? all.filter((d) => d !== from && !astray(at.cell ? held : links, d)) : [];
  const places = [from, ...others].map((d) => ({ d, reached: reachedBy(d) }));
  const near = places.filter((p) => !astray(held, p.d));
  const mayRewrite = ({ d, reached }: (typeof places)[number]) => reached.every((a) => a.own) && (track || (reached.length === 1 && reached[0]!.from <= d.start && d.end <= reached[0]!.to));
  /** Typed with Track off where no plain words, and no link, stand on either side: the engine writes nothing there. */
  const stranded = (d: (typeof all)[number]) => !track && !round && d.start === d.end && text.length > 0 && !links.some((h) => h.start === d.start || h.end === d.start) && [d.start - 1, d.start].every((k) => k < 0 || k >= text.length || g.added.some((a) => a.from <= k && k < a.to));
  const free = (p: (typeof places)[number]) => !p.reached.length && !stranded(p.d);
  const { d, reached } = (apart ? places : near).find(free) ?? near.find(mayRewrite) ?? places.find(free) ?? places.find(mayRewrite) ?? places[0]!;
  const mine = reached.length > 0 && mayRewrite({ d, reached });
  const mayPart = mine && !apart && places.some((p) => !reachedBy(p.d, false).length);

  // What is written over: the edit, and with it all of each insertion of yours it reaches into, their other words kept.
  const lo = mine ? Math.min(d.start, reached[0]!.from) : d.start;
  const hi = mine ? Math.max(d.end, reached[reached.length - 1]!.to) : d.end;
  let words = [...text.slice(lo, d.start), ...d.insert, ...text.slice(d.end, hi)];
  const without = (x: number) => (mine ? x - reached.reduce((n, a) => n + Math.max(0, Math.min(x, a.to) - a.from), 0) : x);
  const left = mine ? text.filter((_, k) => !reached.some((a) => a.from <= k && k < a.to)) : text;
  let [start, end] = [without(lo), without(hi)];
  // Of the words there before, only those that change are struck.
  while (start < end && words.length && left[start] === words[0]) {
    start++;
    words = words.slice(1);
  }
  while (start < end && words.length && left[end - 1] === words[words.length - 1]) {
    end--;
    words = words.slice(0, -1);
  }

  const said: Tracked = track || mine ? { track_changes: true, author: who.author, date: who.date } : {};
  const base = round?.start ?? 0;
  const range = (from: number, to: number, insert: string): OfficePatch => {
    const expect = left.slice(from, to).join("");
    return at.cell
      ? { op: "docx_replace_table_cell_text_range", block_index: at.block, row: at.cell.row, col: at.cell.col, para_index: at.cell.para, start: base + from, end: base + to, expect_text: expect, new_text: insert, ...said }
      : { op: "docx_replace_text_range", block_index: at.block, start: from, end: to, expect_text: expect, new_text: insert, ...said };
  };
  const put = words.join("");
  const ops: OfficePatch[] = mine ? [{ op: "docx_reject_revisions", revision_ids: reached.map((a) => a.id), author: who.author }] : [];
  if (mine && (round?.first || (!round && !start && reached.some((a) => toComment(a, d.start)))) && start === end && put) {
    // Before them; after them where what comes before is a symbol, and words before that would take the new ones.
    const beside = Array.from({ length: text.length + 1 }, (_, x) => x).filter((x) => without(x) === start);
    const x = round?.before && base > 0 && beside[0] === 0 ? beside[beside.length - 1]! : beside[0]!;
    ops.unshift(range(x, x, put));
  } else if (start < end || put) {
    const stops = [start, ...[...new Set(g.struck.map(without))].filter((s) => s > start && s < end).sort((a, b) => a - b), end];
    for (let k = stops.length - 2; k >= 0; k--) ops.push(range(stops[k]!, stops[k + 1]!, k === 0 ? put : ""));
  }
  const edit = { start: d.start, end: d.end, length: len(d.insert) };
  return { ops, edit, rewrite: mine ? { at, ids: reached.map((a) => a.id), from: start, words: put, edits: [edit], after } : null, blocked: reached.length > 0 && !mine, mayPart };
}

/** Where a stretch of a paragraph starts (code points), and whether a symbol stands right before it and right after. */
interface Round {
  start: number;
  before: boolean;
  after: boolean;
  /** Words of yours are typed again before the ones withdrawn go. Not in a link with words alone: the ones struck there say where they go. */
  first: boolean;
}

/** Whether a symbol, a picture or a note's mark stands between two stretches: not a line's end, nor only a link's or a comment's edge. */
const markBetween = (a: CellSpan | undefined, b: CellSpan | undefined): boolean => !!a && !!b && a.para === b.para && a.start + len(a.text) === b.start && a.link === b.link && a.held === b.held;

/**
 * A table cell that holds more than plain words, written in place (`cellSpanOps`): each of its stretches as a paragraph is, from the
 * end back, so your own words not accepted yet are put right in every line of it and on their own side of each symbol.
 * An insertion that goes on past its stretch is not one to type again there. Null where the cell reads otherwise now.
 */
function planCell({ block, row, col, spans, next }: CellWrite, doc: RedlineDoc, who: Stamp, apart: boolean): RedlinePlan | null {
  if (doc.tables.find((t) => t.block_index === block)?.cells?.[row]?.[col] !== spansText(spans)) return null;
  const track = doc.tracked_changes?.track_revisions_enabled === true;
  const plan: RedlinePlan = { ops: [], rewrites: [], withdrawn: [], struck: [], blocked: false, mayPart: false };
  const after = spansText(respan(spans, next));
  /** What was written in each paragraph, which each rewrite in it answers for. */
  const written = new Map<number, Written[]>();
  for (let i = spans.length - 1; i >= 0; i--) {
    const s = spans[i]!;
    const to = s.start + len(s.text);
    const [was, on] = [spans[i - 1], spans[i + 1]];
    const at: InPlace = { block, cell: { row, col, para: s.para } };
    const g = groundOf(doc.tracked_changes?.revisions ?? [], at, s.text, who.author);
    const ground: Ground = {
      text: s.text,
      added: g.added.filter((a) => a.from < to && s.start < a.to).map((a) => ({ ...a, from: Math.max(a.from, s.start) - s.start, to: Math.min(a.to, to) - s.start, own: a.own && s.start <= a.from && a.to <= to })),
      struck: g.struck.map((x) => x - s.start),
      // Words a comment is on right after it.
      held: on?.held && !on.link && on.para === s.para && on.start === to ? [{ start: len(s.text), end: len(s.text) + len(on.text), comment: true }] : [],
    };
    const round: Round = { start: s.start, before: markBetween(was, s), after: markBetween(s, on), first: !s.link || markBetween(was, s) || markBetween(s, on) };
    const w = wordsOps(at, ground, next[i]!, track, who, { round, apart });
    if (!w.edit) continue;
    plan.ops.push(...w.ops);
    plan.blocked ||= w.blocked;
    plan.mayPart ||= w.mayPart;
    const by = len(next[i]!) - len(s.text);
    for (const r of plan.rewrites) if (r.at.cell?.para === s.para) r.from += by;
    const edits = put(written, s.para, (): Written[] => []);
    edits.push({ ...w.edit, start: s.start + w.edit.start, end: s.start + w.edit.end });
    if (w.rewrite) plan.rewrites.push({ ...w.rewrite, from: s.start + w.rewrite.from, edits, after });
  }
  plan.struck = plan.ops;
  return plan;
}

type RedlineDoc = { blocks: readonly DocBlock[]; tables: readonly DocTable[]; tracked_changes?: TrackedChanges | null; comments?: readonly DocComment[] | null };

/**
 * An edit as it is staged: tracked and stamped while changes are being tracked, and written so the engine takes it
 * where the paragraph already holds changes (`wordsOps`). Everything the editor stages passes through here, so no way of
 * editing words (typing, Enter, Replace, a cell) goes round Track. What Word would track and the engine writes plainly
 * (formatting, tables, pictures) is staged as it is. `cell`: `ops` are that cell's words, written in place (`planCell`) or
 * whole, its links then known from it. `apart`: for where the plan is refused and says it may be (`RedlinePlan.mayPart`).
 */
export function planRedline(ops: readonly OfficePatch[], doc: RedlineDoc | null | undefined, who: Stamp, cell?: CellWrite | null, apart = false): RedlinePlan {
  const track = doc?.tracked_changes?.track_revisions_enabled === true;
  const revisions = doc?.tracked_changes?.revisions ?? [];
  const plan: RedlinePlan = { ops: [], rewrites: [], withdrawn: [], struck: [], blocked: false, mayPart: false };
  const said: Tracked = track ? { track_changes: true, author: who.author, date: who.date } : {};
  const add = (written: OfficePatch[], struck = written) => {
    plan.ops.push(...written);
    plan.struck.push(...struck);
  };
  if (!track && !revisions.length) {
    add([...ops]);
    return plan;
  }
  const inCell = cell && doc && ops[0]?.op !== "docx_set_table_cell_text" && planCell(cell, doc, who, apart);
  if (inCell) return inCell;
  /** The paragraphs an earlier edit of this step wrote, and what it rewrote there: what is known of them has moved on. */
  const spent = new Map<string, Rewrite | null>();
  const words = (at: InPlace, before: string, after: string, held: readonly HeldWords[], made?: { start: number; end: number }) => {
    const w = wordsOps(at, { ...groundOf(revisions, at, before, who.author), held }, after, track, who, { made, apart });
    spent.set(J(at), w.rewrite);
    if (w.rewrite) plan.rewrites.push(w.rewrite);
    plan.blocked ||= w.blocked;
    plan.mayPart ||= w.mayPart;
    add(w.ops);
  };
  /** One more edit of a paragraph this step has written already (Replace all, from its end back). */
  const further = (at: InPlace, op: { start: number; end: number; new_text: string }) => {
    const r = spent.get(J(at));
    if (!r) return;
    const length = len(op.new_text);
    const text = [...r.after];
    r.after = [...text.slice(0, op.start), op.new_text, ...text.slice(op.end)].join("");
    if (op.end <= r.from) r.from += length - (op.end - op.start);
    r.edits.push({ start: op.start, end: op.end, length });
  };
  for (const op of ops) {
    switch (op.op) {
      case "docx_replace_text_range": {
        const at: InPlace = { block: op.block_index };
        const block = doc?.blocks.find((b) => b.block_index === op.block_index && b.kind === "paragraph");
        const text = block?.text;
        const now = [...(text ?? "")];
        if (text === undefined || spent.has(J(at)) || now.slice(op.start, op.end).join("") !== op.expect_text) {
          further(at, op);
          add([{ ...op, ...said }]);
        } else words(at, text, [...now.slice(0, op.start), op.new_text, ...now.slice(op.end)].join(""), paragraphHeld(block, doc?.comments), op);
        break;
      }
      case "docx_replace_table_cell_text_range": {
        const at: InPlace = { block: op.block_index, cell: { row: op.row, col: op.col, para: op.para_index } };
        // A cell of one paragraph: its text is the paragraph's.
        const text = doc?.tables.find((t) => t.block_index === op.block_index)?.cells?.[op.row]?.[op.col];
        const now = [...(text ?? "")];
        if (text === undefined || text.includes("\n") || op.para_index !== 0 || spent.has(J(at)) || now.slice(op.start, op.end).join("") !== op.expect_text) {
          further(at, op);
          add([{ ...op, ...said }]);
        } else words(at, text, [...now.slice(0, op.start), op.new_text, ...now.slice(op.end)].join(""), [], op);
        break;
      }
      case "docx_set_table_cell_text": {
        const before = op.expect_text;
        const at: InPlace = { block: op.block_index, cell: { row: op.row, col: op.col, para: 0 } };
        const held = revisions.some((r) => !r.location.part && inPlace(at, r.location));
        // A cell of one paragraph: only the words that changed are struck, never the whole cell.
        if (before === undefined || before.includes("\n") || op.new_text.includes("\n") || (!track && !held)) add([{ ...op, ...said }]);
        else words(at, before, op.new_text, cell && spansText(cell.spans) === before ? heldWords(cell.spans) : []);
        break;
      }
      case "docx_delete_paragraph": {
        // A paragraph of your own not accepted yet, all of it: withdrawn, nothing struck.
        const text = doc?.blocks.find((b) => b.block_index === op.block_index && b.kind === "paragraph")?.text ?? "";
        const here = revisions.filter((r) => !r.location.part && r.location.block_index === op.block_index);
        const count = here.filter((r) => r.kind === "insertion").reduce((n, r) => n + len(r.text), 0);
        const own = here.every((r) => r.author === who.author && !!r.id && (r.kind === "insertion" || r.kind === "paragraph_mark_insertion"));
        const struck: OfficePatch = { ...op, ...said };
        if (own && !spent.has(J({ block: op.block_index })) && here.some((r) => r.kind === "paragraph_mark_insertion") && count === len(text)) {
          const ids = here.map((r) => r.id);
          plan.withdrawn.push({ block: op.block_index, ids });
          add([{ op: "docx_reject_revisions", revision_ids: ids, author: who.author }], [struck]);
        } else add([struck]);
        break;
      }
      case "docx_replace_paragraph":
      case "docx_insert_paragraph_after":
        add([{ ...op, ...said }]);
        break;
      default:
        add([op]);
    }
  }
  return plan;
}
const J = (v: unknown): string => JSON.stringify(v);

/** The ops of `planRedline` alone. */
export const redlineOps = (ops: readonly OfficePatch[], doc: RedlineDoc | null | undefined, who: Stamp): OfficePatch[] => planRedline(ops, doc, who).ops;

// ------------------------------------------------------------------------------------------------- what a rewrite keeps

/** Every element a revision is written as. */
const REVISIONS: ReadonlySet<string> = new Set(["ins", "del", "moveFrom", "moveTo", "cellIns", "cellDel", "cellMerge", "rPrChange", "pPrChange", "sectPrChange", "tblPrChange", "tblPrExChange", "trPrChange", "tcPrChange", "tblGridChange", "numberingChange"]);
/** What a run of plain words holds, beside its look: a break only as Enter types one. */
const PLAIN = /^(?:t|tab|noBreakHyphen|lastRenderedPageBreak)$/;

const attribute = (attrs: string, name: string): string | null => {
  const m = new RegExp(`(?:^|\\s)(?:[\\w.-]+:)?${name}\\s*=\\s*(?:"([^"]*)"|'([^']*)')`).exec(attrs);
  return m ? unxml(m[1] ?? m[2] ?? "") : null;
};

/** An insertion as the document part writes it (`insertionsIn`). */
interface WrittenInsertion {
  /** How many changes of that person's the file gives its id. */
  count: number;
  /** It holds plain words alone, in the paragraph itself or a link of it, and could be typed again as it is. */
  plain: boolean;
  linked: boolean;
  /** The look of each of its runs (`w:rPr`, as written). */
  looks: string[];
  /** What stands in its paragraph that is no words (a note's mark, a comment's end, a link), and how many of them before it. */
  around: string[];
  before: number;
}

/** What a paragraph is made of when it is words alone. */
const WORDS_ALONE: ReadonlySet<string> = new Set(["r", "rPr", "pPr", "t", "delText", "tab", "noBreakHyphen", "br", "ins", "del", "moveFrom", "moveTo", "proofErr", "lastRenderedPageBreak"]);

/**
 * The insertions `ids` by `author`, read in one pass. One is not plain where it holds a note's mark, a picture, a field,
 * a comment's end or a bookmark, or somebody's deletion; where its look was itself changed; or where it stands in a
 * control.
 */
export function insertionsIn(documentXml: string, ids: ReadonlySet<string>, author: string): Map<string, WrittenInsertion> {
  const out = new Map<string, WrittenInsertion>();
  const open: string[] = [];
  /** The paragraphs open now, outermost first, by what stands in each. */
  const paragraphs: string[][] = [];
  /** The insertion read now, the depth it opened at, its run, and where that run's look starts. */
  let into: WrittenInsertion | null = null;
  let depth = -1;
  let run: { look: string; worded: boolean } | null = null;
  let look = -1;
  /** The depth of the outermost look open now (`w:rPr`, `w:pPr`): nothing in one stands in the paragraph. */
  let within = -1;
  const re = /<(\/?)(?:[A-Za-z_][\w.-]*:)?([A-Za-z_][\w.-]*)((?:\s+[^\s=<>/]+\s*=\s*(?:"[^"]*"|'[^']*'))*)\s*(\/?)>|<!--[\s\S]*?-->|<\?[\s\S]*?\?>|<!\[CDATA\[[\s\S]*?\]\]>/g;
  for (let m = re.exec(documentXml); m; m = re.exec(documentXml)) {
    const name = m[2];
    if (!name) {
      if (into && m[0].startsWith("<![CDATA[")) into.plain = false;
      continue;
    }
    if (m[1]) {
      open.pop();
      if (open.length === within) within = -1;
      if (name === "p") paragraphs.pop();
      if (!into) continue;
      if (open.length === depth) into = null;
      else if (open.length === depth + 1 && run) {
        if (run.worded) into.looks.push(run.look);
        run = null;
      } else if (open.length === depth + 2 && name === "rPr" && run) {
        run.look = documentXml.slice(look, m.index).replace(/<(?:[\w.-]+:)?(?:lang|noProof)\b[^>]*\/>/g, "").replace(/>\s+</g, "><").trim();
      }
      continue;
    }
    const empty = !!m[4];
    const attrs = m[3] ?? "";
    if (into) {
      const inner = open.length - depth;
      if (inner === 1) {
        if (name === "r") run = { look: "", worded: false };
        else if (name !== "proofErr") into.plain = false;
      } else if (inner === 2) {
        if (name === "rPr") look = re.lastIndex;
        else if (run && (PLAIN.test(name) || (name === "br" && !attrs))) run.worded ||= name !== "lastRenderedPageBreak";
        else into.plain = false;
      } else if (REVISIONS.has(name)) into.plain = false;
    }
    if (REVISIONS.has(name)) {
      const id = attribute(attrs, "id") ?? "";
      if (ids.has(id) && attribute(attrs, "author") === author) {
        const parent = open[open.length - 1];
        const around = paragraphs[paragraphs.length - 1] ?? [];
        // A paragraph's mark holds no words; words stand in the paragraph itself, or in a link in it.
        const linked = parent === "hyperlink" && open[open.length - 2] === "p";
        const plain = !into && name === "ins" && (empty ? parent === "rPr" : parent === "p" || linked);
        const had = out.get(id);
        if (had) {
          had.count++;
          had.plain = false;
        } else {
          const found: WrittenInsertion = { count: 1, plain, linked, looks: [], around, before: around.length };
          out.set(id, found);
          if (!empty && !into) {
            into = found;
            depth = open.length;
          }
        }
      }
    }
    if (within < 0 && !WORDS_ALONE.has(name)) for (const p of paragraphs) p.push(name);
    if (empty) continue;
    if (within < 0 && (name === "rPr" || name === "pPr")) within = open.length;
    if (name === "p") paragraphs.push([]);
    open.push(name);
  }
  return out;
}

/** Where `x` may stand once `edits` are written: at an edit's own edge, before it or after it. */
function movedTo(x: number, edits: readonly Written[]): Set<number> {
  let at = new Set([x]);
  for (const e of edits) {
    const by = e.length - (e.end - e.start);
    at = new Set(
      [...at].flatMap((p) => {
        if (p < e.start) return [p];
        if (p > e.end) return [p + by];
        if (e.start === e.end) return [p, p + by];
        return p === e.start ? [p] : p === e.end ? [p + by] : [e.start, e.start + e.length];
      }),
    );
  }
  return at;
}

/** A document as the engine reads it, and as it is written. */
export interface AsWritten {
  doc: RedlineDoc | null | undefined;
  xml: string | null;
}

/**
 * Whether a step that withdrew your own words and typed them again (`RedlinePlan.rewrites`) left all else as it was:
 * they were plain words, they read as they should, they look as they did, and every comment is still on its own words.
 * Asked of the document the step made, before it is the one shown.
 */
export function rewritesKept(plan: Pick<RedlinePlan, "rewrites" | "withdrawn">, was: AsWritten, now: AsWritten, author: string): boolean {
  if (!was.xml || !now.xml || !was.doc || !now.doc) return false;
  const comments = was.doc.comments ?? [];
  const revisions = now.doc.tracked_changes?.revisions ?? [];
  const typedOf = (r: Rewrite) => revisions.find((x) => x.kind === "insertion" && x.author === author && !x.location.part && inPlace(r.at, x.location) && x.location.char_offset === r.from && x.text === r.words);
  const typed = plan.rewrites.map((r) => (r.words ? typedOf(r) : undefined));
  const before = insertionsIn(was.xml, new Set([...plan.rewrites, ...plan.withdrawn].flatMap((x) => x.ids)), author);
  const after = insertionsIn(now.xml, new Set(typed.flatMap((x) => (x ? [x.id] : []))), author);
  const plain = (all: ReadonlyMap<string, WrittenInsertion>, ids: readonly string[]) => {
    const found = ids.map((id) => all.get(id));
    return found.every((f): f is WrittenInsertion => !!f?.plain) ? found : null;
  };
  for (const w of plan.withdrawn) {
    const all = plain(before, w.ids);
    if (!all || all.some((x) => x.around.length)) return false;
    if (comments.some((c) => c.anchor && c.anchor.block_index <= w.block && w.block <= (c.anchor.end_block_index ?? c.anchor.block_index))) return false;
  }
  for (const [k, r] of plan.rewrites.entries()) {
    const own = plain(before, r.ids);
    const { block, cell } = r.at;
    const table = cell && now.doc.tables.find((t) => t.block_index === block);
    const text = cell ? (table?.cells ?? table?.preview)?.[cell.row]?.[cell.col] : now.doc.blocks.find((b) => b.block_index === block)?.text;
    if (!own || text !== r.after) return false;
    if (r.words) {
      const drawn = typed[k] && plain(after, [typed[k].id])?.[0];
      if (!drawn || new Set([...own.flatMap((x) => x.looks), ...drawn.looks]).size > 1) return false;
      // On the side of each note's mark, link and comment's end that all of them stood on: one between two of them would
      // be carried past words nobody edited.
      if (J(drawn.around) !== J(own[0]!.around) || own.some((x) => x.before !== drawn.before || x.linked !== drawn.linked)) return false;
    }
    for (const c of comments) {
      const a = c.anchor;
      if (!a) continue;
      const starts = inPlace(r.at, a);
      const ends = a.end_block_index === undefined ? starts : a.end_block_index === block && !cell;
      if (!starts && !ends) continue;
      const b = now.doc.comments?.find((x) => x.id === c.id)?.anchor;
      if (!b || (starts && !movedTo(a.start, r.edits).has(b.start)) || (ends && !movedTo(a.end, r.edits).has(b.end))) return false;
      // Left on no words only where all of its own were taken out.
      const emptied = starts && ends && a.start < a.end && b.start === b.end;
      if (emptied && !r.edits.some((e) => e.length === 0 && e.start <= a.start && a.end <= e.end)) return false;
    }
  }
  return true;
}

// ------------------------------------------------------------------------------------------------- refusals

/** Whether what refused an edit is a tracked change in its way (`holds w:ins in that range`). */
export const refusedByChange = (reason: string | null | undefined): boolean => /\bholds w\d*:(?:ins|del|moveTo|moveFrom)\b|\bholds? (?:a )?tracked\b/i.test(reason ?? "");

/** The engine's own way of saying where: a block's number, an offset, an element's name. Never shown. */
const INNARDS = /\b(?:block|paragraph|table|cell|row|column|patch) \d|\d+\.\.\d+|\bat \d+\b|\bw\d*:\w/i;

/**
 * A refusal in the words of what was being done: a change being settled is never told to be settled first, and nothing
 * says where in the engine's numbers.
 */
export function refusalSaid(message: string, doing: { settling: boolean; blocked: boolean }): string {
  if (doing.settling) return INNARDS.test(message) || /can't be edited here/.test(message) || message === t("deliverables.refusal.unsupported") || message === REDLINE_WORDS.insideChange ? REDLINE_WORDS.settleInWord : message;
  if (doing.blocked || refusedByChange(message)) return REDLINE_WORDS.insideChange;
  return INNARDS.test(message) ? REDLINE_WORDS.cannotEdit : message;
}
