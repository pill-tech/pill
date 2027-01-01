// Unsent drafts, kept on the device (`localStorage`) so a tab switch, a
// reload, or closing and opening the browser or the installed app gives them
// back: one per thread's composer and per place a new thread is started from
// (`new:home`, `new:<project>`). A draft is its words and what waits with
// them: citations (`thread/cites.ts`), and comments and references
// (`attach/batch.ts`). Where the hub keeps drafts for every device of the
// member's (`synced_drafts`), `draftSync.ts` carries them there and back; what
// is here is always this device's own copy, written first.
//
// Every change is written at once and counted in a signal of its own key, so
// the sidebar's Draft marks follow each keystroke while a reader of a draft's
// comments (a diff drawing them under its lines) is not woken by its words;
// another tab of this client changing a draft (the `storage` event) is
// counted too, and the device's store is read again when the page comes back
// (from the back-forward cache, or shown again after another tab wrote).
//
// WebKit may start the page on an older copy of `localStorage` than the one last written, a draft thrown away back in
// it; a store that is full keeps nothing more. Every write is numbered and journaled (`draftJournal.ts`), and as the page
// starts or comes back, a copy behind what is known is put right (`reconcile`): what was thrown away goes, what was
// typed since is given back.

import { createSignal, runWithOwner, type Accessor, type Setter } from "solid-js";
import { entityOf, resolveIds, titleNow } from "./attach/entities";
import { carriedLabel, gistOf } from "./attach/userText";
import type { Carried } from "./attach/userText";
import { fingerprint, hasJournal, journal, journalWipe, journalWiped, pruneJournal, readJournal, type DraftRecord } from "./draftJournal";
import { t } from "./i18n/t";
import { clearAllSnippets } from "./thread/slash/snippets";

const WORDS = "pill:draft:";
const CITES = "pill:cites:";
const NOTES = "pill:notes:";
const REFS = "pill:refs:";
/** Long pastes kept as inline chips in the composer's words (`thread/smartPaste.ts`). */
const PASTES = "pill:pastes:";
/** A draft whose words were spoken (`dictation/signature.ts`): signed as dictated when it is sent. */
const DICTATED = "pill:dictated:";

/** What a draft holds besides its words, each a list kept under its own prefix. */
export type DraftPart = "cites" | "notes" | "refs" | "pastes";
const PART: Record<DraftPart, string> = { cites: CITES, notes: NOTES, refs: REFS, pastes: PASTES };
// The pastes first: a draft moved has them where it goes before another tab reads the words that name them.
const PREFIXES = [PASTES, WORDS, CITES, NOTES, REFS, DICTATED];
const isDraftName = (name: string) => PREFIXES.some((p) => name.startsWith(p));
/** The number of the last write this copy of the store holds: behind the journal's, the copy is an older one. */
const GEN_KEY = "pill:drafts:gen";
/** When the last write was made, in any tab. As long whatever the time, so a full store takes it too. */
const AT_KEY = "pill:drafts:at";
/** Kept once a draft is written, or every one thrown away, with the journal not read (`Unread`). */
const UNREAD_KEY = "pill:drafts:unread";
/** What `draftSync.ts` keeps of what the hub holds, every name of it: it goes with the drafts as this device signs out. */
export const SYNC_NAMES = "pill:draftsync";

/** What was read or written, so a list's rows keep one array while it is unchanged. */
const cache = new Map<string, string | null>();
const parsed = new Map<string, { raw: string; items: unknown[] }>();

/** One count a kept key, made when first read or written; and one for the whole store, read again. */
const versions = new Map<string, [Accessor<number>, Setter<number>]>();
const [all, setAll] = createSignal(0, { ownedWrite: true });
function versionOf(name: string): [Accessor<number>, Setter<number>] {
  let v = versions.get(name);
  if (!v) {
    // Not the reader's: a count outlives the screen that first read it.
    v = runWithOwner(null, () => createSignal(0, { ownedWrite: true }))!;
    versions.set(name, v);
  }
  return v;
}
/** Read in a tracked scope, wakes it when `name` changes (or the whole store is read again). */
const track = (name: string) => (all(), versionOf(name)[0]());
const bump = (name: string) => versionOf(name)[1]((v) => v + 1);
/** Every kept key read again from the store: another tab may have written while this page was away, or just now, its
 *  `storage` event still to come. Where the store is behind what this page knows, that stands, before any reader wakes:
 *  a composer never follows an older copy. */
export function rereadDrafts(): void {
  // `parsed` stays: a list read again unchanged keeps its array, so what draws it is not drawn again.
  cache.clear();
  holdKnown(Math.min(owedGen ?? Infinity, readGen()));
  setAll((v) => v + 1);
}

/** Holds what this page knows wherever the store, its number being `at`, is behind it. */
function holdKnown(at: number): void {
  const said = readUnread();
  for (const [name, r] of known) {
    const raw = rawAny(name);
    if (raw === r.value || isLater(said, name, r)) continue;
    if (isBehind(name, r, raw, ageOf(said, name, at), memGen)) behind.add(name);
    // Removed, and the store numbered on since by another tab: not shown again before `reconcile` tells which it is.
    else if (!isRemoved(r, raw)) continue;
    cache.set(name, r.value);
  }
}

function store(kind: "localStorage" | "sessionStorage"): Storage | null {
  try {
    return globalThis[kind] ?? null;
  } catch {
    return null;
  }
}

function read(name: string): string | null {
  if (cache.has(name)) return cache.get(name)!;
  let got: string | null = null;
  try {
    got = store("localStorage")?.getItem(name) ?? null;
  } catch {
    got = null;
  }
  if (got === null) {
    // Kept for the tab's life before drafts were kept on the device: moved over once.
    try {
      const old = store("sessionStorage")?.getItem(name) ?? null;
      if (old !== null) {
        got = old;
        try {
          store("localStorage")?.setItem(name, old);
          store("sessionStorage")?.removeItem(name);
        } catch {
          // Full or blocked: the tab's copy stays where it was.
        }
      }
    } catch {
      got = null;
    }
  }
  cache.set(name, got);
  return got;
}

function rawOf(kind: "localStorage" | "sessionStorage", name: string): string | null {
  try {
    return store(kind)?.getItem(name) ?? null;
  } catch {
    return null;
  }
}

/** What the device holds under `name`, as `read` finds it. */
const rawAny = (name: string) => rawOf("localStorage", name) ?? rawOf("sessionStorage", name);

/** Puts `value` in the device's store under `name`, or takes the name out of both (null). Says whether it did. */
function putRaw(name: string, value: string | null): boolean {
  let kept = true;
  if (value !== null)
    try {
      const s = store("localStorage");
      s?.setItem(name, value);
      kept = !!s;
    } catch {
      // Full or blocked: the draft is still on screen, and in the journal.
      kept = false;
    }
  for (const kind of value === null ? (["localStorage", "sessionStorage"] as const) : (["sessionStorage"] as const)) {
    try {
      store(kind)?.removeItem(name);
    } catch {
      // A blocked store holds nothing to drop.
    }
  }
  return value === null ? rawAny(name) === null : kept;
}

