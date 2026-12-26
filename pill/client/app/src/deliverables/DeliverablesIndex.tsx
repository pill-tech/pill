// Everything the agents delivered (`#/p/<project>/deliverables`, `#/deliverables` for every project): the one place a
// finished file is found again without remembering which thread it came out of. Newest first, by day, as a grid where each
// file is shown by what is in it (`library/`: a specimen composed for its kind, read as its tile comes near the screen and
// let go after) or as a list of rows; the choice is this device's. Each says which thread made it and where it stands (its
// live revision, a proposal that waits, its open notes), and opens it Expanded.
//
// The grid, and the choice of it, are drawn only where the hub said `deliverables_library_v2` (`features.ts`). Elsewhere
// it is the list, no file is opened to be shown, and what opens one (`library/sittings.ts`) is never loaded.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { Page } from "../kit/Page";
import { Btn } from "../kit/Button";
import { Seg } from "../kit/Field";
import { Search } from "../kit/Search";
import { Empty, Skeleton } from "../kit/States";
import { useModel } from "../model";
import { back, go } from "../route";
import { listBack } from "../shell/wideBack";
import { backTarget, liveNames, placeLabel } from "../shell/backLabel";
import { captureOrigin } from "../shell/spatialTransition";
import { shortAgo } from "../shell/threadOrder";
import { fullTime } from "../times";
import { titleOf } from "../agents/agents";
import { hasFeature } from "../features";
import { clearShift } from "../hive/focusClear";
import { moreEnds } from "../hive/moreEnds";
import { cutQuery } from "../search/order";
import { deliverablesPaged, hydrator, lineDown, link, status, the, useRowsOf, workingSetActive } from "../sync";
import { Ic, ProjectIcon, now, str } from "../ui";
import { sizeWords } from "./adapters/shared";
import { getDeliverable, listDeliverables } from "./hubBridge";
import { KINDS, inOrder, joinOlder, keepLibraryView, listingOf, named, partialNote, readLibraryView, refreshTop, spans, standingTokens, type Delivered, type Kind, type LibraryView, type Listing, type Standing } from "./library";
import type { DeliverableDetail } from "./types";
import { useNear } from "./library/near";
import { SpecimenView } from "./library/Showcase";
import { measureOf, type Specimen } from "./library/specimen";
import "./library.css";

/** The most one look reads of a hub that does not page the list, the most it gives. Past it is older, and said. */
const MOST = 500;
/** What a look, and each Load more, reads of one that does. */
const PAGE = 100;
/** How often a list on screen is read again: a delivery made while it is open shows without leaving it. */
const AGAIN_MS = 30_000;
/** How long the hub may take to say what it offers before the screen says it did not answer. */
const GREET_MS = 8000;
/** How long typing rests before the hub is asked. */
const REST_MS = 200;

/** What the list is narrowed to; one key for each. */
interface Narrow {
  q: string;
  kind: Kind | "all";
}
const keyOf = (n: Narrow) => `${n.kind}\u0001${n.q}`;
const ALL: Narrow = { q: "", kind: "all" };
const OPEN = keyOf(ALL);

/** A list as read: what it was narrowed to, whether a hub that pages it gave it, and how many one that does not cut it at (0: whole). */
interface Held extends Listing {
  of: Narrow;
  paged: boolean;
  cut: number;
}

/** The kinds to choose from: one line that scrolls sideways where they do not fit (a phone), fading at an end with more past it, the one chosen kept in view. */
function KindFilter(props: { kinds: typeof KINDS; value: Kind | "all"; onChange: (kind: Kind | "all") => void }): JSX.Element {
  const [box, setBox] = createSignal<HTMLDivElement>();
  const strip = () => box()?.querySelector<HTMLElement>(".dlx-k");
  createEffect(strip, (el) => (el ? moreEnds(el) : undefined));
  createEffect(
    () => [strip(), props.value] as const,
    ([el]) => {
      // The strip alone, never `scrollIntoView`: that scrolls the page too, back to the top under who reads further down.
      const chosen = el?.querySelector('[aria-checked="true"]');
      if (el && chosen) el.scrollLeft += clearShift(el, chosen);
    },
  );
  return (
    <div class="dlx-kw" data-scroll-x="" ref={setBox}>
      <Seg label="Kind" class="dlx-k" value={props.value} options={[{ value: "all" as const, name: "All" }, ...props.kinds.map((k) => ({ value: k.kind, name: k.name }))]} onChange={props.onChange} />
    </div>
  );
}

