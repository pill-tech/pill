// What an ask says before what it asks: where it comes from and its context, so the member reads it cold, without
// the thread it was raised in. And the note an answer can carry: words given beside a choice, a yes or a send, never
// instead of it (that is Answer in words). Pure, so the card, the ask's own screen and the tests share them.

/** Where an ask comes from, as the card has it: the role that asked (or Hive), its thread, the task it is about. */
export type From = { role?: string; hive?: boolean; thread?: string; item?: string; inThread?: boolean };

/** Where an ask comes from, in one line: who asked in which thread, then the task it is about. */
export function provenance(f: From): string {
  const who = (f.role ?? "").trim() || (f.hive ? "Hive" : "");
  const where = f.inThread ? "" : (f.thread ?? "").trim();
  const head = [who, where].filter(Boolean).join(" in ");
  const item = (f.item ?? "").trim();
  return head && item ? `${head}, about ${item}` : head || item;
}

/** The ask's context, as the asker wrote it for someone not in the loop; empty when an older ask has none. */
export function contextOf(ask: { brief?: unknown; raised?: unknown } | null | undefined): string {
  const brief = (ask?.brief ?? {}) as { context?: unknown };
  return typeof brief.context === "string" ? withoutViewLead(brief.context, ask?.raised).trim() : "";
}

/**
 * The hub's lead on an ask a View raised (Sidebar Pages S2c): `[via view "<Title>" v<N>] `, the title as the member
 * named it (quotes and all, one line). The ask's origin line says it already.
 */
const VIEW_LEAD = /^\s*\[via view "[^\n]{0,120}?" v\d+\][ \t]*/;

/** An ask's context without the hub's `[via view …]` lead, for an ask a View raised only (`raised.by.kind == "page"`). */
export function withoutViewLead(context: string, raised: unknown): string {
  const by = raised && typeof raised === "object" ? (raised as { by?: { kind?: unknown } }).by : null;
  return by?.kind === "page" ? context.replace(VIEW_LEAD, "") : context;
}

/** How many lines of context the card shows before Show more (whether it runs past them is measured where it is drawn). */
export const LEAD_LINES = 4;

/** The kinds of part answered by a button, an option or an upload, which a comment can go beside. */
const NOTED = new Set(["approve", "choice", "pick", "draft", "sign_off", "change", "spend", "page", "file", "model"]);

/** Whether a part takes a note beside its answer: never words (they are the answer), nor a private value or a sign-in. */
export function takesNote(kind: string): boolean {
  return NOTED.has(kind);
}

/** The note sent with an answer: trimmed, none when empty, and none with an answer in words, which is all words. */
export function noteWith(value: { kind?: unknown }, note: string | undefined): string | undefined {
  if (value.kind === "text") return undefined;
  const n = (note ?? "").trim();
  return n || undefined;
}

/**
 * Two people's words said as one, neither lost: a note typed beside a part, and words given for it. Both, in the order
 * given, a blank line between; the same words twice (spacing aside) are said once. Never dropped for being inside the
 * other: "no" is not in "notify".
 */
export function joinWords(first: string | undefined, second: string | undefined): string {
  const a = (first ?? "").trim();
  const b = (second ?? "").trim();
  const norm = (s: string) => s.replace(/\s+/g, " ");
  if (!a) return b;
  if (!b || norm(a) === norm(b)) return a;
  return `${a}\n\n${b}`;
}

type Fields = Record<string, unknown> | null | undefined;
const text = (v: unknown) => (typeof v === "string" ? v.trim() : "");

/**
 * The thread an ask was raised in, to open from the ask: none when no thread raised it (a held routine). Its project is
 * the thread's own once the thread is read, so a Home thread (no project) opens at Home wherever the ask is read; until
 * then, the ask's.
 */
export function sourceThread(ask: Fields, thread?: Fields): { id: string; project: string | null } | null {
  const id = text(ask?.thread);
  if (!id) return null;
  return { id, project: thread ? text(thread.project) || null : text(ask?.project) || null };
}

/** A project's "Other", its tasks in no outcome, as the address names it (`route.ts` `OTHER_OUTCOME`; kept here so this stays pure). */
const OTHER = "other";

/**
 * The task an ask is about, to open on its outcome, or its project's "Other" when it is in none: none without an item,
 * before the item is read, or for a task in no outcome and no project.
 */
export function linkedTask(ask: Fields, item?: Fields): { project: string | null; screen: { kind: "outcome"; id: string; item: string } } | null {
  const id = text(ask?.item);
  if (!id || item == null) return null;
  const project = text(item?.project) || text(ask?.project) || null;
  const outcome = text(item?.outcome);
  if (outcome) return { project, screen: { kind: "outcome", id: outcome, item: id } };
  return project ? { project, screen: { kind: "outcome", id: OTHER, item: id } } : null;
}

/**
 * What the origin line says: who asked, whether the thread is named (never inside that thread), and the task's title.
 * `shown` is false when it says nothing at all.
 */
export function originOf(f: { who?: string; thread?: string | null; item?: string; inThread?: boolean }): { who: string; thread: boolean; item: string; shown: boolean } {
  const who = (f.who ?? "").trim();
  const thread = !f.inThread && !!(f.thread ?? "").trim();
  const item = (f.item ?? "").trim();
  return { who, thread, item, shown: !!(who || thread || item) };
}

/**
 * Where a card's Open thread goes: ending the last open part's row of answers (`row`), on a line of its own
 * when the ask is open with no part to answer, or answered, or withdrawn (`line`), or nowhere when there is none.
 */
export function trailAt(f: { open: boolean; lastOpen: boolean; source: boolean }): "row" | "line" | null {
  if (!f.source) return null;
  return f.open && f.lastOpen ? "row" : "line";
}