/** Has the other tabs hear that `name` was thrown away, where the store held nothing to take out: it went back to a copy
 *  without it, and a tab still holding the words would put them back. */
function tellGone(name: string): void {
  try {
    store("localStorage")?.setItem(name, "");
  } catch {
    // Full or blocked: they are not told.
    return;
  }
  putRaw(name, null);
}

/** Every draft's name either store holds. */
function rawNames(): Set<string> {
  const names = new Set<string>();
  for (const kind of ["localStorage", "sessionStorage"] as const) {
    try {
      const s = store(kind);
      for (let i = 0; s && i < s.length; i++) {
        const k = s.key(i);
        if (k && isDraftName(k)) names.add(k);
      }
    } catch {
      // A store the page may not read holds none.
    }
  }
  return names;
}

const asCount = (v: unknown) => (Number.isSafeInteger(v) && (v as number) > 0 ? (v as number) : 0);
const readGen = () => asCount(Number(rawOf("localStorage", GEN_KEY)));

/** The number this page last gave the store; -1 for none yet, which a store with no number (0) never is. */
let ownGen = -1;
function keepGen(gen: number): void {
  try {
    store("localStorage")?.setItem(GEN_KEY, String(gen));
    ownGen = gen;
  } catch {
    // Full or blocked: this copy reads as older than the journal, which puts it right.
  }
}

/** The highest write's number this page knows. */
let memGen = readGen();
const nextGen = () => (memGen = Math.max(memGen, readGen()) + 1);

/** When the last write the store says was made, 0 for not known. */
const storeAt = () => asCount(Number(rawOf("localStorage", AT_KEY)));
/** The latest write's time this page knows. */
let memAt = storeAt();
/** The latest write this page made, or was told the time of: the store's being later, one is still to be heard of. `memAt`
 *  does not tell, moved on as each write is heard. */
let toldAt = memAt;
/** The time now, after every write before it, in any tab, though the device's clock was set back since. */
const timeNow = () => Math.max(Date.now(), memAt + 1, storeAt() + 1);
/** The time of a write made now. */
function nextAt(): number {
  toldAt = memAt = timeNow();
  try {
    store("localStorage")?.setItem(AT_KEY, String(memAt));
  } catch {
    // Full or blocked: the clock is all there is to go by.
  }
  return memAt;
}

/** What the device keeps while the journal is not read, over reloads, for once it is: the number of the copy the store was
 *  then, and each name written since, with when. The store's number, counted on from an older copy, says nothing of the
 *  others: they are as old as that copy. */
interface Unread {
  gen: number;
  names: Map<string, number>;
  /** The names put back in a copy older than their words, when those were written not known: the number of the copy they
   *  were found in. */
  found: Map<string, number>;
  /** When every draft was thrown away, 0 for not: what the journal has from before then is gone, though it was not told. */
  wiped: number;
  /** The number it was written as. */
  wipedGen: number;
}
/** The most drafts whose names are kept; past it nothing is, and the store's number is gone by. A draft thrown away is all
 *  of its names. */
const UNREAD_MOST = 200;
const draftsIn = (u: Unread) => new Set([...u.names.keys(), ...u.found.keys()].map((n) => n.slice(PREFIXES.find((p) => n.startsWith(p))?.length ?? 0))).size;

const unreadFrom = (gen: number, names: [string, number][] = []): Unread => ({ gen, names: new Map(names), found: new Map(), wiped: 0, wipedGen: 0 });

const readUnread = () => parseUnread(rawOf("localStorage", UNREAD_KEY));

function parseUnread(raw: string | null): Unread | null {
  try {
    const got = JSON.parse(raw ?? "null") as { gen?: unknown; names?: unknown; found?: unknown; wiped?: unknown; wipedGen?: unknown } | null;
    if (!got || !Array.isArray(got.names)) return null;
    const counts = (of: unknown) =>
      new Map((Array.isArray(of) ? of : []).filter((n): n is [string, unknown] => Array.isArray(n) && typeof n[0] === "string").map(([name, n]) => [name, asCount(n)]));
    return { gen: asCount(got.gen), names: counts(got.names), found: counts(got.found), wiped: asCount(got.wiped), wipedGen: asCount(got.wipedGen) };
  } catch {
    return null;
  }
}

/** Takes in what the device keeps of it now, another tab's names too. */
function mergeUnread(): Unread | null {
  const kept = readUnread();
  if (!kept) return null;
  unread ??= unreadFrom(kept.gen);
  unread.gen = Math.min(unread.gen, kept.gen);
  takeWiped(unread, kept);
  for (const [name, at] of kept.names) unread.names.set(name, Math.max(at, unread.names.get(name) ?? 0));
  for (const [name, gen] of kept.found) unread.found.set(name, Math.max(gen, unread.found.get(name) ?? 0));
  return kept;
}

/** Every draft thrown away as `other` says, where that is the later. */
function takeWiped(u: Unread, other: Unread): void {
  if (other.wiped > u.wiped) [u.wiped, u.wipedGen] = [other.wiped, other.wipedGen];
}

function sayWritten(u: Unread, name: string, at: number): void {
  u.names.set(name, at);
  u.found.delete(name);
}

/** When `name` was last written as `u` says, thrown away with every draft too; undefined where it says nothing. */
const saidAt = (u: Unread | null, name: string) => (u && Math.max(u.names.get(name) ?? 0, u.wiped)) || undefined;

/** Whether `u`, kept beside the store's words, says they were written after the last of `name` this page knows. */
const isLater = (u: Unread | null, name: string, r: Written) => (saidAt(u, name) ?? 0) > (r.at || r.seen || 0);

/** The number of the copy the store's word on `name` is from, the store's own being `at`. Counted on from an older copy, that
 *  says nothing of a name `u` does not say was written since: it may have come up to a later write's by chance. */
const ageOf = (u: Unread | null, name: string, at: number) => (u && saidAt(u, name) === undefined ? Math.min(at, Math.max(u.gen, u.found.get(name) ?? 0)) : at);

/** Keeps it on the device, or nothing where there is no room for it: a name written and not said would be put back as it
 *  was. */
function keepUnread(u = unread): void {
  if (!u) return;
  try {
    const { gen, names, found, wiped, wipedGen } = u;
    if (draftsIn(u) > UNREAD_MOST) return dropUnread();
    const more = { ...(found.size ? { found: [...found] } : {}), ...(wiped ? { wiped, wipedGen } : {}) };
    store("localStorage")?.setItem(UNREAD_KEY, JSON.stringify({ gen, names: [...names], ...more }));
  } catch {
    dropUnread();
  }
}

