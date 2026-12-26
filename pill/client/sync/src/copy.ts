// The client's copy of the rows the feed sends: every row of the three
// collections, kept under its kind and key, and the revision each
// collection is at. It follows `sync.md` ("Rows") to the letter: a catch-up
// is `rows` frames with no `to` and ends with `caught_up`; a batch starts
// where the copy is.

import { COLLECTIONS, KINDS, collectionOf, heldKind, keyOf } from "./frames.js";
import type { AnyRow, Change, Collection, Have, Part, Row, Rows } from "./frames.js";

/** A row's place: its kind and key, joined by a character no key holds. */
export type Place = string;
export const SEP = "\u0001";
export function placeOf(kind: string, key: string): Place {
  return kind + SEP + key;
}
export function splitPlace(place: Place): [string, string] {
  const at = place.indexOf(SEP);
  return [place.slice(0, at), place.slice(at + 1)];
}

/** What applying a frame did. */
export interface Applied {
  /** The rows that changed, by place, with what they are now (undefined: gone). */
  changed: Map<Place, Row | undefined>;
  /** The kinds that had a row change, came or go. */
  kinds: Set<string>;
  /** A batch did not start where the copy is: the line must be dialled again. */
  broken?: string;
}

export class Copy {
  /** kind -> key -> row */
  readonly rows = new Map<string, Map<string, Row>>();
  /** The revision each collection is at. Zero: nothing of it, or not to be built on. */
  readonly have: Have = { core: 0, open: 0, threads: 0 };
  /** A catch-up is being applied. */
  catching = false;
  /** Rows changed since the last save, and collections emptied. */
  readonly dirty = new Map<Place, Row | undefined>();
  readonly emptied = new Set<Collection>();
  haveDirty = false;
  /** How many times a collection was sent whole. */
  resets = 0;
  /**
   * Threads whose row is held cut to what a list draws (`SLIM_THREAD`): the
   * rest comes when asked for, or with the row's next change.
   */
  readonly slim = new Set<string>();
  slimDirty = false;
  /** The parts of the catch-up going that are whole (`caught_up` with `part`). */
  readonly whole = new Set<Part>();
  /**
   * The `open` rows held from before the catch-up going began to send them again, not sent yet (`applyRows`,
   * `keepOpen`): let go once what they are in is whole (`caughtUp`). Null: no catch-up is sending `open` so.
   */
  private old: Set<Place> | null = null;

  constructor() {
    for (const c of COLLECTIONS) for (const k of KINDS[c]) this.rows.set(k, new Map());
  }

  kind(kind: string): Map<string, Row> {
    let rows = this.rows.get(kind);
    if (!rows) {
      rows = new Map();
      this.rows.set(kind, rows);
    }
    return rows;
  }

  get(kind: string, key: string): Row | undefined {
    return this.rows.get(kind)?.get(key);
  }

  /** The revision of the copy as a whole: the oldest of the three. */
  get rev(): number {
    return Math.min(this.have.core, this.have.open, this.have.threads);
  }

  size(): number {
    let n = 0;
    for (const rows of this.rows.values()) n += rows.size;
    return n;
  }

  /** Takes rows from the device's own database. `have` with the first of them; `slim` with the first too. */
  load(rows: Iterable<[string, string, Row]>, have?: Have, slim?: Iterable<string>): void {
    for (const [kind, key, row] of rows) {
      this.kind(kind).set(key, row);
      if (this.old && collectionOf(kind) === "open") this.old.add(placeOf(kind, key));
    }
    if (have) Object.assign(this.have, have);
    if (slim) for (const key of slim) this.slim.add(key);
  }

  /** Thread rows given whole (`got`), for threads held cut. A row older than the one held is not taken. */
  fill(rows: Row[], out: Applied = fresh()): Applied {
    for (const row of rows) {
      const key = keyOf("thread", row);
      const held = this.get("thread", key);
      if (!held || !this.slim.has(key) || (row.rev as number) < (held.rev as number)) continue;
      this.slim.delete(key);
      this.slimDirty = true;
      this.put("thread", row, out);
    }
    return out;
  }