/** How long a tile rests near the screen before its file is asked for: a fling past it asks for nothing. */
const NEAR_MS = 90;
/**
 * How old what is known of a file may be before it is asked for again: as its tile comes back, and, for one on screen, as
 * the list is read again (a little less than `AGAIN_MS`, so each time it is). A note, or a proposal turned down, moves
 * nothing the list says of its file.
 */
const STALE_MS = 25_000;

/** What opens files to be shown, loaded with the first tile that asks: a Library kept to its list never has it. */
type Sittings = typeof import("./library/sittings");
let sittings: Sittings | null = null;

/** Asks again where each file near the screen stands, if what is known of it is old. */
const onScreen = new Set<() => void>();

/** What was asked for near the screen and did not come (the line down): each is asked for once more when the hub answers again. */
const missed = new Set<() => void>();
const askMissedAgain = () => {
  const all = [...missed];
  missed.clear();
  for (const ask of all) ask();
};
/** `ask`, kept to be asked again; the function returned forgets it. */
const missedBy = (ask: () => void): (() => void) => {
  missed.add(ask);
  return () => void missed.delete(ask);
};

const sitting = (ask: (m: Sittings) => () => void): (() => void) => {
  // Loaded already: a file kept from before is drawn at once, in this same turn.
  if (sittings) return ask(sittings);
  let stop: (() => void) | null = null;
  let gone = false;
  const load = (): void =>
    void import("./library/sittings").then(
      (m) => {
        sittings = m;
        if (!gone) stop = ask(m);
      },
      () => void (gone || (stop = missedBy(load))),
    );
  load();
  return () => {
    gone = true;
    stop?.();
  };
};

interface Shown {
  standing: () => Standing | null;
  specimen: () => { s: Specimen; fresh: boolean } | null;
}

/** A page an agent wrote (no deliverable: all there is to know of it is in the list), drawn from its words while its tile is near the screen. */
function usePage(d: () => Delivered, near: () => boolean, draw: boolean): Shown {
  const [specimen, setSpecimen] = createSignal<{ s: Specimen; fresh: boolean } | null>(null, { ownedWrite: true });
  const keyed = createMemo(() => (draw && near() ? `${d().id}|${d().revs}` : ""));
  let drawn = "";
  createEffect(
    () => keyed(),
    (key) => {
      if (!key) return;
      const { id, name, ext, revs } = untrack(d);
      let gone = false;
      let letGo: (() => void) | undefined;
      const show = () => {
        const words = () => the().page(id, revs).then((read) => read.content);
        letGo = sitting((m) => m.askPage({ id, name, ext, revs }, words, (s, fresh) => void (gone || ((drawn = key), setSpecimen({ s, fresh }))), missedBy));
      };
      const rest = drawn === key ? void show() : setTimeout(show, NEAR_MS);
      return () => {
        gone = true;
        clearTimeout(rest);
        // Taken off the page before its picture may be let go.
        setSpecimen(null);
        letGo?.();
      };
    },
  );
  return { standing: () => ({ rev: d().revs, proposals: 0, notes: 0 }), specimen };
}

/**
 * What is read of a file while its tile or row is near the screen: where it stands, and (`draw`) its specimen. Where it
 * stands is asked again when its record moves, and now and then while it is looked at (`STALE_MS`); the file itself only
 * once its live revision is another. Let go as it leaves. One read already is drawn again at once from what
 * `sittings.ts` kept.
 */