/** `putRaw`, and with the journal not read, `name` said to be written, at `at`: before it is, and still so only if it was. */
function putNoted(name: string, value: string | null, at: number): boolean {
  if (!unread) return putRaw(name, value);
  const was = unread.names.get(name);
  const found = unread.found.get(name);
  sayWritten(unread, name, at);
  keepUnread();
  let kept = putRaw(name, value);
  if (!kept && rawOf("localStorage", UNREAD_KEY) !== null) {
    // The member's words before what is said of them.
    dropUnread();
    kept = putRaw(name, value);
  }
  // Not written after all: what the store holds is as old as it was.
  if (!kept && was === undefined) unread.names.delete(name);
  else if (!kept) unread.names.set(name, was!);
  if (!kept && found !== undefined) unread.found.set(name, found);
  // Dropped for want of room: there may be some now.
  if ((!kept || value === null) && rawOf("localStorage", UNREAD_KEY) === null) keepUnread();
  return kept;
}

/** Whether this copy of the store was looked through before: what is found changed in it from then on was written since. */
let looked = false;
/** The store's number as this page last saw it. It only goes up: lower, the store went back to an older copy. */
let seenGen = readGen();

/** Where the store went back to an older copy under this page, the journal not read: what this page knows is put right in
 *  it, and only the names whose words are there again count as written since, beside those the copy itself says. `but`: the
 *  name about to be written. */
function mendUnread(but?: string): void {
  const at = readGen();
  const wentBack = at < seenGen;
  seenGen = at;
  if (!unread || !wentBack) return;
  // What this page did not know of is the older copy's, not written since.
  looked = false;
  const was = unread;
  const said = readUnread();
  unread = { ...was, gen: Math.min(was.gen, at), names: new Map(said?.names), found: new Map(said?.found) };
  if (said) takeWiped(unread, said);
  // Every draft was thrown away since that copy: the ones in it that this page never saw go too.
  const again = was.wiped > (said?.wiped ?? 0) ? rawNames() : [];
  // Its last write was made before then: so was all it holds, whatever number it has come up to.
  const last = storeAt();
  const allGone = last > 0 && last < unread.wiped;
  for (const name of new Set([...was.names.keys(), ...known.keys(), ...again])) {
    if (name === but) continue;
    const r = known.get(name);
    if ((!r || (allGone && r.value === null && rawAny(name) !== null)) && unread.wiped > (saidAt(said, name) ?? 0)) putRight(name, null, unread.wiped);
    // Written since by another tab, that counts from the older copy.
    if (r && isLater(said, name, r)) continue;
    const raw = rawAny(name);
    const wrote = r?.at || was.names.get(name);
    if (r && raw !== r.value && isBehind(name, r, raw, ageOf(said, name, at), memGen)) {
      // When the older words were written says nothing of these.
      unread.names.delete(name);
      putRight(name, r.value, wrote || undefined);
    }
    if (rawAny(name) !== (r?.value ?? null)) continue;
    if (wrote) sayWritten(unread, name, Math.max(wrote, unread.names.get(name) ?? 0));
    // With no time known it was only found in the store, not written since: said to be as old as the copy it was found in.
    else if (r && r.gen > unread.gen && !unread.names.has(name)) unread.found.set(name, r.gen);
  }
  keepUnread();
}

function dropUnread(): void {
  try {
    store("localStorage")?.removeItem(UNREAD_KEY);
  } catch {
    // A blocked store holds nothing to drop.
  }
}

/** A record; with `over`, one the store had no room for: what it held instead (`markOf`). Another tab, which had room for
 *  its own, may say the store is up to date: while it still holds that, it is not. */
interface Written extends DraftRecord {
  over?: string;
  /** When it was found in the store, or heard of, where `at` is 0: written by then. */
  seen?: number;
  /** `seen` is when the tab that wrote it says it did, not when this one found it. */
  dated?: boolean;
}
const markOf = (raw: string | null) => (raw === null ? "" : fingerprint(raw));

/**
 * What was last known of each name: written on this page, read from the journal, or said by another tab. The store is
 * held to it when the page comes back.
 */
const known = new Map<string, Written>();
/** The names whose copy in the store is behind what is known: the store was full, or went back to an older copy. While
 *  there are any the store is not numbered as the newest, so a page started on it still puts them right. */
const behind = new Set<string>();

/** The names written here, or by another tab, before the journal was first read, or since the store went back (`astray`):
 *  later than all it holds, whatever their numbers say (they may count from an older copy). */
const early = new Set<string>();

/** Whether `raw` is the very words `r` says were removed. */
const isRemoved = (r: Written, raw: string | null) => r.value === null && raw !== null && !!r.cleared?.includes(fingerprint(raw));

/** Whether the store's `raw` is behind `r`, its number being `at`: never written, from before it, or the very words
 *  removed. Any other is a later write (another tab's, an older version of the app's), which stands; so do the words
 *  removed where the store's number is past `top`, the last write accounted for: they were written again since. */
const isBehind = (name: string, r: Written, raw: string | null, at: number, top: number) =>
  behind.has(name) || at < r.gen || r.over === markOf(raw) || (at <= top && isRemoved(r, raw));

/** Says the store holds every write up to the last, if it does. `was`: the last before the one just made. A store numbered
 *  before that went back to an older copy under this page, and is looked through first. */
function stamp(was = memGen): void {
  if (behind.size) return void (seenGen = readGen());
  const at = readGen();
  if (at < was) holdKnown(at);
  // From before every draft was thrown away, and holding one this page never saw: not numbered, so `reconcile` or the next
  // start takes it out. Which it is, that or one just written by another tab, only the journal tells.
  if (at < Math.min(was, out.gen) && [...rawNames()].some((name) => !known.has(name))) return void (seenGen = at);
  if (!behind.size && at < memGen) {
    // The older copy may still say it is as old as it was: up to date but for the names it says, by this page's own journal.
    const said = at < was && wipedGen !== null ? readUnread() : null;
    if (said && said.gen < was) keepUnread({ ...said, gen: was });
    keepGen(memGen);
  }
  seenGen = readGen();
}

/** Notes how a write to the store went, and says so. */
function noteKept(name: string, kept: boolean): boolean {
  if (kept) behind.delete(name);
  else behind.add(name);
  return kept;
}

/** Numbers a write just made to the store and journals it. The store is numbered once it holds the write, and only then: a
 *  copy cut off between the two, or that had no room, says it is older than it is, never newer. */
function noteWrite(name: string, value: string | null, kept: boolean, dropped?: (string | null | undefined)[]): void {
  const was = memGen;
  const hadOver = known.get(name)?.over !== undefined;
  const r = record(name, value, nextGen(), dropped);
  if (!kept) r.over = markOf(rawAny(name));
  stamp(was);
  // The store has room again: the journal hears at once that it is no longer behind, or cut off now, the longer words come back.
  journal(r, kept && hadOver);
}

/** The number of the last time this device signed out, as this page knows; 0 for never. */
const outGen = () => Math.max(out.gen, wipedGen ?? 0);
/** How many of `r.cleared`, its first, went with a sign-out or before it. */
const pastIn = (r: Written) => (r.gen <= outGen() ? (r.cleared?.length ?? 0) : (r.past ?? 0));
/** Whether nothing was thrown away under `r`'s name but by this device signing out: no word of the member's on the draft,
 *  which the hub and their other devices keep. */