  /**
   * Rows read on demand (a page of threads, notices or items, threads by id) taken in beside the catch-up: never over a
   * row held at a newer revision, never a whole thread row cut again (`slim` says these thread rows come cut), and
   * never moving `have` (they say nothing of what else changed). With `at`, the revision they were read at: none is
   * taken into a collection already past it (a batch after it may have taken one away, and a row the copy does not
   * hold would come back for good), nor one the copy does not hold that was made after the collection's revision (the
   * batch that made it brings it).
   */
  ingest(rows: AnyRow[], slim: boolean, at?: number, out: Applied = fresh()): Applied {
    for (const { kind: wire, row } of rows) {
      const kind = heldKind(wire);
      const c = collectionOf(kind);
      if (!c || !row) continue;
      if (at !== undefined && at < this.have[c]) continue;
      const key = keyOf(kind, row);
      const held = this.get(kind, key);
      if (at !== undefined && !held && ((row.created_rev as number | undefined) ?? 0) > this.have[c]) continue;
      const cut = slim && kind === "thread";
      if (held) {
        const was = (held.rev as number) ?? 0;
        const now = (row.rev as number) ?? 0;
        if (was > now) continue;
        // The same revision: taken only to make a row held cut whole.
        if (was === now && !(kind === "thread" && this.slim.has(key) && !cut)) continue;
      }
      this.put(kind, row, out, cut);
    }
    return out;
  }

  /** Forgets every row: the device was signed out. */
  clear(): void {
    for (const rows of this.rows.values()) rows.clear();
    this.have.core = this.have.open = this.have.threads = 0;
    this.catching = false;
    this.slim.clear();
    this.slimDirty = false;
    this.whole.clear();
    this.old = null;
    this.dirty.clear();
    this.emptied.clear();
    this.haveDirty = false;
  }

  private setHave(c: Collection, rev: number) {
    if (this.have[c] !== rev) {
      this.have[c] = rev;
      this.haveDirty = true;
    }
  }

  private put(kind: string, row: Row, out: Applied, slim = false) {
    const key = keyOf(kind, row);
    if (kind === "thread" && (slim || this.slim.size) && this.slim.has(key) !== slim) {
      if (slim) this.slim.add(key);
      else this.slim.delete(key);
      this.slimDirty = true;
    }
    this.kind(kind).set(key, row);
    const place = placeOf(kind, key);
    this.old?.delete(place);
    out.changed.set(place, row);
    out.kinds.add(kind);
    this.dirty.set(place, row);
  }

  private gone(kind: string, key: string, out: Applied) {
    const rows = this.rows.get(kind);
    if (!rows?.has(key)) return; // a row not held: ignored
    rows.delete(key);
    if (kind === "thread" && this.slim.delete(key)) this.slimDirty = true;
    const place = placeOf(kind, key);
    this.old?.delete(place);
    out.changed.set(place, undefined);
    out.kinds.add(kind);
    this.dirty.set(place, undefined);
  }

  private change(change: Change, out: Applied, slim = false) {
    if (change.change === "put") {
      const kind = heldKind(change.row.kind);
      if (collectionOf(kind)) this.put(kind, change.row.row, out, slim && kind === "thread");
    } else if (change.change === "gone") {
      this.gone(heldKind(change.row.kind), change.row.id, out);
    }
  }

  /** The hub's `welcome` or `behind`: a catch-up follows. */
  beginCatchUp(): void {
    this.catching = true;
    this.whole.clear();
    this.old = null;
  }

