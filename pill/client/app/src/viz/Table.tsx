// A reply's table (`table` block, or a chart opened as one): sortable by any
// column, numbers right-aligned and sorted by value, scrolling sideways on a
// phone rather than squeezing. The entities its cells (and its title) name
// (`itm_…`, `thr_…`, a `pill-ref://` link, a composer token) are live chips:
// a task says where it stands, a running thread turns its ring, a press opens
// it and a pause shows its card; one that does not resolve stays as written.
// A column of them sorts by their titles.

import { For, Match, Show, Switch, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import { render } from "@solidjs/web";
import type { JSX } from "@solidjs/web";
import { cellItems, cellSortText, cellText, sortRows, readTable } from "./rows";
import type { TableSpec } from "./rows";
import { Ic } from "../ui";
import { Words, cellKind, focusScroller } from "../md/Words";
import { EntityChip, FileChip } from "../attach/EntityChip";
import { VaultChip } from "../attach/VaultChip";
import { chipEntity, entityOf, resolveIds, titleNow } from "../attach/entities";
import { namesEntity, piecesOf, readPieces } from "../attach/userText";
import type { Piece } from "../attach/userText";

/** An entity's title as known now, reactive to answers that come later; empty when none is known. */
const titleOf = (id: string): string => chipEntity(id)?.title || titleNow(id) || "";

/** A cell's words as pieces when they name an entity; `null` for plain words, drawn as they are. */
function named(s: string): Piece[] | null {
  if (!s) return null;
  const p = piecesOf(s);
  return namesEntity(p) ? p : null;
}

/** Every entity a value names (a list's items each read), once. */
function idsIn(v: unknown, into: Set<string>): void {
  const words = Array.isArray(v) ? cellItems(v) : typeof v === "string" ? [v] : [];
  for (const w of words) for (const p of named(w) ?? []) if (p.t === "id" || p.t === "ref") into.add(p.id);
}

export function Table(props: { spec: unknown; raw?: string }): JSX.Element {
  const read = createMemo(() => readTable(props.spec));
  const t = () => read() as TableSpec;
  const [by, setBy] = createSignal<{ key: string; desc: boolean } | null>(null);
  const sort = () => by() ?? (t().sort ? { key: t().sort!, desc: !!t().desc } : null);
  // A cell naming an entity sorts by its title (once known), never by its opaque id; any other sorts as it always has.
  const rows = createMemo(() => (typeof read() === "string" ? [] : sortRows(t(), sort(), (v) => cellSortText(v, titleOf))));
  // Every entity the table names, asked of the hub in one read (the device's copy answers its own, and what is known
  // already is never asked again), rather than one read per chip as each is drawn.
  const ids = createMemo(() => {
    const all = new Set<string>();
    if (typeof read() === "string") return [] as string[];
    if (t().title) idsIn(t().title, all);
    for (const r of t().rows) for (const c of t().columns) if (c.kind !== "number") idsIn(r[c.key], all);
    return [...all];
  });
  createEffect(ids, (all) => {
    const unknown = all.filter((id) => entityOf(id) === undefined);
    if (unknown.length) void resolveIds(unknown);
  });
  // The figure's name: its title as read, each entity it names by its title (never its id).
  const titleWords = () => {
    const title = t().title;
    if (!title) return "Table";
    const p = named(title);
    return p ? readPieces(p, titleOf) : title;
  };
  const press = (key: string) => {
    const now = sort();
    setBy(now?.key === key ? { key, desc: !now.desc } : { key, desc: false });
  };
  // Wider than its pane, the table's box takes the focus to be scrolled from the keyboard (`focusScroller`): watched
  // as the pane, or the rows, change its size. One watcher, let go when the table goes (a ref has no scope to clean up
  // in); a box drawn again replaces it.
  let sizes: ResizeObserver | undefined;
  onCleanup(() => {
    sizes?.disconnect();
    sizes = undefined;
  });
  const watch = (box: HTMLDivElement) => {
    sizes?.disconnect();
    if (typeof ResizeObserver !== "function") return;
    sizes = new ResizeObserver(() => focusScroller(box));
    sizes.observe(box);
    const table = box.querySelector("table");
    if (table) sizes.observe(table);
  };
  return (
    <Show when={typeof read() !== "string"} fallback={<Words text={props.raw ?? ""} />}>
      <figure class="viz vtbl" role="group" aria-label={titleWords()}>
        <Show when={t().title}>
          <figcaption class="vzt">
            <CellWords text={t().title!} />
          </figcaption>
        </Show>
        <div class="vts" data-scroll-x ref={watch}>
          <table>
            <thead>
              <tr>
                <For each={t().columns}>
                  {(c) => (
                    <th
                      scope="col"
                      class={c.kind === "number" ? "n" : ""}
                      aria-sort={sort()?.key === c.key ? (sort()!.desc ? "descending" : "ascending") : "none"}
                    >
                      <button type="button" onClick={() => press(c.key)}>
                        {c.label}
                        <span class="vso" aria-hidden="true">
                          <Show when={sort()?.key === c.key}>
                            <Ic i={sort()?.desc ? "i-arrow-d" : "i-up"} class="ic s" />
                          </Show>
                        </span>
                      </button>
                    </th>
                  )}
                </For>
              </tr>
            </thead>
            <tbody>
              <For each={rows()}>
                {(r) => (
                  <tr>
                    <For each={t().columns}>
                      {(c) => <Cell v={r[c.key]} number={c.kind === "number"} />}
                    </For>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </figure>
    </Show>
  );
}

/** How a cell is drawn: plain words, words naming entities (chips in place), or a list naming any (chips in a row). */
type Drawn =
  | { t: "plain"; s: string }
  | { t: "words"; s: string; pieces: Piece[] }
  | { t: "list"; items: Array<{ s: string; pieces: Piece[] | null }> };

function drawnOf(v: unknown, number: boolean): Drawn {
  if (number || !Array.isArray(v)) {
    const s = cellText(v);
    const pieces = number ? null : named(s);
    return pieces ? { t: "words", s, pieces } : { t: "plain", s };
  }
  const items = cellItems(v).map((s) => ({ s, pieces: named(s) }));
  // A list naming no entity reads as its items, comma-joined, as before. One naming any drops its empty items (a
  // `null` in it): an empty chip slot would only double the gap between its neighbours.
  return items.some((i) => i.pieces) ? { t: "list", items: items.filter((i) => i.s) } : { t: "plain", s: items.map((i) => i.s).join(", ") };
}

/** Whether pieces are chips alone (nothing but spaces and commas between them). */
const chipsOnly = (pieces: readonly Piece[]) => pieces.every((p) => (p.t === "text" ? /^[\s,;]*$/.test(p.s) : p.t !== "code"));

/** How words as shown wrap: long ones as prose, or (chips alone) between chips; short ones kept whole. */
function kindOf(shown: string, pieces: readonly Piece[] | null): "chips" | "prose" | undefined {
  if (cellKind(shown) !== "prose") return undefined;
  return pieces && chipsOnly(pieces) ? "chips" : "prose";
}

/**
 * One cell: `data-cell` says how it wraps (`prose`: long words, wrapping; `chips`: a list of chips, wrapping between
 * them; else kept whole), read from its words as shown, each entity by its title.
 */
function Cell(props: { v: unknown; number: boolean }): JSX.Element {
  const drawn = createMemo(() => drawnOf(props.v, props.number));
  const kind = () => {
    const d = drawn();
    if (props.number) return undefined;
    if (d.t === "list") {
      if (d.items.length > 1) return "chips";
      // One item: as wide as its words read, like a cell of them alone.
      const one = d.items[0];
      return one ? kindOf(one.pieces ? readPieces(one.pieces, titleOf) : one.s, one.pieces) : undefined;
    }
    return kindOf(d.t === "words" ? readPieces(d.pieces, titleOf) : d.s, d.t === "words" ? d.pieces : null);
  };
  return (
    <td class={props.number ? "n num" : ""} data-cell={kind()}>
      <Switch fallback={(drawn() as Extract<Drawn, { t: "plain" }>).s}>
        <Match when={drawn().t === "words" && (drawn() as Extract<Drawn, { t: "words" }>)}>{(d) => <Pieces pieces={d().pieces} />}</Match>
        <Match when={drawn().t === "list" && (drawn() as Extract<Drawn, { t: "list" }>)}>
          {(d) => (
            <span class="vtc" role="list">
              <For each={d().items}>
                {(i) => (
                  <span class="vti" role="listitem">
                    {i.pieces ? <Pieces pieces={i.pieces} /> : i.s}
                  </span>
                )}
              </For>
            </span>
          )}
        </Match>
      </Switch>
    </td>
  );
}

/** Short words (a title) with the entities they name as chips in place; plain words as they are. */
function CellWords(props: { text: string }): JSX.Element {
  const pieces = createMemo(() => named(props.text));
  return (
    <Show when={pieces()} fallback={props.text}>
      {(p) => <Pieces pieces={p()} />}
    </Show>
  );
}

/** Pieces drawn: an entity as its live chip (its words as written while it does not resolve), a file by its name, a vault
 *  entry as its chip. */
function Pieces(props: { pieces: Piece[] }): JSX.Element {
  return (
    <For each={props.pieces}>
      {(p) => (
        <Switch>
          <Match when={p.t === "text" && (p as Extract<Piece, { t: "text" }>)}>{(x) => x().s}</Match>
          <Match when={p.t === "code" && (p as Extract<Piece, { t: "code" }>)}>{(x) => <code>{x().s}</code>}</Match>
          <Match when={p.t === "ref" && (p as Extract<Piece, { t: "ref" }>)}>
            {(x) => <EntityChip kind={x().kind} id={x().id} label={x().label} sure fallback={<span>{x().label || x().id}</span>} />}
          </Match>
          <Match when={p.t === "id" && (p as Extract<Piece, { t: "id" }>)}>
            {(x) => <EntityChip kind={x().kind} id={x().id} fallback={x().code ? <code>{x().id}</code> : <span>{x().id}</span>} />}
          </Match>
          <Match when={(p.t === "att" || p.t === "file") && (p as Extract<Piece, { t: "att" | "file" }>)}>{(x) => <FileChip name={x().name} />}</Match>
          <Match when={p.t === "vault" && (p as Extract<Piece, { t: "vault" }>)}>{(x) => <VaultChip name={x().name} label={x().label} />}</Match>
        </Switch>
      )}
    </For>
  );
}

// For the tests only: a table drawn in `el` from its spec, as a reply draws a `table` block.
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
  (globalThis as { __pillTable?: unknown }).__pillTable = { mount: (el: HTMLElement, spec: unknown) => render(() => <Table spec={spec} />, el) };
}