const wentWithAll = (r: Written) => r.value === null && (r.gen <= outGen() || (!!r.cleared && pastIn(r) === r.cleared.length));

/** The most values thrown away under one name that are known again. */
const CLEARED_MOST = 16;

function record(name: string, value: string | null, gen: number, dropped: (string | null | undefined)[] = [], at = nextAt()): Written {
  const had = known.get(name);
  const cleared = new Set(had?.cleared);
  const before = new Set(had?.cleared?.slice(0, pastIn(had)));
  for (const v of dropped) {
    if (!v) continue;
    const f = fingerprint(v);
    cleared.delete(f);
    cleared.add(f);
    before.delete(f);
  }
  const kept = [...cleared].slice(-CLEARED_MOST);
  const past = kept.filter((f) => before.has(f)).length;
  const r: Written = { name, value, gen, at, ...(kept.length ? { cleared: kept } : {}), ...(past ? { past } : {}) };
  known.set(name, r);
  if (wipedGen === null) early.add(name);
  return r;
}

/** The store's own word on `name` taken as the last known, at the number the store says. Not journaled: whoever wrote it did,
 *  and when is theirs to say (`at` 0). */
function adopt(name: string, raw: string | null, gen: number): void {
  behind.delete(name);
  const wasEarly = early.has(name);
  record(name, raw, gen, raw === null ? [known.get(name)?.value] : [], 0).seen = timeNow();
  if (!wasEarly) early.delete(name);
}

/** The store went back to an older copy under this page, its journal read before: what is written or heard of until it is read
 *  again counts from that copy, and is later than all the journal holds. */
let astray = false;
/** Has the store looked through again where it went back since this page last saw it: by its number alone, the next write
 *  would say it is up to date. */
function noticeBack(): void {
  if (!astray && wipedGen !== null && hasJournal() && readGen() < seenGen) void reconcile();
}

/** When another tab last wrote what changed nothing here, no name heard with it: the very words the store held, say. */
let unnamedAt = 0;
/** Before this page says when each name was written: one only heard of, where the store holds something else, is back from an
 *  older copy, and is said no later than the write heard of was made. `unread` has when that was heard, which is later.
 *  Not where the store may be the newer: `kept`, its own list, says the name written then or since (two windows can write at
 *  one moment), or its last write is one this page has yet to hear of. */
function dateHeard(u: Unread, kept: Unread | null): void {
  if (storeAt() > toldAt) return;
  for (const [name, at] of u.names) {
    const r = known.get(name);
    if (!r || r.at || !r.dated || at <= r.seen! || unnamedAt > r.seen! || (kept?.names.get(name) ?? 0) >= r.seen!) continue;
    if (rawAny(name) !== r.value) u.names.set(name, r.seen!);
  }
}

/** Puts the member's own write in the store. */
function putMember(name: string, value: string | null): boolean {
  noticeBack();
  mendUnread(name);
  const kept = mergeUnread();
  if (unread) dateHeard(unread, kept);
  return putNoted(name, value, timeNow());
}

const keptFns = new Set<(key: string, began: boolean) => void>();
/** Set while a draft is written as the hub has it, or moved whole: no change of the member's to tell of. */
let quiet = false;
/** `fn` is called each time a draft is changed on this page by the member, with its key: never for a change heard from
 *  another tab, put right from the journal, or taken from the hub (`putDraft`). `began`: it held nothing before. The
 *  returned call lets it go. */
export function onDraftKept(fn: (key: string, began: boolean) => void): () => void {
  keptFns.add(fn);
  return () => void keptFns.delete(fn);
}
const keyOf = (name: string) => name.slice(PREFIXES.find((p) => name.startsWith(p))?.length ?? 0);
function tellKept(name: string, began = false): void {
  if (!quiet) for (const fn of [...keptFns]) fn(keyOf(name), began);
}
/** Whether nothing of the draft under `key` is kept, but for a paste no chip names. */
const isBare = (key: string) => [WORDS, CITES, NOTES, REFS].every((p) => read(p + key) === null);

/** Keeps `value` under `name`, or drops it (null). `asked`: the member threw it away, journaled whatever is held here. */
function write(name: string, value: string | null, asked = false): void {
  if (value === null) return drop(name, asked);
  // Shown from an older copy put back since, what this page knows is later, thrown away too: words typed as that copy has
  // them are news.
  if (read(name) === value && (!known.has(name) || known.get(name)!.value === value)) return;
  const began = !quiet && isBare(keyOf(name));
  cache.set(name, value);
  noteWrite(name, value, noteKept(name, putMember(name, value)));
  bump(name);
  tellKept(name, began);
}

/** Drops what is kept under `name`, whatever this page remembers of it: the stores themselves are looked at. */
function drop(name: string, asked: boolean): void {
  const held = [rawOf("sessionStorage", name), rawOf("localStorage", name), cache.get(name)].filter((v) => v != null);
  cache.set(name, null);
  if (!held.length && !asked && (known.get(name)?.value ?? null) === null) return;
  const unheard = rawOf("localStorage", name) === null && (held.length > 0 || (known.get(name)?.value ?? null) !== null);
  noteWrite(name, null, noteKept(name, putMember(name, null)), held);
  if (unheard) tellGone(name);
  if (held.length) bump(name);
  tellKept(name);
}

const TOMB_MS = 30 * 24 * 60 * 60_000;
const TOMBS_MOST = 500;

/** The number of the copy still to be put right: the page's own writes, made while the journal is read, are not in it. */
let owedGen: number | null = null;
/** What this page knows of `Unread`: kept by the page before it, by another tab, or since its own first look, until one
 *  succeeds here: another tab may drop what the device keeps for want of room alone. */
let unread = readUnread();
/** Counts each time every draft was thrown away: a journal read before then says nothing of what is held now. */
let wipes = 0;
/** The number of the last time every draft was thrown away, as this page knows; null until the journal was read. */
let wipedGen: number | null = null;
/** The last time every draft was thrown away, in any tab, as this page knows, the journal read or not: its number, and when.
 *  0 for never. */
let out = { gen: unread?.wipedGen ?? 0, at: unread?.wiped ?? 0 };
function knowOut(at: number, gen: number): void {
  if (at > out.at) out = { gen, at };
  // What is written here from now on is later, though the clock was set back.
  memAt = Math.max(memAt, at);
}
knowOut(out.at, out.gen);

const wipedFns = new Set<() => void>();
/** `fn` is called each time every draft is thrown away (this device signed out), here or in another tab: for what a page
 *  holds of drafts in its own memory. The returned call lets it go. */
export function onDraftsWiped(fn: () => void): () => void {
  wipedFns.add(fn);
  return () => void wipedFns.delete(fn);
}
const tellWiped = () => wipedFns.forEach((fn) => fn());

/** Makes `value` what is held under `name`: in the store, or on this page alone where the store will not have it.
 *  `at`: when it was written, said too where there is no journal to say it. */
function putRight(name: string, value: string | null, at?: number): void {
  noteKept(name, at === undefined ? putRaw(name, value) : putNoted(name, value, at));
  if (cache.has(name) && cache.get(name) === value) return;
  cache.set(name, value);
  bump(name);
}

