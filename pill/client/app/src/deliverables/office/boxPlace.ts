// Where an open edit box stands once the document has changed round it. A paragraph's box is known by its block, a
// cell's by its table, row and column: places alone, and an accepted or rejected change, an Undo or a row put in moves
// them. The words in the box must never be written over what has come to stand there instead (itm_01MB6F4HGW1SDT25HTV9VV0F9Y).

import type { DocBlock, DocTable, TrackedChanges, TrackedRevision } from "./officeTypes";

/** What a box stands in: a paragraph, or a table's cell. */
export interface BoxPlace {
  block: number;
  row?: number;
  col?: number;
}

/** The document as far as places go (`DocumentInspection.document`). */
export interface PlacedDoc {
  blocks: readonly DocBlock[];
  tables: readonly DocTable[];
  tracked_changes?: TrackedChanges;
}

const PUT_IN = new Set(["insertion", "move_to", "paragraph_mark_insertion", "paragraph_mark_move_to"]);
const STRUCK = new Set(["deletion", "move_from", "paragraph_mark_deletion", "paragraph_mark_move_from"]);
const keyOf = (r: TrackedRevision) => `${r.kind}\u0000${r.id}\u0000${r.author ?? ""}`;
const body = (d: PlacedDoc) => (d.tracked_changes?.revisions ?? []).filter((r) => !r.location.part && r.location.block_index !== undefined);

/** The changes in `a` no longer in `b`. */
function goneFrom(a: PlacedDoc, b: PlacedDoc): TrackedRevision[] {
  const left = new Set(body(b).map(keyOf));
  return body(a).filter((r) => !left.has(keyOf(r)));
}

/** The rows, or the paragraphs, whose own change was settled from `a` to `b`: those struck (gone if accepted), and those put in (gone if rejected). */
function settled(a: PlacedDoc, b: PlacedDoc, placeOf: (r: TrackedRevision) => number | null): Set<number>[] {
  const gone = goneFrom(a, b);
  return [STRUCK, PUT_IN].map((kinds) => new Set(gone.filter((r) => kinds.has(r.kind)).flatMap((r) => placeOf(r) ?? [])));
}

/**
 * Which of the paragraphs in `gone`, their marks settled, leave words behind for the next one to take in. Accepted, all
 * it says now: the words put in stay. Rejected, all but those, and the struck ones are back.
 */
function leaves(a: PlacedDoc, b: PlacedDoc, gone: ReadonlySet<number>, accepted: boolean): Set<number> {
  const [putIn, struck] = [new Map<number, string>(), new Map<number, string>()];
  for (const r of accepted ? [] : goneFrom(a, b)) {
    const says = PUT_IN.has(r.kind) ? putIn : STRUCK.has(r.kind) ? struck : null;
    says?.set(r.location.block_index!, (says.get(r.location.block_index!) ?? "") + (r.text ?? ""));
  }
  return new Set(
    [...gone].filter((k) => {
      const p = a.blocks[k];
      return p?.kind === "paragraph" && (p.text !== (putIn.get(p.block_index) ?? "") || !!struck.get(p.block_index));
    }),
  );
}

/**
 * `gone` without the paragraphs the engine keeps, emptied, where no other follows to join: the last in the document when
 * no paragraph is before it, and one struck between two tables (`docx_track_ops.rs` `leave`).
 */
function without(a: PlacedDoc, gone: ReadonlySet<number>, accepted: boolean): Set<number> {
  const out = new Set(gone);
  let last = "";
  for (const [i, { kind }] of a.blocks.entries()) {
    const next = a.blocks[i + 1]?.kind;
    if (gone.has(i)) {
      const kept = kind === "paragraph" && (next ? next === "table" && accepted && last === "table" : last !== "paragraph");
      if (!kept) continue;
      out.delete(i);
    }
    last = kind;
  }
  return out;
}

/**
 * Whether the words allow each way, accepted and rejected: accepted, the paragraphs say all they said, joined or not;
 * rejected, they say so only where as much came back as went (more may seem to: words put in and then struck never do).
 */
function allowed(a: PlacedDoc, b: PlacedDoc): [boolean, boolean] {
  const says = (d: PlacedDoc) => d.blocks.map((x) => (x.kind === "paragraph" ? x.text : "")).join("");
  if (says(a) !== says(b)) return [false, true];
  const own = goneFrom(a, b).filter((r) => r.location.row === undefined);
  const size = (kinds: ReadonlySet<string>) => own.reduce((n, r) => n + (kinds.has(r.kind) ? (r.text ?? "").length : 0), 0);
  return [true, size(PUT_IN) <= size(STRUCK)];
}

