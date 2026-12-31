// Messages taken back out of a thread's queue into its composer, as a draft: when a member cancels a turn's wait
// (thread/SlotWait.tsx), what they wrote for that turn comes back to be sent again, so nothing is lost. Only the
// member's own come back. One a draft cannot hold all of (a view's choices, one that came through a channel, one with
// files) stays queued: it shows in the composer's Queued strip, where it can be removed. The hub's, a routine's, a
// view's and another thread's stay queued as well, drawn inline in the thread rather than in the strip
// (`pending.ts::isInlineQueued`). Whatever stays goes with the thread's next turn, which neither a hub restart nor a
// reconnect starts by itself: something new queued for it does, or the thread being run. The pure part (`takeBackOf`)
// is what each message becomes; the signal hands it to the composer of that thread, which puts it after whatever it
// holds.

import { createSignal } from "solid-js";
import type { Row } from "@pill/sync";
import { mayCarryAttached, mayCarryInline, noteId, readAttached } from "../attach/format";
import { readDictationSignature } from "../dictation/signature";
import type { PendingNote, PendingRef, RefKind } from "../attach/format";
import { sentPastesAsTokens } from "./sentPaste";
import type { PasteWords } from "./sentPaste";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

/** A tag a message carries, as the composer keeps its pick: a role by its id, a model with the harness that runs it. */
export function pickOf(t: Row): string {
  if (t.kind === "role") return `role:${str(t.role)}`;
  if (t.kind === "project") return `project:${str(t.project)}`;
  return `model:${str(t.harness)}\u0001${str(t.model)}`;
}

/** What a set of queued messages gives back to a draft. */
export interface TakenBack {
  thread: string;
  words: string;
  picks: string[];
  notes: PendingNote[];
  refs: PendingRef[];
  /** Whether any of them was dictated: their signatures are taken off the words, and the draft marked as spoken. */
  dictated?: boolean;
  /** The long pastes the words' chips name (`[[pill:paste:<id>]]`), for the composer to hold. */
  pastes?: PasteWords[];
}

/** A reference as the record resolved it, back to the kind a draft keeps (a discussion is a thread, a task an item). */
const REF_KIND: Record<string, RefKind> = { thread: "thread", discussion: "thread", project: "project", outcome: "outcome", item: "item", task: "item", view: "view" };

/**
 * Which of a thread's queued messages go back to its draft, and what they give it: the member's own, in order, their
 * words one after another, their tags, comments and references. A message a draft cannot hold all of is left in the
 * queue: one that carries a view's events (choices made in a page), one that came in through a channel (`via`), and
 * one that carries files (`attachments`), which would be lost with it.
 */
export function takeBackOf(thread: string, queued: Row[]): { taken: Row[]; back: TakenBack } {
  const taken: Row[] = [];
  const words: string[] = [];
  const picks: string[] = [];
  const notes: PendingNote[] = [];
  const refs: PendingRef[] = [];
  const pastes: PasteWords[] = [];
  const named = new Map<string, string>();
  let dictated = false;
  for (const m of queued) {
    if (str((m.by as Row | undefined)?.kind) !== "member") continue;
    if (str(m.via) || ((m.attachments as unknown[] | undefined)?.length ?? 0) > 0) continue;
    const text = str(m.text);
    // Only a block the hub wrote is the member's comments and references: one a plain send carried is words.
    const a = mayCarryAttached(m) ? readAttached(text) : null;
    if (a && a.events.length) continue;
    taken.push(m);
    const spoken = readDictationSignature(a ? a.words : text);
    if (spoken.dictated) dictated = true;
    // A long paste comes back as its chip, never as the marks its words were sent between.
    const read = mayCarryInline(m) ? sentPastesAsTokens(spoken.text, named) : { text: spoken.text, pastes: [] };
    for (const p of read.pastes) if (!pastes.some((x) => x.id === p.id)) pastes.push(p);
    const said = read.text.trim();
    if (said) words.push(said);
    for (const t of (m.mentions as Row[] | undefined) ?? []) {
      const key = pickOf(t);
      if (!picks.includes(key)) picks.push(key);
    }
    for (const n of a?.notes ?? []) notes.push({ ...n, id: noteId() });
    for (const r of a?.refs ?? []) {
      const kind = REF_KIND[r.kind];
      if (kind && !refs.some((x) => x.kind === kind && x.id === r.id)) refs.push({ kind, id: r.id, title: r.title });
    }
  }
  return { taken, back: { thread, words: words.join("\n\n"), picks, notes, refs, ...(dictated ? { dictated } : {}), ...(pastes.length ? { pastes } : {}) } };
}

const [given, setGiven] = createSignal<TakenBack | null>(null, { ownedWrite: true });

/** Hands words taken back from `back.thread`'s queue to its composer. */
export function giveBack(back: TakenBack): void {
  setGiven(back);
}

/** What waits to be put in a composer's draft, until that composer has it. */
export const givenBack = given;

/** The composer has it. */
export function tookBack(): void {
  setGiven(null);
}