/** Puts the device's copy right where it is behind the journal or this page. What it journals goes at once: later, it could
 *  follow every draft being thrown away in another tab, and bring one back. */
async function reconcile(): Promise<void> {
  owedGen = Math.min(owedGen ?? Infinity, readGen());
  if (wipedGen !== null && readGen() < seenGen) astray = true;
  const owedAt = storeAt();
  const before = wipes;
  const from = memGen;
  // Before the look, not once it failed: one may never be answered.
  if (wipedGen === null) unread ??= unreadFrom(owedGen, [...early].map((name) => [name, known.get(name)?.at || nextAt()]));
  // None to be had: what this page knows is all there is to go by.
  const got = await readJournal();
  if (before !== wipes) return reconcile();
  const lsGen = owedGen ?? readGen();
  owedGen = null;
  const first = wipedGen === null;
  if (!got) mendUnread();
  const own = unread && { gen: unread.gen, names: new Map(unread.names) };
  const kept = mergeUnread();
  // What is said beside the store's words: this page's own list may be of a newer copy than the store went back to. With no
  // journal that was seen to above, and the device may have had no room for it.
  const said = kept ?? (got ? null : unread);
  // The last write accounted for: at first this page knows of none but what the journal says. With no journal, the very
  // words removed, in a store numbered past what this page knows, may be another tab's, written again: they stand.
  const top = !got ? from : first ? got.gen : Math.max(got.gen, from);
  memGen = Math.max(memGen, got?.gen ?? 0, readGen());
  // Written before the journal was read, numbered from an older copy: numbered again, after all it holds. Only what the
  // store still says: another tab may have written the name since.
  if (got && (first || astray) && Math.min(unread?.gen ?? Infinity, lsGen) < got.gen)
    for (const name of early) {
      const r = known.get(name);
      if (!r || r.gen > got.gen) continue;
      if (behind.has(name) || rawAny(name) === r.value) journal(record(name, r.value, ++memGen), true);
      else adopt(name, rawAny(name), ++memGen);
    }
  // Written by a page the journal was not read on, this one's before it or another tab: the journal was never told, and is
  // now, unless a later write of the name is known.
  const told = new Map(kept?.names);
  if (got && unread) {
    // Every draft thrown away, the journal told of it since: what was written before then says nothing of what is held now.
    if (unread.gen < got.clearedAllGen)
      for (const [name, wrote] of [...told]) if (wrote <= got.clearedAllAt) (told.delete(name), unread.names.delete(name));
    // Or never told: what it has from before then is written over, by what the store holds.
    for (const [name, r] of got.records) if (r.value !== null && r.at < unread.wiped && !told.has(name)) told.set(name, unread.wiped);
    if (unread.wiped > got.clearedAllAt) {
      journalWiped(unread.wipedGen, unread.wiped);
      // The store, put right by this page, is numbered no lower than that.
      memGen = Math.max(memGen, unread.wipedGen);
    }
  }
  if (got)
    for (const [name, wrote] of told) {
      const theirs = got.records.get(name);
      const r = known.get(name);
      if (early.has(name) || (r && ((r.gen > got.gen && r.at === wrote) || r.at > wrote)) || (theirs && theirs.at >= wrote)) continue;
      if (theirs && !(r && r.gen > theirs.gen)) known.set(name, theirs);
      const raw = rawAny(name);
      // Heard of from another tab, after all the journal has of it, and the store gone back to an older copy since: what was
      // heard is the later, unless the store's was written after that.
      const heard = r && !r.at && r.gen > (theirs?.gen ?? 0) && lsGen < r.gen && wrote <= (r.seen ?? 0);
      // Thrown away with every draft, and the store last written before that: what it holds is back from an older copy.
      const gone = wrote === unread?.wiped && !kept?.names.has(name) && owedAt > 0 && owedAt < wrote;
      const value = heard ? r.value : gone ? null : raw;
      behind.delete(name);
      if (value !== raw) putRight(name, value);
      // Told with when they were written, not now: words typed since, that the store had no room for, are later.
      const now = record(name, value, ++memGen, value === null ? [raw, theirs?.value] : [], (value === raw && wrote) || undefined);
      if (behind.has(name)) now.over = markOf(rawAny(name));
      if (gone && now.cleared) now.past = now.cleared.length;
      journal(now, true);
      early.delete(name);
    }
  // Every draft thrown away by another tab since the last look: what it left no word of is gone too, but for what was
  // written here while the journal was read.
  const wiped = !!got && wipedGen !== null && got.clearedAllGen > wipedGen;
  // While the store lacks a write it is not numbered, and tabs count apart, as they do once it went back: which is the later
  // is told by the time.
  const apart = behind.size > 0 || readGen() < from || astray;
  const later = (theirs: Written, r: Written) => (apart && r.at ? theirs.at > r.at : theirs.gen > r.gen);
  if (got) {
    wipedGen = Math.max(got.clearedAllGen, unread?.wipedGen ?? 0);
    // Not heard of as it was done (this page frozen, say).
    if (wiped && got.clearedAllAt > out.at) tellWiped();
    knowOut(got.clearedAllAt, got.clearedAllGen);
    if (unread) knowOut(unread.wiped, unread.wipedGen);
    early.clear();
    astray = false;
  }
  for (const name of new Set([...rawNames(), ...(got?.records.keys() ?? []), ...known.keys()])) {
    const theirs: Written | undefined = got?.records.get(name);
    let r = known.get(name);
    // With no journal to say so: never seen here, in a store last written before every draft was thrown away, and not since.
    // Said to be written in a copy numbered since then, it was: the clock was set back.
    const sinceOut = !!kept && kept.gen >= out.gen && kept.names.has(name);
    if (!got && !r && !sinceOut && owedAt > 0 && owedAt < out.at && (saidAt(said, name) ?? 0) <= out.at && rawAny(name) !== null) putRight(name, null);
    const raw = rawAny(name);
    if (theirs) memAt = Math.max(memAt, theirs.at);
    // As old as the copy the journal was last read beside, or written since: by a name said, or one changed since.
    const wrote = saidAt(unread, name);
    const since = wrote !== undefined && !(theirs && theirs.at >= wrote);
    const found = unread?.found.get(name) ?? 0;
    const at = unread && !since && (kept || !r || raw === r.value) ? Math.max(unread.gen, found) : lsGen;
    // Written after that, the journal not told yet, it is not lost.
    const survived = !!got && !!r && got.clearedAllAt > 0 && (r.at || r.seen || 0) > got.clearedAllAt;
    const lost = wiped && !!r && !survived && r.gen <= from && r.gen !== theirs?.gen;
    if (lost || (theirs && (!r || later(theirs, r)))) {
      // Another tab's, later than what this page knows.
      behind.delete(name);
      r = theirs;
      if (r) known.set(name, r);
      else known.delete(name);
    } else if (got && r?.at && r.gen > Math.max(theirs?.gen ?? 0, got.clearedAllGen) && (theirs || r.value !== null)) {
      // Written here and not in the journal, refused there or still on its way: told again, or the next start goes by the
      // one before it.
      journal(r, true);
    }
    // Written after every draft was thrown away, by its number or, that counted on from an older copy, by when it was.
    // When: as this page, the tab that wrote it or the journal says.
    const when = Math.max(r?.at ?? 0, r?.dated ? r.seen! : 0, raw !== null && theirs?.value === raw ? theirs.at : 0);
    const outlives = !!got && !!r && r.value !== null && (r.gen > got.clearedAllGen || (got.clearedAllAt > 0 && when > got.clearedAllAt));
    if (got && got.clearedAllGen > at && !outlives) {
      if (raw !== null || (cache.get(name) ?? null) !== null) putRight(name, null);
      if (r?.value !== null) record(name, null, got.clearedAllGen, [raw]);
    } else if (r && raw !== r.value && !(since && isLater(said, name, r)) && isBehind(name, r, raw, at, top)) {
      putRight(name, r.value, got ? undefined : r.at || nextAt());
      if (got && (r.over !== undefined) !== behind.has(name)) {
        // There was room after all, and what the store held instead says nothing any more; or there is none, and it does.
        if (behind.has(name)) r.over = markOf(rawAny(name));
        else delete r.over;
        journal(r, true);
      }
    } else {
      // Words removed, then written again, the journal never told: told now, or the next start would take them for removed.
      if (got && ((r && isRemoved(r, raw)) || (found && raw !== r?.value))) journal(record(name, raw, ++memGen), true);
      else if (!r || raw !== r.value) {
        // Written since by a tab whose journal may never be told: said to be as late as this copy, not when this page wrote
        // its own. Not now: in an older copy put back, the journal's later word stands. Another tab may say more: when it
        // wrote them, or how old the copy was before it wrote others.
        const theirsToSay = kept?.names.has(name) && kept.names.get(name) !== own?.names.get(name);
        if (!got && unread && looked && !theirsToSay && raw !== (r?.value ?? null)) unread.found.set(name, kept && kept.gen !== own?.gen ? kept.gen : lsGen);
        adopt(name, raw, at);
      }
      behind.delete(name);
      if (cache.has(name) && cache.get(name) !== raw) {
        cache.set(name, raw);
        bump(name);
      }
    }
  }
  stamp();
  looked = true;
  if (!got) return;
  unread = null;
  dropUnread();
  const tombs = [...got.records.values()].filter((r) => r.value === null).sort((a, b) => b.at - a.at);
  const old = Date.now() - TOMB_MS;
  pruneJournal(tombs.filter((r, i) => i >= TOMBS_MOST || r.at < old));
}

