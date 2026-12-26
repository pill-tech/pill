// Smart Paste (waves/active #45451, owner round 1): words pasted into the composer longer than a screen (more than 40
// lines) become a chip in the words where they were pasted (`[[pill:paste:<id>]]`, `composerModel.ts`), so a message
// reads "this is Log A: [chip] and this is Log B: [chip]". The words themselves are kept with the draft (`drafts.ts`,
// part `pastes`), opened and changed in their own editor (`PasteModal.tsx`), and put in place of each chip as the
// message goes, marked so the sent message draws the chip again (`pasteSend.ts`, `sentPaste.ts`). A reload, a moved
// draft and a refused send all keep them.

import { createSignal, runWithOwner } from "solid-js";
import { keepPart, onDraftsWiped, partOf } from "../drafts";
import { setPasteLabel } from "../attach/userText";
import { pasteChip, tokensIn } from "./composerModel";
import type { Chip } from "./composerModel";
import { forgetSentPastes, lineCount, normalizeLines, pasteLabel, sentPastes, writePastes } from "./sentPaste";
import type { PasteWords } from "./sentPaste";

/** More lines than this, pasted, become a chip: 41 lines and up. */
export const SMART_PASTE_LINE_THRESHOLD = 40;

/** A paste kept as a chip. */
export interface SmartPaste {
  id: string;
  /** The words as pasted (line ends made `\n`), or as changed since. */
  text: string;
  /** When it was pasted. */
  at: number;
}

// What a paste is called and how a sent one is written are read by the sent message too (`sentPaste.ts`): one copy.
export { detectPasteKind, lineCount, normalizeLines, pasteLabel, pasteMetrics, pastePreview, sizeWord } from "./sentPaste";
export type { PasteKind, SentPaste } from "./sentPaste";

/** Whether pasted words are long enough to be kept as a chip. */
export const isSmartPaste = (text: string): boolean => lineCount(text) > SMART_PASTE_LINE_THRESHOLD;

/** A paste's chip, for the composer's words. */
export const pasteChipFor = (p: Pick<SmartPaste, "id" | "text">): Chip => pasteChip(p.id, pasteLabel(p.text));

/** The pastes a message's words name, each once, in the order they stand. */
export function pasteIdsIn(text: string): string[] {
  const ids: string[] = [];
  for (const tok of tokensIn(text)) if (tok.t === "paste" && !ids.includes(tok.id)) ids.push(tok.id);
  return ids;
}

/**
 * Words with each paste's in place of its chip and nothing to say it was one (a snippet saved from them, what the secret
 * guard reads, a chip in a fenced block): each paste's words where it stands, set apart from the words around
 * it by a blank line (the spaces typed next to it go), so `Log A: [chip] and Log B: [chip]` reads `Log A:` / the log /
 * `and Log B:` / the log. A paste no chip names never goes; a chip whose paste is not held goes as nothing. `used`: the
 * pastes it carried, in order.
 */
export function expandInlinePastes(text: string, pastes: readonly SmartPaste[]): { text: string; used: SmartPaste[] } {
  const by = new Map(pastes.map((p) => [p.id, p]));
  const used: SmartPaste[] = [];
  let out = "";
  let at = 0;
  let after = false;
  // A chip whose paste is not held: nothing in its place, and one space where two would meet.
  let dropped = false;
  const words = (s: string) => {
    if (dropped) {
      if (/[^\S\n]$/.test(out)) s = s.replace(/^[^\S\n]+/, "");
      dropped = false;
    }
    if (after) {
      s = s.replace(/^[^\S\n]+/, "");
      if (s.trim()) s = `\n\n${s.replace(/^\n+/, "")}`;
      after = false;
    }
    out += s;
  };
  for (const tok of tokensIn(text)) {
    if (tok.t !== "paste") continue;
    words(text.slice(at, tok.start));
    at = tok.end;
    const p = by.get(tok.id);
    if (!p) {
      dropped = true;
      continue;
    }
    if (!used.includes(p)) used.push(p);
    out = out.replace(/[^\S\n]+$/, "");
    if (out.trim()) out = `${out.replace(/\n+$/, "")}\n\n`;
    out += normalizeLines(p.text).replace(/^\n+|\s+$/g, "");
    after = true;
  }
  words(text.slice(at));
  return { text: out.replace(/\s+$/, ""), used };
}

/**
 * The words a message sends: each paste's words in place of its chip, marked where they start and end, so the message
 * draws the chip again wherever it is read (`sentPaste.ts`) while an agent reads the words in place. As
 * `expandInlinePastes` for what goes (`used`, a chip whose paste is not held). A chip the reader would not find again (it
 * stands in a fenced block, whose every line is its own words) has the whole message go unmarked: a mark is never sent
 * that would be drawn as words.
 */
