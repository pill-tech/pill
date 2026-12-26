// A brief for Hive as words in the discussion's first message: what the member wrote, then the brief, so Hive
// reads what is asked of it and what it is about. The thread draws a Deliverable brief as a chip to what it is about
// under the member's words (`briefDeliverable`), and any other brief (or one whose references name nothing to open)
// folded under them. Only a message the member wrote in the app (`mayCarryBrief`) is ever read for a brief, or cut
// where what goes unseen starts: one a channel brought in, or another sender's, is drawn as it came.

import { splitAttached } from "../attach/format";
import { hidePastes } from "./sentPaste";
import type { Brief } from "../route";

const HEAD = "Brief: ";
/**
 * Where what goes unseen starts in a first message (`Brief.context`: a plugin's spec, a file's ids and place): the
 * agent reads everything after it; the thread's chip or folded brief (`briefDeliverable`, `splitBrief`) stops before
 * it, so no id, path or JSON meant for the agent is ever drawn. Every place that draws a member's in-app message as
 * written (the plain fallback, an edit's field, the queued strip, Copy) cuts it off with `stripBriefContext`; a message
 * that may carry no brief (`mayCarryBrief`) is never cut, so words sent after the mark are drawn as they came.
 */
export const CONTEXT_MARK = "<!-- pill:brief-context -->";

/**
 * Whether a message may carry a brief, and so what goes unseen after `CONTEXT_MARK`: only one the member wrote in the
 * app. One a channel brought in (`via`, a contact's or the member's own text alike) or any other sender's (a contact,
 * a thread, the hub, a routine) is drawn as it came: a brief's head line or the mark typed into it hides nothing and
 * draws no chip. A message with no sender named is one from before the hub said whose it was: the member's own.
 * `from` is a transcript message's sender, `by` a queued one's.
 */
export function mayCarryBrief(msg: { via?: unknown; from?: unknown; by?: unknown } | null | undefined): boolean {
  if (!msg) return false;
  if (typeof msg.via === "string" && msg.via.trim().length > 0) return false;
  const sender = msg.from ?? msg.by;
  return sender == null || (typeof sender === "object" && (sender as { kind?: unknown }).kind === "member");
}

type Briefed = Pick<Brief, "kind" | "subject" | "instruction" | "facts"> & { context?: string };

/**
 * The brief as Hive reads it: its kind and subject, the instruction, what it is now, then any context the member
 * never had to read (a plugin's spec, the check to run), sent only on Start.
 */
export function briefText(b: Briefed): string {
  const out = [`${HEAD}${b.kind}${b.subject ? `, ${b.subject}` : ""}`, b.instruction.trim()];
  const facts = b.facts.filter(([, v]) => v.trim());
  if (facts.length) out.push("Now:", ...facts.map(([k, v]) => `- ${k}: ${v.trim().replace(/\n+/g, " ")}`));
  if (b.context?.trim()) out.push("", CONTEXT_MARK, b.context.trim());
  return out.join("\n");
}

/** The member's words and the message as sent with a brief. */
export function withBrief(words: string, b: Briefed): string {
  return [words.trim(), briefText(b)].filter(Boolean).join("\n\n");
}

/**
 * A message cut where what goes unseen starts (`CONTEXT_MARK`): what may be drawn, and the rest as it was sent, so an
 * edit can send it on untouched. With no mark, all of it is shown. What the hub lists after the whole message
 * (`splitAttached`: the attachments, references and comments it carried) is no part of what goes unseen: it stays with
 * `shown`, after a blank line, so its chips are drawn, and `tail` is the context alone. So `shown + tail` is the message
 * whole only when the hub listed nothing after it: with such a block they are never joined again (nor need to be: such
 * a message is never edited, an edit takes words alone). A mark in a long paste is the paste's own words.
 */
export function stripBriefContext(full: string): { shown: string; tail: string } {
  const mark = full.includes(CONTEXT_MARK) ? hidePastes(full).indexOf(`\n\n${CONTEXT_MARK}`) : -1;
  if (mark < 0) return { shown: full, tail: "" };
  const { text, block } = splitAttached(full);
  if (block && text.length >= mark) return { shown: `${full.slice(0, mark)}\n\n${block}`, tail: text.slice(mark) };
  return { shown: full.slice(0, mark), tail: full.slice(mark) };
}

/**
 * A first message split back into the member's words and its brief (its head line, then the rest), if it has one. What
 * goes unseen (after `CONTEXT_MARK`) is left out of both: it is the agent's, never the thread's to draw. What the hub
 * listed after it all (`splitAttached`) goes with the words, so their chips are drawn with them, never in the brief:
 * with such a block `words` is no prefix of `full`. `own` is the member's words alone, always a prefix of `full`, so
 * `full.slice(own.length)` is everything after them (the brief, what goes unseen, the hub's block) as it was sent.
 */