/** The first look through the store, as the page started. */
let putRightOnce: Promise<void> = Promise.resolve();
/** Once this device's copy was looked through against its journal, or there is none to read: before then, what the store
 *  holds may be an older copy. */
export const draftsPutRight = (): Promise<void> => putRightOnce;

/** Every draft thrown away in another tab, as it says beside the drafts: those it did not hold, the store gone back to a copy
 *  without them, are told of by nothing else, and this page would put them back. */
function hearOut(said: Unread | null): void {
  if (!said || said.wiped <= out.at) return;
  knowOut(said.wiped, said.wipedGen);
  if (unread) takeWiped(unread, said);
  for (const [name, r] of [...known]) {
    if (r.value === null || (r.at || r.seen || 0) > said.wiped || rawAny(name) !== null) continue;
    const wasEarly = early.has(name);
    behind.delete(name);
    record(name, null, said.wipedGen, [r.value], said.wiped);
    if (!wasEarly) early.delete(name);
    cache.delete(name);
    bump(name);
  }
  tellWiped();
}

/** The names just heard of from another tab, when they were written and their number still to come: it says those after the
 *  words, and each change is told of on its own. With each, whether it was said to be from before what this page knows. */
const undated = new Map<string, boolean>();

/** When another tab's last write was made: what was heard of it was written by then, and what is written here is later. */
function hearAt(at: number): void {
  if (!at) return;
  memAt = Math.max(memAt, at);
  toldAt = Math.max(toldAt, at);
  if (!undated.size) unnamedAt = at;
  for (const name of undated.keys()) {
    const r = known.get(name);
    if (r?.seen) [r.seen, r.dated] = [Math.min(r.seen, at), true];
    if (r && astray) early.add(name);
  }
}

/** The number of another tab's last write: what was heard of it is as new as that, the store too, unless this page has written
 *  over the number since. Lower than one seen before, the other tab counts from an older copy: it says nothing here. Nor does
 *  it of older words that tab put back, the store having room again: a new write's time is told before its number. */
function hearGen(gen: number): void {
  const back = gen < seenGen;
  const at = readGen();
  if (at >= gen || at !== ownGen) seenGen = Math.max(seenGen, gen);
  for (const [name, older] of undated) {
    const r = known.get(name);
    if (r && !r.at && !back && (r.dated || !older)) r.gen = Math.max(r.gen, gen);
  }
  undated.clear();
}

if (typeof window !== "undefined") {
  window.addEventListener("storage", (e) => {
    if (e.storageArea && e.storageArea !== store("localStorage")) return;
    if (e.key === null) {
      known.clear();
      behind.clear();
      return rereadDrafts();
    }
    if (e.key === UNREAD_KEY) {
      const said = parseUnread(e.newValue);
      // What is written here from now on is later than all it says, though the clock was set back.
      for (const at of said?.names.values() ?? []) memAt = Math.max(memAt, at);
      return hearOut(said);
    }
    if (e.key === AT_KEY) return hearAt(asCount(Number(e.newValue)));
    if (e.key === GEN_KEY) return hearGen(asCount(Number(e.newValue)));
    if (!isDraftName(e.key)) return;
    noticeBack();
    // The store is as new as that write, though this page did not make it: lower from now on, it went back.
    seenGen = Math.max(seenGen, readGen());
    // And what is written here from now on is later than it, though the store goes back and the clock was set back.
    memAt = Math.max(memAt, storeAt());
    // Written since, there: said here too, or this tab keeps what it knows without it once that tab had no room to.
    // What is written here from now on is later than that too, or signed out after the clock was set back, it would outlive it.
    if (unread) sayWritten(unread, e.key, (memAt = timeNow()));
    const raw = rawAny(e.key);
    // Told late, of a write this page has written over since; or of the same words.
    if (known.has(e.key) && known.get(e.key)!.value === raw) return void behind.delete(e.key);
    const had = known.get(e.key);
    const older = (saidAt(readUnread(), e.key) ?? Infinity) < Math.max(had?.at || had?.seen || 0, out.at);
    adopt(e.key, raw, readGen());
    // The store went back before this was heard of: what it holds is not what was written.
    const holds = e.newValue === raw;
    if (holds) undated.set(e.key, older);
    if (wipedGen === null) early.add(e.key);
    cache.delete(e.key);
    bump(e.key);
  });
  const back = () => {
    rereadDrafts();
    void reconcile();
  };
  // A page kept whole by the back-forward cache, or a tab shown again, may have missed another tab's writes.
  window.addEventListener("pageshow", (e) => e.persisted && back());
  document.addEventListener("visibilitychange", () => document.visibilityState === "visible" && back());
  putRightOnce = reconcile();
}