/** One list of things, before or after: how many, what each is and says (null: not known), and whether a change stands in it. */
interface Listed {
  count: number;
  kind?: (i: number) => string | undefined;
  says: (i: number) => string | null;
  changed: (i: number) => boolean;
  /** Which changes those are. */
  holds?: (i: number) => string;
}

/** One way it may have gone, accepted or rejected. */
interface Way {
  /** The places that would have gone, or come: the likeliest first. */
  sets: readonly ReadonlySet<number>[];
  /** Those of them whose words the next one that stays took in. */
  words?: ReadonlySet<number>;
  /** Whether what is said before and after allows it. */
  allowed?: boolean;
}

/**
 * Where the `at`th of `was` stands in `now`, or null where it is gone or there is no telling. As many as before: where
 * it was. Else by the ones whose own change was settled (`ways`), where what is left is of the same kind and still says
 * what it said (null where it took in another's words); else by what each says, where only one place fits.
 */
function movedTo(at: number, was: Listed, now: Listed, ways: readonly Way[]): number | null {
  if (was.count === now.count) return at;
  const fewer = was.count > now.count;
  const [long, short] = fewer ? [was, now] : [now, was];
  const places = new Set<number | null>();
  const drop = long.count - short.count;
  let unsure = false;
  for (const { sets, words, allowed } of ways) {
    const gone = sets.find((set) => set.size === drop);
    if (!gone) {
      // Some of those left empty may have been kept where it cannot be seen (a content control's last): this way may be
      // the true one, so the other is not believed for fitting alone.
      if (allowed && words && words.size <= drop && sets.some((set) => set.size > drop)) unsure = true;
      continue;
    }
    const kept = Array.from({ length: long.count }, (_, i) => i).filter((i) => !gone.has(i));
    if (!kept.every((i, j) => long.kind?.(i) === short.kind?.(j) && (long.says(i) === short.says(j) || long.changed(i) || short.changed(j)))) continue;
    // Every one gone just before it joined it, not the nearest alone.
    let k = (fewer ? at : kept[at]!) - 1;
    while (gone.has(k) && !words?.has(k)) k--;
    const to = fewer ? kept.indexOf(at) : kept[at]!;
    // Words taken in would show. It says what it said and holds the changes it held, so the one before it was deleted
    // whole, not joined to it: not this way. Nor is the other then believed for fitting alone.
    const [i, j] = fewer ? [at, to] : [to, at];
    if (to >= 0 && gone.has(k) && long.says(i) === short.says(j) && long.holds?.(i) === short.holds?.(j)) {
      unsure = true;
      continue;
    }
    places.add(to < 0 || gone.has(k) ? null : to);
  }
  if (places.size > 1 || places.has(null)) return null;
  const [place] = places;
  if (place !== undefined && !unsure) return place;
  const said = bySaying(at, long, short, fewer);
  if (place !== undefined && place !== said) return null;
  // Another that says the same may be its place, this one being what a changed one became: "New" put in, blank once rejected.
  return unsure && said !== null && bySaying(at, long, short, fewer, true) !== said ? null : said;
}

/**
 * The same by what each says alone: null unless only one place fits. `loose`: the others, where a change stands in them,
 * may have said anything, but each is still of its own kind.
 */
function bySaying(at: number, long: Listed, short: Listed, fewer: boolean, loose = false): number | null {
  const other = (i: number, j: number) => loose && (fewer ? i : j) !== at && long.kind?.(i) === short.kind?.(j) && (long.changed(i) || short.changed(j));
  const same = (i: number, j: number) => long.says(i) !== null && (long.says(i) === short.says(j) || other(i, j));
  // How many of the longer list the first `j` of the shorter need, and where its last ones from `j` on may start at the latest.
  const head = [0];
  for (let j = 0, i = 0; j < short.count; j++, i++) {
    while (i < long.count && !same(i, j)) i++;
    head.push(i < long.count ? i + 1 : Infinity);
  }
  const tail: number[] = Array(short.count + 1).fill(-1);
  tail[short.count] = long.count;
  for (let j = short.count - 1, i = long.count - 1; j >= 0; j--, i--) {
    while (i >= 0 && !same(i, j)) i--;
    if (i < 0) break;
    tail[j] = i;
  }
  const fits = (i: number, j: number) => same(i, j) && head[j]! <= i && tail[j + 1]! > i;
  const found: number[] = [];
  for (let k = 0; k < (fewer ? short.count : long.count); k++) if (fewer ? fits(at, k) : fits(k, at)) found.push(k);
  if (found.length !== 1) return null;
  // It may as well be the one that went, another that says the same having stayed.
  if (fewer && !loose) for (let j = 0; j <= short.count; j++) if (head[j]! <= at && tail[j]! > at) return null;
  return found[0]!;
}