export function splitBrief(full: string): { words: string; own: string; head: string; body: string } | null {
  const { text, block: attached } = splitAttached(stripBriefContext(full).shown);
  const at = text.startsWith(HEAD) ? 0 : text.includes(HEAD) ? hidePastes(text).lastIndexOf(`\n\n${HEAD}`) : -1;
  if (at < 0) return null;
  const block = text.slice(at === 0 ? 0 : at + 2);
  const nl = block.indexOf("\n");
  if (nl < 0) return null;
  const own = text.slice(0, at).trimEnd();
  return { words: [own, attached].filter(Boolean).join("\n\n"), own, head: block.slice(HEAD.length, nl), body: block.slice(nl + 1) };
}

/** What a sent Deliverable brief opens: the deliverable, or the page or kept attachment opened as one. */
export type BriefDeliverableTarget =
  | { kind: "deliverable"; id: string; name: string }
  | { kind: "page"; id: string; name: string }
  | { kind: "attachment"; id: string; name: string };

const DELIVERABLE_HEAD = "Deliverable";
/** Each kind's reference, its id exactly as the hub writes one of that kind (a Crockford ULID after its prefix). */
const DELIVERABLE_REFS: ReadonlyArray<[BriefDeliverableTarget["kind"], RegExp]> = [
  ["deliverable", /^- Deliverable:[ \t]*(del_[0-7][0-9A-HJKMNP-TV-Z]{25})[ \t]*$/m],
  ["page", /^- Page:[ \t]*(pag_[0-7][0-9A-HJKMNP-TV-Z]{25})[ \t]*$/m],
  ["attachment", /^- Attachment:[ \t]*(att_[0-7][0-9A-HJKMNP-TV-Z]{25})[ \t]*$/m],
];

/**
 * What a first message's Deliverable brief (`deliverableBrief`) opens, so the thread draws a chip to it rather than
 * the folded brief: its name from the brief's head line (as the member knows it), its id only from what goes unseen
 * (`CONTEXT_MARK`'s references, never the drawn "Now:" facts, which name it by its name). None for any other brief, or
 * one whose references name nothing to open (none, an id of another kind's prefix, or no id as the hub writes one):
 * the folded brief stays. The id is for opening alone, never drawn. Read only for a message that `mayCarryBrief`.
 */
export function briefDeliverable(full: string): BriefDeliverableTarget | null {
  const split = splitBrief(full);
  if (!split) return null;
  const head = split.head;
  if (head !== DELIVERABLE_HEAD && !head.startsWith(`${DELIVERABLE_HEAD}, `)) return null;
  const tail = stripBriefContext(full).tail;
  if (!tail) return null;
  const name = (head === DELIVERABLE_HEAD ? "" : head.slice(DELIVERABLE_HEAD.length + 2).trim()) || DELIVERABLE_HEAD;
  for (const [kind, re] of DELIVERABLE_REFS) {
    const id = re.exec(tail)?.[1];
    if (id) return { kind, id, name };
  }
  return null;
}

/** What the line under a brief says of the context that goes with it, unless the brief says otherwise. */
export const CONTEXT_NOTE = "The full spec and its checks go with it.";

/**
 * The line under an opened brief about what goes with it unseen (`Brief.context`): none without a context, or when the
 * brief says none (`contextNote: null`: a file's or a deliverable's references, which are no spec); its own words when
 * it gives them; else `CONTEXT_NOTE`.
 */
export function briefContextLine(b: Pick<Brief, "context" | "contextNote">): string | null {
  if (!b.context?.trim() || b.contextNote === null) return null;
  return b.contextNote?.trim() || CONTEXT_NOTE;
}

/**
 * What goes unseen of a refused first message put back in a kept thread's draft (its first message refused, the
 * thread kept: Composer's `keptThread`), by thread: the draft holds only what the member wrote (and of a brief, what
 * may be drawn: `stripBriefContext`'s `shown`), and this the rest, sent after the words of a later send from that
 * thread, once: with the next send that still holds the brief's head line (`Brief: …`; one without it leaves it for one
 * that does). Let go once used, or once the member empties the draft (`dropKeptTail`). A page's own state: a reload forgets it, as it forgets the field's chips.
 */
const keptTails = new Map<string, { head: string; tail: string }>();

/** The brief's head line, as `briefText` writes it first: what a send must still hold for its unseen rest to go. */
export function briefHead(b: Pick<Brief, "kind" | "subject">): string {
  return `${HEAD}${b.kind}${b.subject ? `, ${b.subject}` : ""}`;
}

/** Keeps what goes unseen of a brief put back in `thread`'s draft (none: nothing kept, and an earlier one let go). */
export function keepBriefTail(thread: string, head: string, tail: string): void {
  if (tail) keptTails.set(thread, { head, tail });
  else keptTails.delete(thread);
}

/** Lets go of what was kept for `thread` (its draft emptied by the member). */
export function dropKeptTail(thread: string | null | undefined): void {
  if (thread) keptTails.delete(thread);
}

/** The words a send from `thread` goes with: what was kept for it after them, once (only if they hold its brief's head). */
export function withKeptTail(thread: string | null | undefined, words: string): string {
  const k = thread ? keptTails.get(thread) : undefined;
  if (!k || !words.includes(k.head)) return words;
  keptTails.delete(thread!);
  return `${words.trimEnd()}${k.tail}`;
}