function useFile(d: () => Delivered, near: () => boolean, draw: boolean): Shown {
  const [standing, setStanding] = createSignal<Standing | null>(null, { ownedWrite: true });
  const [specimen, setSpecimen] = createSignal<{ s: Specimen; fresh: boolean } | null>(null, { ownedWrite: true });
  let known: { key: string; at: number; got: DeliverableDetail } | null = null;
  // A memo: an effect runs again whenever what it reads was written, the same or not, and each list read writes them all.
  const keyed = createMemo(() => (near() ? `${d().id}|${d().at}|${d().revs}` : ""));
  createEffect(
    () => keyed(),
    (key) => {
      if (!key) return;
      let gone = false;
      let letGo: (() => void) | undefined;
      let forget: (() => void) | undefined;
      const show = (got: DeliverableDetail) => {
        letGo?.();
        letGo = sitting((m) => m.askSpecimen(got, (s, fresh) => void (gone || setSpecimen({ s, fresh })), missedBy));
      };
      const was = known?.key === key ? known : null;
      if (was && draw) show(was.got);
      let drawn = was?.got;
      let asking = false;
      const ask = (): void => {
        if (asking) return;
        asking = true;
        void getDeliverable(untrack(d).id)
          .finally(() => (asking = false))
          .then(
            (got) => {
              if (gone) return;
              known = { key, at: Date.now(), got };
              setStanding({ rev: got.head?.seq ?? 0, proposals: got.proposed_count ?? 0, notes: got.notes?.open ?? 0 });
              if (draw && (!drawn || drawn.head?.id !== got.head?.id)) show(got);
              drawn = got;
            },
            () => void (gone || (forget?.(), (forget = missedBy(ask)))),
          );
      };
      const old = () => !known || known.key !== key || Date.now() - known.at >= STALE_MS;
      const rest = old() ? setTimeout(ask, NEAR_MS) : undefined;
      // One never read is `missed`'s to ask for again, or on its way.
      const again = () => void (known?.key === key && old() && ask());
      onScreen.add(again);
      return () => {
        gone = true;
        clearTimeout(rest);
        forget?.();
        onScreen.delete(again);
        // Taken off the page before its pictures may be let go.
        setSpecimen(null);
        letGo?.();
      };
    },
  );
  return { standing, specimen };
}

function Tokens(props: { standing: Standing | null }): JSX.Element {
  return (
    <For each={standingTokens(props.standing)} keyed={(t) => t.key}>
      {(t) => (
        <span class="dlx-tok num" data-tok={t().key}>
          {t().words}
        </span>
      )}
    </For>
  );
}

interface EntryProps {
  d: Delivered;
  /** The thread it came out of, and its project where the list holds every project's. */
  from: string;
  project?: JSX.Element;
  onOpen: () => void;
}

/** A file by what is in it, its name, where it came from and where it stands. One press anywhere opens it. */
function Tile(props: EntryProps): JSX.Element {
  let tile: HTMLLIElement | undefined;
  const [show, setShow] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  const near = useNear(show);
  const { standing, specimen } = (untrack(() => props.d.page) ? usePage : useFile)(() => props.d, near, true);
  const measure = createMemo(() => {
    const got = specimen();
    return got ? measureOf(got.s, sizeWords) : "";
  });
  return (
    <li class="dlx-c" data-deliverable={props.d.id} data-family={props.d.family} ref={(el) => (tile = el)}>
      <div class="dlx-show" data-family={props.d.family} data-drawn={specimen() ? "" : undefined} aria-hidden="true" ref={(el) => setShow(el)}>
        <Show when={specimen()} keyed>
          {(got) => (
            <div class="sp" data-fresh={got.fresh ? "" : undefined}>
              <SpecimenView s={got.s} />
            </div>
          )}
        </Show>
        <span class="dlx-plate">
          <Ic i={specimen()?.s.k === "code" ? "i-code" : props.d.glyph} class="ic" />
          <span>{measure() || props.d.ext.toUpperCase() || "File"}</span>
        </span>
      </div>
      <button
        type="button"
        class="dlx-cb"
        onClick={() => {
          // The file grows out of its tile as it opens (Wave N9b), as from a thread's card.
          captureOrigin(tile);
          props.onOpen();
        }}
      >
        <span class="dlx-n">{props.d.name}</span>
        <time class="dlx-a num" title={fullTime(props.d.at)}>
          {shortAgo(props.d.at, now())}
        </time>
        <span class="dlx-m">
          <span class="dlx-s">
            {props.project}
            <Show when={props.from}>
              <span class="dlx-f">{props.from}</span>
            </Show>
          </span>
          <Tokens standing={standing()} />
        </span>
        <Show when={measure()}>
          <span class="sr">{measure()}</span>
        </Show>
      </button>
    </li>
  );
}

function Row(props: EntryProps): JSX.Element {
  const [row, setRow] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  const read = (untrack(() => props.d.page) ? usePage : useFile)(() => props.d, useNear(row), false);
  /** Until its own record is read, or where it can't be, what the list says of it: how many revisions it has had. */
  const standing = () => read.standing() ?? { rev: props.d.revs, proposals: 0, notes: 0 };
  return (
    <li>
      <button type="button" class="dlx-r" ref={(el) => setRow(el)} onClick={() => props.onOpen()}>
        <span class="dlx-i" aria-hidden="true">
          <Ic i={props.d.glyph} class="ic" />
        </span>
        <span class="dlx-t">
          <span class="dlx-n">{props.d.name}</span>
          <span class="dlx-s">
            {props.project}
            <Show when={props.from}>
              <span class="dlx-f">{props.from}</span>
            </Show>
          </span>
        </span>
        <span class="dlx-toks">
          <Tokens standing={standing()} />
        </span>
        <time class="dlx-a num" title={fullTime(props.d.at)}>
          {shortAgo(props.d.at, now())}
        </time>
      </button>
    </li>
  );
}

