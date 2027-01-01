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

/** The rows, or the paragraphs, whose own change is in `a` and no longer in `b`: those put in, and those struck. */
function settled(a: PlacedDoc, b: PlacedDoc, placeOf: (r: TrackedRevision) => number | null): Set<number>[] {
  const left = new Set(body(b).map(keyOf));
  const gone = body(a).filter((r) => !left.has(keyOf(r)));
  return [STRUCK, PUT_IN].map((kinds) => new Set(gone.filter((r) => kinds.has(r.kind)).flatMap((r) => placeOf(r) ?? [])));
}

/** Whether a paragraph whose mark was settled from `a` to `b` leaves words behind: those no settled change put in or took. */
function leaves(a: PlacedDoc, b: PlacedDoc, k: number): boolean {
  const left = new Set(body(b).map(keyOf));
  const own = body(a).filter((r) => r.location.block_index === a.blocks[k]?.block_index && PUT_IN.has(r.kind) && !left.has(keyOf(r)));
  return (a.blocks[k]?.text ?? "") !== own.map((r) => r.text ?? "").join("");
}

/** One list of things, before or after: how many, what each says (null: not known), and whether a change stands in it. */
interface Listed {
  count: number;
  says: (i: number) => string | null;
  changed: (i: number) => boolean;
}

/**
 * Where the `at`th of `was` stands in `now`, or null where it is gone or there is no telling. As many as before: where
 * it was. Else by the ones whose own change was settled (`ways`: the places that would have gone, or come), where what
 * is left still says what it said; else by what each says, where only one place fits.
 */
function movedTo(at: number, was: Listed, now: Listed, ways: readonly ReadonlySet<number>[]): number | null {
  if (was.count === now.count) return at;
  const fewer = was.count > now.count;
  const [long, short] = fewer ? [was, now] : [now, was];
  const places = new Set<number | null>();
  for (const way of ways) {
    if (way.size !== long.count - short.count) continue;
    const kept = Array.from({ length: long.count }, (_, i) => i).filter((i) => !way.has(i));
    if (!kept.every((i, j) => long.says(i) === short.says(j) || long.changed(i) || short.changed(j))) continue;
    const to = fewer ? kept.indexOf(at) : kept[at];
    places.add(to === undefined || to < 0 ? null : to);
  }
  if (places.size) return places.size === 1 ? [...places][0]! : null;
  const same = (i: number, j: number) => long.says(i) !== null && long.says(i) === short.says(j);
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
  if (fewer) for (let j = 0; j <= short.count; j++) if (head[j]! <= at && tail[j]! > at) return null;
  return found[0]!;
}

/** What a table says, row by row: only where the engine gave them whole. */
const rowsOf = (d: PlacedDoc, t: DocTable): Listed => {
  const marked = new Set(body(d).flatMap((r) => (r.location.block_index === t.block_index ? (r.location.row ?? []) : [])));
  return { count: t.rows, says: (i) => (t.cells?.[i] ? JSON.stringify(t.cells[i]) : null), changed: (i) => marked.has(i) };
};
const blocksOf = (d: PlacedDoc): Listed => {
  const marked = new Set(body(d).map((r) => r.location.block_index));
  const tables = new Map(d.tables.map((t) => [t.block_index, t]));
  const says = (i: number) => {
    const b = d.blocks[i];
    if (!b) return null;
    return b.kind === "table" ? `table ${JSON.stringify(tables.get(b.block_index)?.cells ?? tables.get(b.block_index)?.preview)}` : `${b.kind} ${b.text}`;
  };
  // A paragraph is changed by the mark before it, too: gone, it joins the two.
  return { count: d.blocks.length, says, changed: (i) => marked.has(d.blocks[i]?.block_index) || marked.has(d.blocks[i - 1]?.block_index) };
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
  const ways = was.blocks.length === now.blocks.length ? [] : settled(a, b, (r) => (r.location.row === undefined && r.kind.startsWith("paragraph_mark_") ? a.blocks.findIndex((x) => x.block_index === r.location.block_index) : null));
  if (ways.length)
    for (const t of a.tables) {
      const k = a.blocks.findIndex((x) => x.block_index === t.block_index);
      settled(a, b, rowIn(t.block_index)).forEach((rows, i) => t.rows > 0 && rows.size === t.rows && ways[i]!.add(k));
    }
  const to = movedTo(from, blocksOf(was), blocksOf(now), ways);
  const [before, after] = [was.blocks[from]!, to === null ? undefined : now.blocks[to]];
  if (!after || after.kind !== before.kind) return null;
  if (at.row === undefined || at.col === undefined) {
    // One paragraph joined to another as its mark went holds the other's words too: the box's would be written over them.
    const k = (longer ? from : to!) - 1;
    return before.text !== after.text && ways.some((w) => w.has(k)) && leaves(a, b, k) ? null : { block: after.block_index };
  }
  const [t, u] = [was.tables.find((x) => x.block_index === before.block_index), now.tables.find((x) => x.block_index === after.block_index)];
  if (!t || !u) return null;
  const shrunk = t.rows > u.rows;
  const row = movedTo(at.row, rowsOf(was, t), rowsOf(now, u), t.rows === u.rows ? [] : shrunk ? settled(was, now, rowIn(t.block_index)) : settled(now, was, rowIn(u.block_index)));
  if (row === null) return null;
  // A column in or out: only a row whose cells are known says where its own went.
  const [cells, next] = [t.cells?.[at.row], u.cells?.[row]];
  const list = (c: readonly string[]): Listed => ({ count: c.length, says: (i) => c[i] ?? null, changed: () => false });
  const col = cells && next ? movedTo(at.col, list(cells), list(next), []) : t.cols === u.cols ? at.col : null;
  return col === null ? null : { block: after.block_index, row, col };
}