export function sendInlinePastes(text: string, pastes: readonly SmartPaste[]): { text: string; used: SmartPaste[] } {
  const plain = expandInlinePastes(text, pastes);
  if (!plain.used.length) return plain;
  const by = new Map(pastes.map((p) => [p.id, p]));
  const words = [""];
  const named: SmartPaste[] = [];
  let at = 0;
  const say = (s: string) => {
    const had = words[named.length] ?? "";
    // Where a chip went as nothing: one space where two would meet.
    words[named.length] = had + (/[^\S\n]$/.test(had) ? s.replace(/^[^\S\n]+/, "") : s);
  };
  for (const tok of tokensIn(text)) {
    if (tok.t !== "paste") continue;
    say(text.slice(at, tok.start));
    at = tok.end;
    const p = by.get(tok.id);
    if (p) named.push(p);
  }
  say(text.slice(at));
  const sent = writePastes(words, named, pasteId).trimEnd();
  return sentPastes(sent).length === named.length ? { text: sent, used: plain.used } : plain;
}

let made = 0;
/** A fresh paste id, unique on this page. */
export const pasteId = (): string => `sp_${Date.now().toString(36)}${(++made).toString(36)}${Math.random().toString(36).slice(2, 6)}`;

/**
 * Every paste this page has read or made, by id, whichever draft holds it now: what a chip is drawn with wherever it
 * stands, and what a chip copied from another composer, or given back by an undo, brings with it.
 */
const cache = new Map<string, SmartPaste>();
const [tick, setTick] = runWithOwner(null, () => createSignal(0, { ownedWrite: true }))!;
const remember = (items: readonly SmartPaste[]) => {
  for (const p of items) cache.set(p.id, p);
};
const keep = (key: string, items: SmartPaste[]) => {
  keepPart("pastes", key, items);
  remember(items);
  setTick((n) => n + 1);
};

/** A paste this page holds, by id; read in a tracked scope, it follows every change made here. */
export function pasteOf(id: string): SmartPaste | null {
  tick();
  return cache.get(id) ?? null;
}

/** What a chip of this paste is called, when this page holds it (the editor's codec, `makeCodec`). */
export function pasteInfo(id: string): { label: string } | null {
  const p = pasteOf(id);
  return p ? { label: pasteLabel(p.text) } : null;
}

// A draft's line, a queued message's strip: a paste's chip by its name, never its token.
setPasteLabel((id) => {
  const p = cache.get(id);
  return p ? pasteLabel(p.text) : "";
});

/** A draft's pastes, as kept; read in a tracked scope, it follows every change. */
export function pastesFor(key: string): SmartPaste[] {
  const items = partOf<SmartPaste>("pastes", key).filter((p) => p && typeof p.id === "string" && typeof p.text === "string");
  remember(items);
  return items;
}

/** A draft's pastes as the store says them now, changed here or not (another tab, an older copy put right by the drafts'
 *  journal): what this page holds of them follows, and each chip and editor drawn from them with it. */
export function takePastes(items: readonly SmartPaste[]): void {
  if (!items.length) return;
  remember(items);
  setTick((n) => n + 1);
}

/**
 * A sent message's pastes (`sentPastesAsTokens`) held by this page, so their chips are drawn, opened and sent again from
 * the words given back to a composer; the words to give it. A paste this page holds under the same id with other words (a
 * draft's, changed since) stays as it is: the message's gets an id of its own. `apart`: so does one with the same words (a
 * queued message being edited, whose pastes are changed and let go on their own).
 */
export function holdSentPastes(words: string, pastes: readonly PasteWords[] | undefined, apart = false): string {
  if (!pastes?.length) return words;
  const named = new Set(pasteIdsIn(words));
  const held: SmartPaste[] = [];
  let out = words;
  for (const p of pastes) {
    if (!named.has(p.id)) continue;
    const had = cache.get(p.id);
    const id = had && (apart || had.text !== p.text) ? pasteId() : p.id;
    if (id !== p.id) out = out.replaceAll(`[[pill:paste:${p.id}]]`, `[[pill:paste:${id}]]`);
    held.push({ id, text: p.text, at: had && id === p.id ? had.at : Date.now() });
  }
  takePastes(held);
  return out;
}

/**
 * The pastes `words` go with: the draft's own, and those its words name that only this page holds (words that look like a
 * secret while one is asked for keep nothing on the device, `Composer.tsx`'s `keepTyped`).
 */
export function pastesIn(key: string, words: string): SmartPaste[] {
  const now = pastesFor(key);
  const held = pasteIdsIn(words)
    .filter((id) => !now.some((p) => p.id === id))
    .map(pasteOf)
    .filter((p): p is SmartPaste => !!p);
  return held.length ? [...now, ...held] : now;
}

/** A draft the device keeps nothing of: its words as typed (a paste in them by its chip), and whether they were spoken. */
export interface HeldDraft {
  words: string;
  dictated: boolean;
}

/**
 * The drafts whose words look like a secret while one is asked for in their thread, by draft key. In this page's memory
 * alone, never written to a store or the drafts' journal: leaving the thread and coming back gives them back, a reload
 * does not, nor signing out in any tab.
 */
