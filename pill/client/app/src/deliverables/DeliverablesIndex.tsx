// Everything the agents delivered (`#/p/<project>/deliverables`, `#/deliverables` for every project): the one place a
// finished file is found again without remembering which thread it came out of. Newest first, by day; each row says what
// it is, which thread made it and how many versions it has had, and opens it Expanded.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Page } from "../kit/Page";
import { Btn } from "../kit/Button";
import { Seg } from "../kit/Field";
import { Search } from "../kit/Search";
import { Empty, Skeleton } from "../kit/States";
import { useModel } from "../model";
import { back, go, phone } from "../route";
import { listBack } from "../shell/wideBack";
import { backTarget, liveNames, placeLabel } from "../shell/backLabel";
import { shortAgo } from "../shell/threadOrder";
import { fullTime } from "../times";
import { titleOf } from "../agents/agents";
import { hasFeature } from "../features";
import { clearShift } from "../hive/focusClear";
import { moreEnds } from "../hive/moreEnds";
import { cutQuery } from "../search/order";
import { deliverablesPaged, hydrator, lineDown, link, status, useRowsOf, workingSetActive } from "../sync";
import { Ic, ProjectIcon, now, str } from "../ui";
import { listDeliverables } from "./hubBridge";
import { KINDS, iconFor, inOrder, joinOlder, listingOf, partialNote, refreshTop, spans, type Delivered, type Kind, type Listing } from "./library";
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
    <div class="dlx-kw" ref={setBox}>
      <Seg label="Kind" class="dlx-k" value={props.value} options={[{ value: "all" as const, name: "All" }, ...props.kinds.map((k) => ({ value: k.kind, name: k.name }))]} onChange={props.onChange} />
    </div>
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
    if (had) return had.items;
    const [base, last] = [whole(), failed() ? null : found()];
    return base && last ? joinOlder(base, last).items : (base?.items ?? []);
  });
  const shown = createMemo(() => spans(all(), now(), q(), kind()));
  /** How many what is shown was found among, when that is not all there is: as the hub cut it, or as far as the whole list was read. */
  const most = () => {
    const had = list();
    if (had) return had.cut;
    const base = failed() ? whole() : null;
    return base ? base.cut || (base.cursor ? base.items.length : 0) : 0;
  };
  const note = createMemo(() => partialNote(most(), narrowed(), shown().length > 0));
  const none = () => note() || (behind() && !failed() ? "Searching" : "No match");
  // The threads they came from, by name: one the working set does not hold (an older row's, mostly) is asked for by id.
  const threadIds = createMemo(() => [...new Set(all().map((d) => d.thread).filter((t): t is string => !!t))], { equals: (a, b) => a.length === b.length && a.every((k, i) => k === b[i]) });
  const threads = useRowsOf("thread", threadIds);
  const wanted = createMemo(() => (workingSetActive() && threadIds().length ? `${link()}\u0000${threadIds().join(",")}` : ""));
  createEffect(wanted, (w) => {
    if (!w) return;
    for (const id of w.slice(w.indexOf("\u0000") + 1).split(",")) hydrator.want("thread", id);
  });
  const titles = createMemo(() => new Map(threads().map((t) => [str(t.id), titleOf(t)])));
  const projects = createMemo(() => new Map(m.projects().map((p) => [str(p.id), p])));
  const open = (d: Delivered) => go({ project: d.project, screen: { kind: "deliverable", id: d.id, ...(d.page ? { page: true } : {}) } }, { via: "jump" });
  const from = (d: Delivered) => (d.thread ? titles().get(d.thread) : "") || "";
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
            <div class="dlx-tools">
              <Search label="Search deliverables" value={q()} onInput={type} class="dlx-q" />
              <Show when={kinds().length > 1 || kind() !== "all"}>
                <KindFilter kinds={kinds()} value={kind()} onChange={setKind} />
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
                    <ul class="dlx-l">
                      <For each={g().items} keyed={(d) => d.key}>
                        {(d) => (
                          <li>
                            <button type="button" class="dlx-r" onClick={() => open(d())}>
                              <span class="dlx-i" aria-hidden="true">
                                <Ic i={iconFor(d().kind)} class="ic" />
                              </span>
                              <span class="dlx-t">
                                <span class="dlx-n">{d().name}</span>
                                <span class="dlx-s">
                                  <Show when={project ? undefined : projects().get(d().project ?? "")}>
                                    {(p) => (
                                      <span class="dlx-p">
                                        <ProjectIcon name={str(p().name)} icon={p().icon} class="dlx-pi" />
                                        {str(p().name)}
                                      </span>
                                    )}
                                  </Show>
                                  <Show when={from(d())}>{(t) => <span class="dlx-f">{t()}</span>}</Show>
                                </span>
                              </span>
                              <Show when={!phone()}>
                                <span class="dlx-v num">{d().revs > 1 ? `Rev ${d().revs}` : ""}</span>
                              </Show>
                              <time class="dlx-a num" title={fullTime(d().at)}>
                                {shortAgo(d().at, now())}
                              </time>
                            </button>
                          </li>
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