export function DeliverablesIndex(props: { project: string | null }): JSX.Element {
  const m = useModel();
  const project = untrack(() => props.project);
  /** Whether the hub offers the whole list here (its stage), and reads it so (older ones pass over what is asked). */
  const paged = createMemo(() => hasFeature("deliverables_full_list") && deliverablesPaged());
  /** The list with nothing typed or chosen, kept while a search or a kind is: what they are drawn from until the hub answers, and what is there again as they are cleared. */
  const [whole, setWhole] = createSignal<Held | null>(null, { ownedWrite: true });
  /** The hub's last answer to a search or a kind. */
  const [found, setFound] = createSignal<Held | null>(null, { ownedWrite: true });
  const [failed, setFailed] = createSignal(false, { ownedWrite: true });
  /** The next page: on its way, or not read. */
  const [older, setOlder] = createSignal<"" | "busy" | "failed">("", { ownedWrite: true });
  /** The kinds offered: those of the whole list, or each while there is more of it to read. */
  const [kinds, setKinds] = createSignal<typeof KINDS>([], { ownedWrite: true });
  const [q, setQ] = createSignal("");
  const [kind, setKind] = createSignal<Kind | "all">("all");
  /** What the hub is asked for: the words once typing rests, a kind at once. */
  const [words, setWords] = createSignal("", { ownedWrite: true });
  let rest: ReturnType<typeof setTimeout> | undefined;
  const type = (text: string) => {
    setQ(text);
    clearTimeout(rest);
    rest = setTimeout(() => setWords(text.trim()), text.trim() ? REST_MS : 0);
  };
  const narrow = createMemo<Narrow>(() => (paged() ? { q: words(), kind: kind() } : ALL), { equals: (a, b) => keyOf(a) === keyOf(b) });
  const [view, setView] = createSignal<LibraryView>(readLibraryView());
  /** Whether this hub offers the grid; without its word there is the list alone, whatever this device chose before. */
  const offered = createMemo(() => hasFeature("deliverables_library_v2"));
  const grid = createMemo(() => offered() && view() === "grid");
  const pickView = (v: LibraryView) => {
    setView(v);
    keepLibraryView(v);
  };
  let gone = false;
  const sent = inOrder();
  /** What the hub is asked. Words past the longest it reads (`DELIVERABLES_QUERY_MAX`, as many as threads') narrow here alone. */
  const asks = (n: Narrow) => ({ ...(project ? { project } : {}), include_pages: true, limit: PAGE, ...(n.q ? { query: cutQuery(n.q) } : {}), ...(n.kind === "all" ? {} : { kind: n.kind }) });
  /** Where a list narrowed so is kept. */
  const place = (n: Narrow) => (keyOf(n) === OPEN ? { held: whole, hold: setWhole } : { held: found, hold: setFound });
  /** Before the hub's first welcome it is not known how it reads the list, so nothing is asked. */
  const greeted = createMemo(() => status()?.features !== undefined);
  const look = async () => {
    if (!untrack(greeted)) return;
    const newest = sent();
    const pages = untrack(paged);
    const n = untrack(narrow);
    const { held, hold } = place(n);
    const stale = () => gone || keyOf(n) !== keyOf(untrack(narrow)) || pages !== untrack(paged);
    try {
      const got = await listDeliverables(pages ? asks(n) : { ...(project ? { project } : {}), limit: MOST });
      if (stale() || !newest()) return;
      const top = listingOf(pages ? got : { deliverables: got.deliverables.filter((d) => !d.archived) });
      const had = untrack(held);
      // Only a paged list is read on from: one a hub gave whole, or cut, knows no place to read on from, and goes.
      const deep = pages && had?.paged && keyOf(had.of) === keyOf(n) ? refreshTop(had, top) : top;
      hold({ ...deep, of: n, paged: pages, cut: !pages && got.more ? got.deliverables.length : 0 });
      if (keyOf(n) === OPEN) setKinds(top.cursor ? KINDS : KINDS.filter((k) => top.items.some((d) => d.kind === k.kind)));
      setFailed(false);
      askMissedAgain();
      for (const again of onScreen) again();
    } catch (e) {
      if (stale() || !newest()) return;
      // The line down a moment, with a list on screen: the app says it is offline, and the line's return reads again.
      const had = untrack(held);
      if (had && keyOf(had.of) === keyOf(n) && lineDown(e)) return;
      setFailed(true);
    }
  };
  /** Counts what is asked for: an older page's end is said only under the list it was asked for. */
  let turn = 0;
  const more = async () => {
    const had = untrack(list);
    if (!had?.cursor || untrack(older) === "busy") return;
    const mine = turn;
    const { held, hold } = place(had.of);
    setOlder("busy");
    // What is on screen may be read again, or narrowed, meanwhile: the page still goes under the list it reads on from.
    const still = () => {
      const now = untrack(held);
      return !gone && now && keyOf(now.of) === keyOf(had.of) && now.cursor === had.cursor ? now : null;
    };
    const end = (as: "" | "failed") => !gone && mine === turn && setOlder(as);
    try {
      const got = listingOf(await listDeliverables({ ...asks(had.of), cursor: had.cursor }));
      const now = still();
      if (now) hold({ ...now, ...joinOlder(now, got) });
      end("");
    } catch {
      end(still() ? "failed" : "");
    }
  };
  // As it opens, as the link comes back, and as what is asked for changes.
  // One word for them all: the sync's status moves many times a second, and an effect runs each time its source does.
  const asked = createMemo(() => `${link()}\u0001${greeted()}\u0001${paged()}\u0001${keyOf(narrow())}`);
  let last = OPEN;
  createEffect(
    asked,
    () => {
      turn++;
      setOlder("");
      // Another search is not the one that failed.
      const key = keyOf(untrack(narrow));
      if (key !== last) setFailed(false);
      last = key;
      void look();
    },
  );
  createEffect(
    () => true,
    () => {
      const t = setInterval(() => !document.hidden && void look(), AGAIN_MS);
      const unmet = setTimeout(() => !untrack(greeted) && setFailed(true), GREET_MS);
      return () => (clearInterval(t), clearTimeout(unmet));
    },
  );
  onCleanup(() => ((gone = true), clearTimeout(rest)));
  const narrowed = () => !!q().trim() || kind() !== "all";
  /** The list that answers what is typed and chosen now, once it is read: a hub that does not page it gives the one, narrowed here. */
  const list = createMemo<Held | null>(() => {
    if (!paged() || !narrowed()) return whole();
    const had = found();
    return had && keyOf(had.of) === keyOf({ q: q().trim(), kind: kind() }) ? had : null;
  });
  /** The hub's answer to what is typed and chosen now has not come: what is held may not be all there is of it. */
  const behind = () => !list();
  // Until it comes, what is held narrows as it is typed: the whole list, and the last search's older finds, which go
  // once the hub fails to answer: what is said then is of the whole list alone.
  const all = createMemo<Delivered[]>(() => {
    const had = list();
    const told = whole();
    // A hub that pages the list searches names alone: what came out of a thread called so is found among what is held.
    if (had && told && had !== told && q().trim()) return joinOlder(had, { items: told.items.filter((d) => !named(d, q())), cursor: had.cursor }).items;
    if (had) return had.items;
    const [base, last] = [whole(), failed() ? null : found()];
    return base && last ? joinOlder(base, last).items : (base?.items ?? []);
  });
  // The threads they came from, by name: one the working set does not hold (an older row's, mostly) is asked for by id.
  const threadIds = createMemo(() => [...new Set(all().map((d) => d.thread).filter((t): t is string => !!t))], { equals: (a, b) => a.length === b.length && a.every((k, i) => k === b[i]) });
  const threads = useRowsOf("thread", threadIds);
  const wanted = createMemo(() => (workingSetActive() && threadIds().length ? `${link()}\u0000${threadIds().join(",")}` : ""));
  createEffect(wanted, (w) => {
    if (!w) return;
    for (const id of w.slice(w.indexOf("\u0000") + 1).split(",")) hydrator.want("thread", id);
  });
  const titles = createMemo(() => new Map(threads().map((t) => [str(t.id), titleOf(t)])));
  const from = (d: Delivered) => (d.thread ? titles().get(d.thread) : "") || "";
  const shown = createMemo(() => spans(all(), now(), q(), kind(), from));
  /** How many what is shown was found among, when that is not all there is: as the hub cut it, or as far as the whole list was read. */
  const most = () => {
    const had = list();
    if (had) return had.cut;
    const base = failed() ? whole() : null;
    return base ? base.cut || (base.cursor ? base.items.length : 0) : 0;
  };
  const note = createMemo(() => partialNote(most(), narrowed(), shown().length > 0));
  const none = () => note() || (behind() && !failed() ? "Searching" : "No match");
  const projects = createMemo(() => new Map(m.projects().map((p) => [str(p.id), p])));
  const open = (d: Delivered) => go({ project: d.project, screen: { kind: "deliverable", id: d.id, ...(d.page ? { page: true } : {}) } }, { via: "jump" });
  /** Its project, said only where the list holds every project's. */
  const mark = (d: Delivered) => (
    <Show when={project ? undefined : projects().get(d.project ?? "")}>
      {(p) => (
        <span class="dlx-p">
          <ProjectIcon name={str(p().name)} icon={p().icon} class="dlx-pi" />
          {str(p().name)}
        </span>
      )}
    </Show>
  );
  return (
    <div class="main vw-host dlx-host">
      <Page
        class="dlx"
        layout="wide"
        title="Deliverables"
        back={() => back()}
        deskBack={listBack()}
        backLabel={placeLabel(backTarget() ?? { project: null, screen: { kind: "none" } }, liveNames)}
      >
        <Show when={whole() || failed()} fallback={<Skeleton lines={6} />}>
          <Show
            when={all().length || narrowed()}
            fallback={
              <Empty
                icon={failed() ? "i-warn" : "h-deliverable"}
                title={failed() ? "Couldn't read the deliverables" : "Nothing delivered yet"}
                text={failed() ? "The hub did not answer. It is asked again on its own." : "Files and documents delivered in threads are kept here."}
              />
            }
          >
            <div class="dlx-tools" data-views={offered() ? "" : undefined}>
              <Search label="Search deliverables" value={q()} onInput={type} class="dlx-q" />
              <Show when={kinds().length > 1 || kind() !== "all"}>
                <KindFilter kinds={kinds()} value={kind()} onChange={setKind} />
              </Show>
              <Show when={offered()}>
                <SegmentedControl class="u-seg dlx-vw" aria-label="Layout" value={view()} onValueChange={(v: string | null) => v && pickView(v as LibraryView)}>
                  <SegmentedControlItem value="grid" aria-label="Grid" title="Grid">
                    <Ic i="i-overview" class="ic" />
                  </SegmentedControlItem>
                  <SegmentedControlItem value="list" aria-label="List" title="List">
                    <Ic i="i-words" class="ic" />
                  </SegmentedControlItem>
                </SegmentedControl>
              </Show>
            </div>
            <Show when={failed()}>
              <p class="dlx-note" role="status">
                Couldn't refresh this list
              </p>
            </Show>
            <Show when={shown().length} fallback={<p class="nil">{none()}</p>}>
              <Show when={note()}>
                <p class="dlx-note">{note()}</p>
              </Show>
              <For each={shown()} keyed={(g) => g.key}>
                {(g) => (
                  <section class="dlx-g" aria-labelledby={`dlx-${g().key}`}>
                    <h2 id={`dlx-${g().key}`}>{g().name}</h2>
                    <ul class={grid() ? "dlx-gl" : "dlx-l"}>
                      <For each={g().items} keyed={(d) => d.key}>
                        {(d) => (
                          <Show when={grid()} fallback={<Row d={d()} from={from(d())} project={mark(d())} onOpen={() => open(d())} />}>
                            <Tile d={d()} from={from(d())} project={mark(d())} onOpen={() => open(d())} />
                          </Show>
                        )}
                      </For>
                    </ul>
                  </section>
                )}
              </For>
            </Show>
            <Show when={list()?.cursor}>
              <div class="dlx-more">
                <Btn aria-busy={older() === "busy" ? "true" : undefined} aria-disabled={older() === "busy" ? "true" : undefined} onClick={() => void more()}>
                  Load more
                </Btn>
                <Show when={older() === "failed"}>
                  <span class="dlx-note" role="status">
                    Couldn't load more
                  </span>
                </Show>
              </div>
            </Show>
          </Show>
        </Show>
      </Page>
    </div>
  );
}