const heldDrafts = new Map<string, HeldDraft>();

// This device signed out, here or in another tab: nothing of any draft stays in this page's memory either.
onDraftsWiped(() => {
  heldDrafts.clear();
  cache.clear();
  forgetSentPastes();
  setTick((n) => n + 1);
});

export const heldDraft = (key: string): HeldDraft | null => heldDrafts.get(key) ?? null;

/** Holds a draft's words in this page's memory; blank ones let go of what was held (sent, moved, or kept as any draft). */
export function holdDraft(key: string, words: string, dictated = false): void {
  if (words.trim()) heldDrafts.set(key, { words, dictated });
  else heldDrafts.delete(key);
}

/** A paste this page alone holds, kept with no draft (one put in a queued message being edited). */
export function makePaste(text: string): SmartPaste {
  const p: SmartPaste = { id: pasteId(), text: normalizeLines(text), at: Date.now() };
  takePastes([p]);
  return p;
}

/** A paste kept with the draft under `key`, after any there; the paste made. */
export function addPaste(key: string, text: string): SmartPaste {
  const p: SmartPaste = { id: pasteId(), text: normalizeLines(text), at: Date.now() };
  keep(key, [...pastesFor(key), p]);
  return p;
}

export function changePaste(key: string, id: string, text: string): void {
  keep(key, pastesFor(key).map((p) => (p.id === id ? { ...p, text: normalizeLines(text) } : p)));
}

/** Takes one paste off the draft (this page still holds it, for an undo); it and where it stood. */
export function dropPaste(key: string, id: string): { paste: SmartPaste; at: number } | null {
  const now = pastesFor(key);
  const at = now.findIndex((p) => p.id === id);
  if (at < 0) return null;
  keep(key, now.filter((p) => p.id !== id));
  return { paste: now[at]!, at };
}

/** Puts a paste taken off back where it stood (an undo); never twice. */
export function putPasteBack(key: string, paste: SmartPaste, at: number): void {
  const now = pastesFor(key);
  if (now.some((p) => p.id === paste.id)) return;
  const next = [...now];
  next.splice(Math.max(0, Math.min(at, next.length)), 0, paste);
  keep(key, next);
}

/**
 * The draft's pastes let go (a send). `forget`: and this page's copy of them too, once nothing can bring their chips back
 * (a send whose Edit back never comes): their words are not held in memory for the page's life.
 */
export function clearPastes(key: string, opts: { forget?: boolean } = {}): void {
  const now = pastesFor(key);
  if (!now.length) return;
  keep(key, []);
  if (opts.forget) forget(now);
}

/** This page's copy of pastes no draft holds any more, let go (`clearPastes`, `pruneOrphanPastes`): never one a held draft
 *  names (its chip copied into the words sent), which has no other. */
function forget(pastes: readonly SmartPaste[]): void {
  const held = new Set([...heldDrafts.values()].flatMap((d) => pasteIdsIn(d.words)));
  for (const p of pastes) if (!held.has(p.id)) cache.delete(p.id);
  setTick((n) => n + 1);
}

/** This page's copy of the pastes `words` name and `still` does not, let go: those no draft kept (`pastesIn`) too. */
export function forgetPastes(words: string, still = ""): void {
  const named = new Set(pasteIdsIn(still));
  const gone = pasteIdsIn(words).filter((id) => !named.has(id) && cache.has(id));
  if (gone.length) forget(gone.map((id) => cache.get(id)!));
}

/** A refused message's pastes, back in its draft ahead of any added since. */
export function restorePastes(key: string, pastes: readonly SmartPaste[]): void {
  if (!pastes.length) return;
  const now = pastesFor(key);
  keep(key, [...pastes.filter((p) => !now.some((n) => n.id === p.id)), ...now]);
}

/**
 * The draft's pastes that its words name and it does not hold yet (a chip copied in from another composer, one given
 * back by an undo or an Edit): held now, from what this page holds of them.
 */
export function ensurePastesInDraft(key: string, words: string): void {
  const now = pastesFor(key);
  const missing = pasteIdsIn(words)
    .filter((id) => !now.some((p) => p.id === id))
    .map((id) => cache.get(id))
    .filter((p): p is SmartPaste => !!p);
  if (missing.length) keep(key, [...now, ...missing]);
}

/**
 * The draft's pastes no chip in its words names any more, let go (as a draft is opened, or after a send). `forget`: this
 * page's copy of them too (a send that landed, words moved to a secret field).
 */
export function pruneOrphanPastes(key: string, words: string, opts: { forget?: boolean } = {}): void {
  const now = pastesFor(key);
  if (!now.length) return;
  const named = new Set(pasteIdsIn(words));
  const kept = now.filter((p) => named.has(p.id));
  if (kept.length === now.length) return;
  keep(key, kept);
  if (opts.forget) forget(now.filter((p) => !named.has(p.id)));
}