/** What a table says, row by row: only where the engine gave them whole. */
const rowsOf = (d: PlacedDoc, t: DocTable): Listed => {
  const marked = new Set(body(d).flatMap((r) => (r.location.block_index === t.block_index ? (r.location.row ?? []) : [])));
  return { count: t.rows, says: (i) => (t.cells?.[i] ? JSON.stringify(t.cells[i]) : null), changed: (i) => marked.has(i) };
};
const blocksOf = (d: PlacedDoc): Listed => {
  const marked = new Set(body(d).map((r) => r.location.block_index));
  const holds = (i: number) => body(d).flatMap((r) => (r.location.block_index === d.blocks[i]?.block_index ? `${keyOf(r)}\u0000${r.text ?? ""}` : [])).join("\u0001");
  const tables = new Map(d.tables.map((t) => [t.block_index, t]));
  const says = (i: number) => {
    const b = d.blocks[i];
    if (!b) return null;
    return b.kind === "table" ? `table ${JSON.stringify(tables.get(b.block_index)?.cells ?? tables.get(b.block_index)?.preview)}` : `${b.kind} ${b.text}`;
  };
  // A paragraph is changed by the mark before it, too: gone, it joins the two.
  return { count: d.blocks.length, kind: (i) => d.blocks[i]?.kind, says, holds, changed: (i) => marked.has(d.blocks[i]?.block_index) || marked.has(d.blocks[i - 1]?.block_index) };
};

/** A row's own change, whole: the engine names its row and no cell of it, and gives it no words. */
const rowIn = (block: number) => (r: TrackedRevision) => (r.location.block_index === block && r.location.row !== undefined && r.location.col === undefined && !r.text ? r.location.row : null);

/**
 * Where the box at `at` in `was` stands in `now`: the same paragraph or cell, however many came or went before it.
 * Null where it is gone, was joined to another, or where it stands cannot be told.
 */
export function boxFollowed(was: PlacedDoc, now: PlacedDoc, at: BoxPlace): BoxPlace | null {
  const from = was.blocks.findIndex((b) => b.block_index === at.block);
  if (from < 0) return null;
  const longer = was.blocks.length > now.blocks.length;
  const [a, b] = longer ? [was, now] : [now, was];
  // Blocks that go whole: a paragraph with its mark, a table with every row.
  const sets = was.blocks.length === now.blocks.length ? [] : settled(a, b, (r) => (r.location.row === undefined && r.kind.startsWith("paragraph_mark_") ? a.blocks.findIndex((x) => x.block_index === r.location.block_index) : null));
  if (sets.length)
    for (const t of a.tables) {
      const k = a.blocks.findIndex((x) => x.block_index === t.block_index);
      settled(a, b, rowIn(t.block_index)).forEach((rows, i) => t.rows > 0 && rows.size === t.rows && sets[i]!.add(k));
    }
  const may = sets.length ? allowed(a, b) : [];
  const ways = sets.map((gone, i) => ({ allowed: may[i], sets: [without(a, gone, i === 0), gone], words: leaves(a, b, gone, i === 0) }));
  const to = movedTo(from, blocksOf(was), blocksOf(now), ways);
  const [before, after] = [was.blocks[from]!, to === null ? undefined : now.blocks[to]];
  if (!after || after.kind !== before.kind) return null;
  if (at.row === undefined || at.col === undefined) return { block: after.block_index };
  const [t, u] = [was.tables.find((x) => x.block_index === before.block_index), now.tables.find((x) => x.block_index === after.block_index)];
  if (!t || !u) return null;
  const rows = t.rows === u.rows ? [] : (t.rows > u.rows ? settled(was, now, rowIn(t.block_index)) : settled(now, was, rowIn(u.block_index))).map((gone) => ({ sets: [gone] }));
  const row = movedTo(at.row, rowsOf(was, t), rowsOf(now, u), rows);
  if (row === null) return null;
  // A column in or out: only a row whose cells are known says where its own went.
  const [cells, next] = [t.cells?.[at.row], u.cells?.[row]];
  const list = (c: readonly string[]): Listed => ({ count: c.length, says: (i) => c[i] ?? null, changed: () => false });
  const col = cells && next ? movedTo(at.col, list(cells), list(next), []) : t.cols === u.cols ? at.col : null;
  return col === null ? null : { block: after.block_index, row, col };
}