  /**
   * Applies a `rows` frame. `keepOpen`: `open` sent whole keeps the rows held until the catch-up has sent all of it
   * (`caughtUp`), as the hub sends its asks first and its tasks, jobs and notices last: a line that goes in between
   * leaves those as they were, not none.
   */
  applyRows(frame: Rows, out: Applied = fresh(), keepOpen = false): Applied {
    if (frame.to === undefined) {
      // Part of a catch-up. A collection named in `reset` is emptied and
      // its revision set to zero, so a catch-up cut short leaves a copy the
      // next hello describes truthfully.
      for (const c of frame.reset ?? []) {
        if (!KINDS[c]) continue;
        this.resets++;
        this.setHave(c, 0);
        // Said at the next save though it was zero already: the device may hold a later one (a copy loaded without
        // trusting it), over the rows this empties.
        this.haveDirty = true;
        if (c === "open" && keepOpen) {
          this.old = new Set();
          for (const kind of KINDS.open) for (const key of this.kind(kind).keys()) this.old.add(placeOf(kind, key));
          continue;
        }
        for (const kind of KINDS[c]) {
          const rows = this.rows.get(kind);
          if (!rows || rows.size === 0) continue;
          for (const key of rows.keys()) out.changed.set(placeOf(kind, key), undefined);
          out.kinds.add(kind);
          rows.clear();
        }
        if (c === "threads" && this.slim.size) {
          this.slim.clear();
          this.slimDirty = true;
        }
        this.emptied.add(c);
        for (const place of [...this.dirty.keys()]) {
          if (collectionOf(splitPlace(place)[0]) === c) this.dirty.delete(place);
        }
      }
      for (const change of frame.changes) this.change(change, out, frame.slim === true);
      return out;
    }
    // A batch: it starts where the copy is.
    if (this.catching) {
      out.broken = "a batch came in the middle of a catch-up";
      return out;
    }
    const from = frame.from ?? 0;
    if (from !== this.rev || this.have.core !== this.have.open || this.have.open !== this.have.threads) {
      out.broken = `a batch from ${from} came to a copy at ${this.have.core}/${this.have.open}/${this.have.threads}`;
      return out;
    }
    for (const change of frame.changes) this.change(change, out);
    for (const c of COLLECTIONS) this.setHave(c, frame.to);
    return out;
  }

  /**
   * `caught_up`: every collection is at `rev`. With `part`, only what that
   * part holds is whole and the catch-up goes on; a collection whole here
   * counts as held from `rev`, so a catch-up cut short resumes after it.
   * The `open` rows kept from before (`keepOpen`) that it did not send are
   * let go: the asks once the first screen is whole, the rest at the end.
   */
  caughtUp(rev: number, part?: Part, out: Applied = fresh()): Applied {
    if (part) {
      this.whole.add(part);
      if (part === "first") this.letOld(out, "ask");
      if (part === "core") this.setHave("core", rev);
      if (part === "threads") this.setHave("threads", rev);
      return out;
    }
    if (this.old) {
      this.letOld(out);
      this.old = null;
      // All of it is the hub's now: written whole, over whatever the device held.
      this.emptied.add("open");
    }
    this.catching = false;
    this.whole.clear();
    for (const c of COLLECTIONS) this.setHave(c, rev);
    return out;
  }

  /** Lets go of the rows kept from before (`old`), all or a kind's: the hub no longer has them. */
  private letOld(out: Applied, only?: string) {
    for (const place of [...(this.old ?? [])]) {
      const [kind, key] = splitPlace(place);
      if (only === undefined || kind === only) this.gone(kind, key, out);
    }
  }

  /** What changed since the last save; the copy then counts as saved. */
  takeDirty(): { rows: Map<Place, Row | undefined>; emptied: Collection[]; have: Have | null; slim: string[] | null } {
    const rows = new Map(this.dirty);
    const emptied = [...this.emptied];
    const have = this.haveDirty ? { ...this.have } : null;
    const slim = this.slimDirty ? [...this.slim] : null;
    this.slimDirty = false;
    this.dirty.clear();
    this.emptied.clear();
    this.haveDirty = false;
    return { rows, emptied, have, slim };
  }

  get unsaved(): boolean {
    return this.dirty.size > 0 || this.emptied.size > 0 || this.haveDirty || this.slimDirty;
  }
}

export function fresh(): Applied {
  return { changed: new Map(), kinds: new Set() };
}