export function draftOf(key: string): string {
  track(WORDS + key);
  return read(WORDS + key) ?? "";
}

/** Keeps the words under `key`; empty or blank words drop it, and its dictated mark with it. */
export function keepDraft(key: string, words: string): void {
  write(WORDS + key, words.trim() ? words : null);
  if (!words.trim()) write(DICTATED + key, null);
}

/** Whether the draft under `key` was spoken (its words put in by dictation, and the mark not taken off since). */
export function dictatedOf(key: string): boolean {
  track(DICTATED + key);
  return read(DICTATED + key) === "1";
}

/** Marks the draft under `key` as spoken, or takes the mark off. */
export function keepDictated(key: string, on: boolean): void {
  write(DICTATED + key, on ? "1" : null);
}

/** One of a draft's lists (citations, comments, references), as kept. */
export function partOf<T>(part: DraftPart, key: string): T[] {
  const name = PART[part] + key;
  track(name);
  const raw = read(name);
  if (!raw) return [];
  const had = parsed.get(name);
  if (had && had.raw === raw) return had.items as T[];
  let items: unknown[] = [];
  try {
    const got = JSON.parse(raw) as unknown;
    items = Array.isArray(got) ? got : [];
  } catch {
    items = [];
  }
  parsed.set(name, { raw, items });
  return items as T[];
}

/** Keeps one of a draft's lists; none drops it. */
export function keepPart<T>(part: DraftPart, key: string, items: T[]): void {
  write(PART[part] + key, items.length ? JSON.stringify(items) : null);
}

/** The citations attached to a draft, kept as the words are. */
export function citesOf<T>(key: string): T[] {
  return partOf<T>("cites", key);
}

/** Keeps a draft's citations under `key`; none drops them. */
export function keepCites<T>(key: string, cites: T[]): void {
  keepPart("cites", key, cites);
}

/** A draft whole, as this device keeps it. */
export interface KeptDraft {
  words: string;
  dictated: boolean;
  cites: unknown[];
  notes: unknown[];
  refs: unknown[];
  pastes: unknown[];
}

/** The draft under `key` whole, as this device keeps it now; tracks nothing. */
export function keptDraft(key: string): KeptDraft {
  const list = (part: DraftPart): unknown[] => {
    try {
      const got = JSON.parse(read(PART[part] + key) ?? "[]") as unknown;
      return Array.isArray(got) ? got : [];
    } catch {
      return [];
    }
  };
  return { words: read(WORDS + key) ?? "", dictated: read(DICTATED + key) === "1", cites: list("cites"), notes: list("notes"), refs: list("refs"), pastes: list("pastes") };
}

/** Makes the draft under `key` what the hub has (`draftSync.ts`), or throws it away (null): kept, journaled and drawn as
 *  any write, but no change of the member's (`onDraftKept`). */
export function putDraft(key: string, d: KeptDraft | null): void {
  const was = quiet;
  quiet = true;
  try {
    const list = (items: unknown[] | undefined) => (items?.length ? JSON.stringify(items) : null);
    // The pastes first, as `PREFIXES` has them: the words that name them are read after.
    write(PASTES + key, list(d?.pastes));
    write(WORDS + key, d?.words.trim() ? d.words : null);
    write(CITES + key, list(d?.cites));
    write(NOTES + key, list(d?.notes));
    write(REFS + key, list(d?.refs));
    write(DICTATED + key, d?.dictated && d.words.trim() ? "1" : null);
  } finally {
    quiet = was;
  }
}

/** When this device last signed out, by its clock; 0 for never. What was kept of the hub before then says nothing now. */
export const signedOutAt = (): number => out.at;

/** When the draft under `key` was last written or thrown away on this device, by its clock; 0 for never, or not known.
 *  Signing out is neither. */
export function draftTime(key: string): number {
  let at = 0;
  for (const p of PREFIXES) {
    const r = known.get(p + key);
    // Only found in the store, when it was written not said: by the store's last write, whichever that was.
    if (r && !wentWithAll(r)) at = Math.max(at, r.at || (r.dated ? r.seen! : Math.min(r.seen ?? 0, storeAt() || Infinity)));
  }
  return at;
}

/** Whether the member threw away these very words under `key` on this device since it last signed out, as its journal
 *  knows: signing out threw away every one, and none of them is the hub's to let go of. */
export function threwAway(key: string, words: string): boolean {
  const r = known.get(WORDS + key);
  return !!words && !!r?.cleared?.slice(pastIn(r)).includes(fingerprint(words));
}

/** Whether the words kept under `key` are these very ones (as this page knows, or as the store has them, not heard of here
 *  yet), or were until they were thrown away. */
export const wasKept = (key: string, words: string): boolean => (!!words && (known.get(WORDS + key)?.value === words || rawAny(WORDS + key) === words)) || threwAway(key, words);

/** The keys of every draft this device holds anything of, or knows it threw away. */
export function draftKeys(): string[] {
  return [...new Set([...rawNames(), ...known.keys()].map(keyOf))];
}

/** Whether anything waits unsent under `key`: words, citations, comments or references (a long paste is a chip in the
 * words: its kept words alone, with no chip naming them, are no draft). */
export function hasDraft(key: string): boolean {
  return draftOf(key).trim().length > 0 || partOf("cites", key).length > 0 || partOf("notes", key).length > 0 || partOf("refs", key).length > 0;
}

/**
 * The threads with a draft waiting on this device (words, citations, comments or references kept under a thread's id):
 * what "Settle idle threads" never settles from under the member, whichever of them the device's copy holds.
 */
export function draftedThreads(): string[] {
  const l = store("localStorage");
  const keys = new Set<string>();
  try {
    for (let i = 0; l && i < l.length; i++) {
      const k = l.key(i);
      const prefix = k ? PREFIXES.find((p) => k.startsWith(p)) : undefined;
      if (k && prefix && k.startsWith(`${prefix}thr_`)) keys.add(k.slice(prefix.length));
    }
  } catch {
    // A store the page may not read holds no draft to keep.
  }
  return [...keys].filter((k) => hasDraft(k));
}

/** The words of a new thread's or discussion's draft, by the place it starts from. */
export function newDraftKey(project: string | null): string {
  return `new:${project ?? "home"}`;
}

/** What a draft's row says: its first line of words, and the files it carries (never a token or an id). */
export interface DraftSummary {
  /** Its first line of words, cut to 120 characters; else the name of the one file it carries or how many it carries;
   * else what it starts (a draft of only citations, comments or references). */
  text: string;
  /** The files it carries, in order, each once. */
  attachments: Carried[];
  /** Whether `text` is words of its own (not what it carries or starts). */
  worded: boolean;
}

/** The most a row's line holds. */
const LINE_MOST = 120;

// Ids a draft's row asked the hub about, and when: asked again only once an answer could have gone stale. Kept to
// `ASKED_MOST`: past it, those asked long enough ago go first, then the oldest.
const asked = new Map<string, number>();
const ASK_AGAIN_MS = 15_000;
const ASKED_MOST = 500;

/** How many ids the rows hold as asked, for tests. */
export const askedCount = (): number => asked.size;

function rememberAsked(id: string, now: number): void {
  asked.delete(id);
  asked.set(id, now);
  if (asked.size <= ASKED_MOST) return;
  for (const [k, at] of asked) if (now - at > ASK_AGAIN_MS) asked.delete(k);
  while (asked.size > ASKED_MOST) asked.delete(asked.keys().next().value!);
}

/** An entity's title for a draft's row: read so the row is drawn again when it comes; asked for once when unknown. */
function titleFor(id: string): string {
  const e = entityOf(id);
  if (e === undefined) {
    const at = asked.get(id);
    const now = Date.now();
    if (at === undefined || now - at > ASK_AGAIN_MS) {
      rememberAsked(id, now);
      void resolveIds([id]);
    }
  }
  return e?.title || titleNow(id);
}

/**
 * A draft read for its row: every line of it looked at, so a picture put first never hides the words after it. Only
 * its words are read (and what entities it names, once it names any), so its comments' readers are not woken.
 */
export function draftSummary(key: string, fallback?: string): DraftSummary {
  const { words, attachments } = gistOf(draftOf(key), titleFor);
  const text = words
    ? words.length > LINE_MOST
      ? `${words.slice(0, LINE_MOST - 1).trimEnd()}…`
      : words
    : attachments.length
      ? carriedLabel(attachments)
      : (fallback ?? (key === "new:home" ? t("common.newThread") : key.startsWith("new:") ? t("common.newDiscussion") : t("common.draft")));
  return { text, attachments, worded: !!words };
}

/** A draft's first line of words, else what it carries, else what it starts (a draft of only citations, comments or references). */
export function draftPreview(key: string, fallback?: string): string {
  return draftSummary(key, fallback).text;
}

/**
 * Moves a draft whole (its words, whether they were spoken, its citations, comments and references, and so the files
 * its words carry) from one key to another: a new thread's draft follows it when the place it starts in is switched
 * (`new:home` to `new:<project>`). Only onto a key that holds nothing: a draft already waiting there is never written
 * over, and both stay. Says whether it moved.
 */
export function transferDraft(fromKey: string, toKey: string): boolean {
  if (fromKey === toKey) return false;
  // What a composer on screen holds and has not kept yet (a word the keyboard is still composing, IME) is kept first,
  // so it moves with the rest (m5).
  flushDrafts();
  const holds = (key: string) => PREFIXES.some((p) => read(p + key) !== null);
  if (!holds(fromKey) || holds(toKey)) return false;
  const done = [...movedFns].map((fn) => fn(fromKey, toKey));
  const was = quiet;
  quiet = true;
  try {
    for (const p of PREFIXES) {
      write(p + toKey, read(p + fromKey));
      write(p + fromKey, null);
    }
  } finally {
    quiet = was;
  }
  moved.set(fromKey, draftMoves(fromKey) + 1);
  for (const fn of done) fn();
  return true;
}

const movedFns = new Set<(from: string, to: string) => () => void>();
/** `fn` is called as a draft is about to be moved whole (`transferDraft`), and what it gives back once it was. The
 *  returned call lets it go. */
export function onDraftMoved(fn: (from: string, to: string) => () => void): () => void {
  movedFns.add(fn);
  return () => void movedFns.delete(fn);
}

/** Each composer's own `flush` (what its field holds, kept as its draft), while it is on screen. */
const flushers = new Set<() => void>();

/** A composer's `flush`, called before a draft is moved (`transferDraft`); the returned call lets it go. */
export function onDraftFlush(flush: () => void): () => void {
  flushers.add(flush);
  return () => void flushers.delete(flush);
}

/** Every composer on screen keeps what its field holds now, a composition under way included. */
export function flushDrafts(): void {
  for (const flush of [...flushers]) {
    try {
      flush();
    } catch {
      // One composer that cannot keep its words never stops another's.
    }
  }
}

/** How many times each draft was moved away (`transferDraft`), on this page. */
const moved = new Map<string, number>();

/**
 * How many times the draft under `key` was moved away. A composer reads it as it gives a draft back and keeps nothing
 * there once it changed: its field (an IME composition finishing as the screen goes) is never written back to the
 * place the draft left (m5).
 */
export function draftMoves(key: string): number {
  return moved.get(key) ?? 0;
}

/** Throws a draft away whole: its words, citations, comments and references. */
export function clearDraft(key: string): void {
  for (const p of PREFIXES) write(p + key, null, true);
}

/** What is kept of the hub's copy of the drafts, let go of. */
function dropSyncNames(): void {
  try {
    const l = store("localStorage");
    const names: string[] = [];
    for (let i = 0; l && i < l.length; i++) {
      const k = l.key(i);
      if (k?.startsWith(SYNC_NAMES)) names.push(k);
    }
    for (const name of names) l?.removeItem(name);
  } catch {
    // A blocked store holds nothing to drop.
  }
}

/** Throws every draft on this device away (this device signed out): each one's words and what it carries, and the
 *  snippets. This device's copies alone: the hub is told nothing, and the member's other devices keep theirs. */
export function clearAllDrafts(): void {
  const first = wipedGen === null;
  const from = Math.min(unread?.gen ?? Infinity, readGen());
  unread = null;
  dropUnread();
  const names = new Set([...rawNames(), ...known.keys()]);
  const held = new Map([...names].map((name) => [name, [rawOf("sessionStorage", name), rawOf("localStorage", name), cache.get(name)]]));
  for (const name of names) noteKept(name, putRaw(name, null));
  const gen = nextGen();
  wipes++;
  if (wipedGen !== null) wipedGen = gen;
  // One time for all: a draft's own, any earlier, would read as from before they were all thrown away.
  const at = nextAt();
  const tombs = [...held].map(([name, values]) => record(name, null, gen, values, at));
  knowOut(at, gen);
  early.clear();
  stamp();
  // The journal may never be told: said on the device, until it is.
  const untold = { ...unreadFrom(first ? from : gen), wiped: at, wipedGen: gen };
  if (hasJournal()) keepUnread(untold);
  journalWipe(gen, at, tombs, () => {
    const said = readUnread();
    if (!unread && said?.wiped === at && !said.names.size) dropUnread();
  });
  if (first && hasJournal()) unread = untold;
  else {
    // Nothing is left to tell the order of.
    try {
      store("localStorage")?.removeItem(AT_KEY);
    } catch {
      // A blocked store holds nothing to drop.
    }
  }
  for (const [name, values] of held) {
    cache.set(name, null);
    if (values.some((v) => v != null)) bump(name);
  }
  tellWiped();
  dropSyncNames();
  // The prompt snippets kept on this device go with them (`thread/slash/snippets.ts`).
  clearAllSnippets();
}
