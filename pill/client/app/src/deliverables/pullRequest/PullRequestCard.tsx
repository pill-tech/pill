// The Native PR Deliverable Card (NI-W2): one pull request on GitHub or Forgejo, or one merge request on GitLab, as its
// deliverable draws it in every placement (a thread's card, the Side Panel, Expanded, Full screen, Compare, a Notice,
// an ask in Inbox). Its state is drawn before a word is read: a Pill capsule in two halves, its head branch and its base,
// that touch once it is ready, are held apart by what stands in the way (a gate in the gap), are only hatched while it is
// a draft, and are one sealed capsule once it is merged. Over it, which one it is, with Refresh and Open on <forge>;
// under it a board of three tiles: the diff as a map (each file a place as large as its share, its added and removed
// parts one over the other in it), the checks as a ring with an arc each, the reviewers with their verdicts. A tile's
// chevron opens its rows under the board: files over bars of their own weight, checks and reviewers as capsules.
// Expanded, where there is room, opens its checks and its files. A hue is never the only thing that says a state
// (prParts.tsx). Where the member acts on it (the Side Panel, Expanded, Inbox) the action bar follows.

import { For, Match, Show, Switch, createMemo, createSignal, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "../../ui";
import type { DeliverablePlacement } from "../adapterContract";
import { ForgeMark } from "./forgeMark";
import { CHECK_HUE, CHECK_MARK, DiffFigure, Disc, Face, Faces, Ring, Score, StateGlyph, TONE_HUE, Tally, VERDICT_HUE, useRoom, type Mark } from "./prParts";
import {
  addedToken,
  checkRollup,
  checkStateLabel,
  figure,
  fileStatusBadge,
  fileStatusLabel,
  mergeActionLabel,
  mergeArmKey,
  mergeConfirmLabel,
  mergeMethodLabel,
  mergeMethods,
  nextMergeMethod,
  openOnLabel,
  PR_DONE,
  prActionsOpen,
  prControls,
  prMergeable,
  prRef,
  prStateLabel,
  removedToken,
  shortSha,
  verdictLabel,
  type MergeMethod,
  type PrAction,
  type PrCheckSnapshot,
  type PrControl,
  type PrFileSnapshot,
  type PrIntent,
  type PrReviewSnapshot,
  type PullRequestSnapshotV1,
} from "./prTypes";
import { byWeight, capsuleWords, checkTallies, diffMap, diffShares, fileWeight, gateWord, heldBy, nameParts, orderedChecks, peopleHues, peopleOn, placeRoom, placeWords, prTone, sizeTallies, splitPath, type PrCell, type PrTone } from "./prVisual";

/** Where a card stands: a deliverable's placement, or an ask's page in Inbox. */
export type PrPlacement = DeliverablePlacement | "inbox";

export interface PullRequestCardProps {
  snapshot: PullRequestSnapshotV1;
  placement: PrPlacement;
  /** Reads it again from its forge: "" once done, else the hub's words. Left out: no Refresh. */
  onRefresh?: () => Promise<string>;
  /** The action bar, where the member acts on it here (`PrActionBar`). */
  children?: JSX.Element;
}

let parts = 0;
/** An id for what a control opens. */
const partId = (what: string): string => `fpr-${what}-${++parts}`;

// ------------------------------------------------------------------------------------------------------- which one

/** Read it again, and open it on its forge: two quiet icons at the end of the card's first line, never among what acts on it. */
function Utility(props: { s: PullRequestSnapshotV1; refreshing: boolean; onRefresh?: () => void }): JSX.Element {
  return (
    <div class="fpr-util">
      <Show when={props.onRefresh}>
        <button type="button" class="fpr-ic fpr-refresh" title="Refresh" aria-label="Refresh" aria-busy={props.refreshing ? "true" : undefined} disabled={props.refreshing} onClick={() => props.onRefresh?.()}>
          <Ic i="i-loop" class="u-ic" />
        </button>
      </Show>
      {/* In the system browser, telling it nothing of where it came from. */}
      <a class="fpr-ic fpr-out" href={props.s.url} target="_blank" rel="noopener noreferrer" draggable="false" title={openOnLabel(props.s)} aria-label={openOnLabel(props.s)}>
        <Ic i="i-open" class="u-ic" />
      </a>
    </div>
  );
}

/**
 * Which one it is: its state's emblem and word, the forge's mark, the repository (whole at any width: it wraps after a
 * slash, never cut) and its number; then its title. The emblem takes how it stands, not only its state: an open one that
 * is held is never the green of one that can go.
 */
function Identity(props: { s: PullRequestSnapshotV1; refreshing: boolean; onRefresh?: () => void }): JSX.Element {
  const s = () => props.s;
  return (
    <header class="fpr-id">
      <span class="fpr-emblem" data-hue={TONE_HUE[prTone(s())]} data-state={s().state} aria-hidden="true">
        <StateGlyph state={s().state} size={28} weight={2} />
      </span>
      <div class="fpr-id-bar">
        <span class="fpr-id-top">
          <span class="fpr-state">{prStateLabel(s().state)}</span>
          <span class="fpr-name">
            <ForgeMark forge={s().forge} />
            <span class="fpr-repo" dir="ltr">
              <For each={s().repo.match(/[^/]+\/?/g) ?? []}>{(part) => <span>{part}</span>}</For>
            </span>
            <span class="fpr-ref num" dir="ltr">
              {prRef(s())}
            </span>
          </span>
        </span>
        <Utility s={s()} refreshing={props.refreshing} onRefresh={props.onRefresh} />
      </div>
      <p class="fpr-title">
        <bdi>{s().title}</bdi>
      </p>
    </header>
  );
}

// ------------------------------------------------------------------------------------------------------ the capsule

/** What holds the halves apart, or together: nothing for a draft and for one the forge has not judged yet. */
const SEAM: Readonly<Partial<Record<PrTone, Mark>>> = { ready: "check", merged: "merge", blocked: "bar", waiting: "clock", closed: "x" };

/** The head branch and its base as the two halves of a capsule: see the file's head. A reader hears it whole (`capsuleWords`). */
function Capsule(props: { s: PullRequestSnapshotV1; hues: ReadonlyMap<string, number> }): JSX.Element {
  const s = () => props.s;
  const tone = () => prTone(s());
  return (
    <div class="fpr-cap" data-tone={tone()} role="img" aria-label={capsuleWords(s())}>
      <span class="fpr-half fpr-from">
        <Show when={s().author}>
          <Face name={s().author} hue={props.hues.get(s().author)} size={30} />
        </Show>
        <span class="fpr-two">
          <span class="fpr-br" dir="ltr" title={s().head_branch}>
            {s().head_branch}
          </span>
          <span class="fpr-by">
            <Show when={s().author}>
              <span class="fpr-author" dir="auto">
                {s().author}
              </span>
            </Show>
            <Show when={shortSha(s().head_sha)}>
              <span class="fpr-sha" dir="ltr" title={s().head_sha ?? undefined}>
                {shortSha(s().head_sha)}
              </span>
            </Show>
            <Show when={s().is_fork}>
              <Ic i="i-fork" class="u-ic s" />
            </Show>
          </span>
        </span>
      </span>
      <span class="fpr-seam">
        <Show when={SEAM[tone()]}>{(m) => <Disc hue={TONE_HUE[tone()]} m={m()} size={28} />}</Show>
      </span>
      <span class="fpr-half fpr-to">
        <span class="fpr-two">
          <span class="fpr-br" dir="ltr" title={s().base_branch}>
            {s().base_branch}
          </span>
          <Show when={gateWord(s())}>{(w) => <span class="fpr-word">{w()}</span>}</Show>
        </span>
      </span>
    </div>
  );
}

// ---------------------------------------------------------------------------------------------------------- the map

/** The files a list or the map does not name (`7 more files`). */
const moreFiles = (n: number): string => `${figure(n)} more ${n === 1 ? "file" : "files"}`;
/** A file's lines, each side alone where it has one. */
const linesOf = (f: PrFileSnapshot): string[] => [addedToken(f.additions), removedToken(f.deletions)].filter(Boolean);

/**
 * A place on the map: a file filled as its own small diff (what it removes settled under what it adds), or the small
 * ones together. Its name stands on one line, its extension always whole, or is not drawn (`placeWords`); its whole path
 * is its name to a reader and a pointer.
 */
function Place(props: { c: PrCell; map: { w: number; h: number } }): JSX.Element {
  const room = () => placeRoom(props.c, props.map.w, props.map.h);
  const says = () => (props.c.file ? [props.c.file.path, linesOf(props.c.file).join(" ")].filter(Boolean).join(", ") : moreFiles(props.c.more));
  const at = () => ({ "inset-inline-start": `${props.c.x}px`, "inset-block-start": `${props.c.y}px`, "inline-size": `${room().w}px`, "block-size": `${room().h}px` });
  return (
    <Show
      when={props.c.file}
      fallback={
        <span class="fpr-place" data-more="true" role="img" aria-label={says()} title={says()} style={at()}>
          <span class="num" dir="ltr">{`+${figure(props.c.more)}`}</span>
        </span>
      }
    >
      {(f) => {
        const words = () => placeWords(f(), room().w, room().h);
        return (
          <span class="fpr-place" data-name={words().name} data-low={words().low ? "true" : undefined} data-foot={words().foot ? "true" : undefined} data-beside={words().beside ? "true" : undefined} role="img" aria-label={says()} title={says()} style={{ ...at(), "--add": `${Math.round(diffShares(f().additions, f().deletions).add * 1000) / 10}%` }}>
            <Show when={words().name !== "none"}>
              <span class="fpr-place-n" dir="ltr">
                <span class="fpr-stem">{nameParts(f().path)[0]}</span>
                <span class="fpr-ext">{nameParts(f().path)[1]}</span>
              </span>
            </Show>
            <Show when={words().lines}>
              <span class="fpr-place-d num" dir="ltr">
                <For each={linesOf(f())}>{(t) => <span>{t}</span>}</For>
              </span>
            </Show>
          </span>
        );
      }}
    </Show>
  );
}

/** How many files the forge has that the snapshot does not list. */
const unlistedOf = (s: PullRequestSnapshotV1): number => (s.files_truncated ? Math.max(0, s.changed_files - s.files.length) : 0);

/** The diff as a map of its files: see `diffMap`. */
function DiffMap(props: { s: PullRequestSnapshotV1 }): JSX.Element {
  const [room, seen] = useRoom();
  const places = createMemo(() => diffMap(props.s.files, room().w, room().h, unlistedOf(props.s)));
  return (
    <div class="fpr-map" ref={seen} role="group" aria-label="Map of changed files">
      <For each={places()}>{(c) => <Place c={c} map={room()} />}</For>
    </div>
  );
}

// -------------------------------------------------------------------------------------------------------- the board

type Tile = "changes" | "checks" | "reviews";

/** A tile: its name or figure, a chevron where it opens, its drawing. Pressed anywhere it opens; its chevron is the control. */
function TileBox(props: { k: Tile; name: string; list: string; head: JSX.Element; open: boolean; opens: boolean; at: string; toggle: () => void; children: JSX.Element }): JSX.Element {
  let button: HTMLButtonElement | undefined;
  return (
    <section class="fpr-tile" data-key={props.k} data-open={props.open ? "true" : undefined} data-opens={props.opens ? "true" : undefined} aria-label={props.name} onClick={(e) => props.opens && !button?.contains(e.target as Node) && props.toggle()}>
      <div class="fpr-tile-h">
        {props.head}
        <Show when={props.opens}>
          <button type="button" class="fpr-ic fpr-more" ref={(el: HTMLButtonElement) => void (button = el)} aria-expanded={props.open ? "true" : "false"} aria-controls={props.at} aria-label={props.list} title={props.list} onClick={() => props.toggle()}>
            <Ic i="i-chev" class="u-ic" />
          </button>
        </Show>
      </div>
      {props.children}
    </section>
  );
}

/** A file as a line laid over a bar of its own weight, against the heaviest one; a path cut short loses its folders first, never its name. */
function FileRow(props: { f: PrFileSnapshot; most: number }): JSX.Element {
  const path = () => splitPath(props.f.path);
  return (
    <li class="fpr-file" title={`${fileStatusLabel(props.f.status)}: ${props.f.path}`} style={{ "--w": `${Math.round((fileWeight(props.f) / props.most) * 1000) / 10}%`, "--add": `${Math.round(diffShares(props.f.additions, props.f.deletions).add * 1000) / 10}%` }}>
      <Show when={fileWeight(props.f) > 0}>
        <span class="fpr-file-b" aria-hidden="true" />
      </Show>
      <span class="fpr-fs" data-status={props.f.status} aria-label={fileStatusLabel(props.f.status)}>
        {fileStatusBadge(props.f.status)}
      </span>
      <span class="fpr-fp" dir="ltr">
        <span class="fpr-cut">{path()[0]}</span>
        <span class="fpr-keep">{path()[1]}</span>
      </span>
      <span class="fpr-n num" data-hue="go" dir="ltr">
        {addedToken(props.f.additions)}
      </span>
      <span class="fpr-n num" data-hue="stop" dir="ltr">
        {removedToken(props.f.deletions)}
      </span>
    </li>
  );
}

/** A check: its mark and its name, a link where the forge gives one. */
function CheckChip(props: { c: PrCheckSnapshot }): JSX.Element {
  const inside = () => (
    <>
      <Disc hue={CHECK_HUE[props.c.state]} m={CHECK_MARK[props.c.state]} size={20} class={props.c.state === "running" ? "fpr-live" : ""} />
      <span class="fpr-chip-n" dir="auto">
        {props.c.name}
      </span>
      <span class="u-sr">{checkStateLabel(props.c.state)}</span>
    </>
  );
  const says = () => [checkStateLabel(props.c.state), props.c.summary].filter(Boolean).join(": ");
  return (
    <li class="fpr-ck" data-state={props.c.state}>
      <Show
        when={props.c.url}
        fallback={
          <span class="fpr-chip" data-hue={CHECK_HUE[props.c.state]} title={says()}>
            {inside()}
          </span>
        }
      >
        {(href) => (
          <a class="fpr-chip" data-hue={CHECK_HUE[props.c.state]} href={href()} target="_blank" rel="noopener noreferrer" draggable="false" title={says()}>
            {inside()}
          </a>
        )}
      </Show>
    </li>
  );
}

/** A reviewer, and what they said last. */
function ReviewChip(props: { r: PrReviewSnapshot; hue: number | undefined }): JSX.Element {
  return (
    <li class="fpr-rv" data-verdict={props.r.verdict}>
      <span class="fpr-chip" data-hue={VERDICT_HUE[props.r.verdict]}>
        <Face name={props.r.author} hue={props.hue} verdict={props.r.verdict} size={28} />
        <span class="fpr-chip-n" dir="auto">
          {props.r.author}
        </span>
        <span class="fpr-chip-v" data-hue={VERDICT_HUE[props.r.verdict]}>
          {verdictLabel(props.r.verdict)}
        </span>
      </span>
    </li>
  );
}

/** Two and four capsules stand in pairs, never three and one. */
const pairs = (n: number): "true" | undefined => (n === 2 || n === 4 ? "true" : undefined);

/** The three tiles, and what each opens to under them. */
function Board(props: { s: PullRequestSnapshotV1; whole: boolean; hues: ReadonlyMap<string, number> }): JSX.Element {
  const s = () => props.s;
  const whole = untrack(() => props.whole);
  const files = createMemo(() => byWeight(s().files));
  const most = () => Math.max(1, ...files().map(fileWeight));
  /** The two columns of figures, each as wide in every row as its widest, so every bar is drawn to one measure. */
  const wide = (token: (n: number) => string, of: (f: PrFileSnapshot) => number) => `${Math.max(4, ...files().map((f) => token(of(f)).length))}ch`;
  /** The checks beside the ring that did not pass: its figure already says how many did. */
  const held = () => checkTallies(s().checks);
  const approved = () => s().reviews.filter((r) => r.verdict === "approved").length;
  const ids: Record<Tile, string> = { changes: partId("changes"), checks: partId("checks"), reviews: partId("reviews") };
  const [open, setOpen] = createSignal<readonly Tile[]>(whole ? ["checks", "changes"] : [], { ownedWrite: true });
  const is = (k: Tile) => open().includes(k);
  /** Expanded has room for every list; elsewhere one opens in the other's place. */
  const toggle = (k: Tile) => setOpen((v) => (v.includes(k) ? v.filter((x) => x !== k) : whole ? [...v, k] : [k]));
  return (
    <>
      <div class="fpr-board">
        <TileBox
          k="changes"
          name="Changes"
          list="Changed files"
          opens={s().files.length > 0}
          open={is("changes")}
          at={ids.changes}
          toggle={() => toggle("changes")}
          head={
            <>
              <DiffFigure s={s()} />
              <span class="fpr-size">
                <For each={sizeTallies(s())}>{(t) => <Tally t={t} />}</For>
              </span>
            </>
          }
        >
          <Show when={s().files.some((f) => fileWeight(f) > 0)}>
            <DiffMap s={s()} />
          </Show>
        </TileBox>
        <TileBox k="checks" name="Checks" list="Check runs" opens={s().checks.length > 0} open={is("checks")} at={ids.checks} toggle={() => toggle("checks")} head={<span class="fpr-k">Checks</span>}>
          <div class="fpr-gauge">
            <span class="u-sr">{checkRollup(s().checks).tokens.join(", ") || "None"}</span>
            <Ring checks={s().checks} />
            <span class="fpr-tallies" aria-hidden="true">
              <Show
                when={held().length}
                fallback={
                  <span class="fpr-said" data-hue={s().checks.length ? "go" : "rest"}>
                    {s().checks.length ? "Passed" : "None"}
                  </span>
                }
              >
                <For each={held()}>{(t) => <Tally t={t} />}</For>
              </Show>
            </span>
          </div>
        </TileBox>
        <TileBox k="reviews" name="Reviews" list="Reviewers" opens={s().reviews.length > 0} open={is("reviews")} at={ids.reviews} toggle={() => toggle("reviews")} head={<span class="fpr-k">Reviews</span>}>
          <div class="fpr-jury">
            <Faces reviews={s().reviews} hues={props.hues} size={40} most={4} fit />
            <span class="fpr-tallies fpr-tallies-r">
              <Show
                when={s().reviews.length}
                fallback={
                  <span class="fpr-said" data-hue="rest">
                    None
                  </span>
                }
              >
                <Score n={approved()} of={s().reviews.length} noun="approved" />
                <For each={heldBy(s().reviews)}>{(t) => <Tally t={t} />}</For>
              </Show>
            </span>
          </div>
        </TileBox>
      </div>
      <Show when={is("checks") && s().checks.length}>
        <ul class="fpr-chips" id={ids.checks} data-pairs={pairs(s().checks.length)} aria-label="Check runs">
          <For each={orderedChecks(s().checks)}>{(c) => <CheckChip c={c} />}</For>
        </ul>
      </Show>
      <Show when={is("reviews") && s().reviews.length}>
        <ul class="fpr-chips" id={ids.reviews} data-pairs={pairs(s().reviews.length)} aria-label="Reviewers">
          <For each={s().reviews}>{(r) => <ReviewChip r={r} hue={props.hues.get(r.author)} />}</For>
        </ul>
      </Show>
      <Show when={is("changes") && files().length}>
        <ul class="fpr-files" id={ids.changes} aria-label="Changed files" style={{ "--fpr-adds": wide(addedToken, (f) => f.additions), "--fpr-dels": wide(removedToken, (f) => f.deletions) }}>
          <For each={files()}>{(f) => <FileRow f={f} most={most()} />}</For>
          <Show when={s().files_truncated}>
            <li class="fpr-file fpr-rest fpr-2 num">{unlistedOf(s()) > 0 ? moreFiles(unlistedOf(s())) : "More files"}</li>
          </Show>
        </ul>
      </Show>
    </>
  );
}

// --------------------------------------------------------------------------------------------------------- the card

/** A refusal or a fault, as one compact row: its mark and the hub's own words. */
export function PrFault(props: { text: string }): JSX.Element {
  return (
    <p class="fpr-err" role="alert">
      <Ic i="i-fault" class="u-ic" />
      <span>{props.text}</span>
    </p>
  );
}

/** What the forge took, as one compact row. */
export function PrDone(props: { text: string }): JSX.Element {
  return (
    <p class="fpr-done" role="status">
      <Ic i="i-check" class="u-ic" />
      <span>{props.text}</span>
    </p>
  );
}

export function PullRequestCard(props: PullRequestCardProps): JSX.Element {
  const s = () => props.snapshot;
  const hues = createMemo(() => peopleHues(peopleOn(s())));
  const [refreshing, setRefreshing] = createSignal(false, { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const refresh = async () => {
    if (!props.onRefresh || refreshing()) return;
    setRefreshing(true);
    setWhy("");
    const said = await props.onRefresh();
    setWhy(said);
    setRefreshing(false);
  };
  return (
    <div class="fpr" data-kind="pull-request" data-forge={s().forge} data-state={s().state} data-placement={props.placement}>
      <Identity s={s()} refreshing={refreshing()} onRefresh={props.onRefresh ? () => void refresh() : undefined} />
      <Show when={why()}>
        <PrFault text={why()} />
      </Show>
      <Capsule s={s()} hues={hues()} />
      {/* Expanded, where there is room to read it whole: its checks and its files open. */}
      <Board s={s()} whole={props.placement === "fullpage"} hues={hues()} />
      {props.children}
    </div>
  );
}

// ------------------------------------------------------------------------------------------------- the action bar

export interface PrActionBarProps {
  snapshot: PullRequestSnapshotV1;
  /** Takes the action: "" once the hub took it, else its own words; `{ done }` once taken, its own words for it. */
  act: (a: { action: PrAction; comment?: string; merge_method?: MergeMethod }) => Promise<PrActResult>;
  /** Inbox's quiet Decline: the ask's own No. */
  decline?: { label: string; run: (e: Event) => Promise<string> };
  /** A press the host may hold back (an ask's hold): false keeps it from sending. */
  beforeSend?: (e: Event) => boolean;
  /** Merge is sent at its first press: an ask to merge is itself the question. Left out, Merge is confirmed in place first. */
  direct?: boolean;
  /** What the ask recommends (`prIntent`): it leads, and the other is not offered beside it. Left out on the card's own bar. */
  intent?: PrIntent | null;
}

/** What an action's press answers: "" taken, `{ done }` taken with its own words (an ask still open), else why not. */
export type PrActResult = string | { done: string };

/** How long after Merge's first press Confirm and Cancel take none: longer than a double tap, shorter than reading them. */
const ARM_MS = 500;

/**
 * What the member decides, one step at a time, each in the bar's own place:
 * - the actions (`prControls`): one solid button, what is recommended here, then the quieter ones, an ask's Decline
 *   last. Merge is one split pill (its method, Squash, Merge commit or Rebase, picked from a row its chevron opens;
 *   GitLab never rebases). Too narrow for one line, the solid one takes a line of its own over the rest, two to a line;
 * - Request changes: its composer, one borderless surface with its words, its Cancel and its Request changes inside it;
 * - Merge, but on an ask to merge (`direct`): a second press, `Confirm squash & merge`, beside Cancel, or on a line of
 *   its own where the actions had wrapped. Cancel takes the place Merge was pressed in, Confirm never does. The first press is taken back by Cancel, Escape, or
 *   any change to the card (a commit, a refresh, a method).
 * None once it is merged or closed; Merge never for a draft.
 */
export function PrActionBar(props: PrActionBarProps): JSX.Element {
  const s = () => props.snapshot;
  const segId = partId("seg");
  let bar: HTMLElement | undefined;
  const methods = () => mergeMethods(s().forge);
  const [busy, setBusy] = createSignal<"" | PrAction | "decline">("", { ownedWrite: true });
  const [composing, setComposing] = createSignal(false, { ownedWrite: true });
  const [comment, setComment] = createSignal("", { ownedWrite: true });
  const [picked, setPicked] = createSignal<MergeMethod>("squash", { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const [done, setDone] = createSignal("", { ownedWrite: true });
  /** The method's row is open. */
  const [picking, setPicking] = createSignal(false, { ownedWrite: true });
  /** What Merge's first press was made on; "" for none. */
  const [armed, setArmed] = createSignal("", { ownedWrite: true });
  /** The method sent: the one picked, where this forge offers it. */
  const method = () => (methods().includes(picked()) ? picked() : methods()[0]!);
  const armKey = () => mergeArmKey(s(), method());
  /** Merge waits for its second press: only while the card is still the one the first press was made on. */
  const confirming = () => armed() !== "" && armed() === armKey() && prMergeable(s());
  const controls = createMemo(() => prControls(s(), props.intent ?? null, !!props.decline));
  const leads = (c: PrControl) => controls()[0] === c;
  /** The bar as Merge was first pressed: its height, kept while Confirm stands in it, whether it had wrapped, whether Cancel goes first to stand where Merge did, and Merge's own width. */
  const [held, setHeld] = createSignal({ height: 0, stacked: false, first: false, width: 0 }, { ownedWrite: true });
  let armedAt = 0;
  /** A press that began with the first one (a double tap, a held Return): neither Confirm nor Cancel takes it. */
  const tooSoon = (e: Event) => e.timeStamp - armedAt < ARM_MS;
  /** The control a step leaves the keyboard on, once it is drawn. */
  const focusOn = (sel: string) => requestAnimationFrame(() => bar?.querySelector<HTMLElement>(sel)?.focus());

  const run = async (e: Event, action: PrAction) => {
    if (busy()) return;
    if (props.beforeSend && !props.beforeSend(e)) return;
    const text = comment().trim();
    if (action === "request_changes" && !text) return;
    setBusy(action);
    setWhy("");
    setDone("");
    const said = await props.act({ action, ...(action === "request_changes" ? { comment: text } : {}), ...(action === "merge" ? { merge_method: method() } : {}) });
    setBusy("");
    // The step this was pressed in leaves the page: the keyboard goes back to the action that opened it.
    const stepped = action === "request_changes" ? !(typeof said === "string" && said) : action === "merge" && armed() !== "";
    setArmed("");
    if (stepped) focusOn(action === "merge" ? ".fpr-merge-b" : ".fpr-changes");
    if (typeof said === "string" && said) return void setWhy(said);
    setDone(typeof said === "string" ? PR_DONE[action] : said.done);
    if (action === "request_changes") {
      setComment("");
      setComposing(false);
    }
  };
  const decline = async (e: Event) => {
    if (!props.decline || busy()) return;
    setBusy("decline");
    setWhy("");
    const said = await props.decline.run(e);
    setBusy("");
    if (said) setWhy(said);
  };
  const compose = () => {
    setComposing(true);
    setPicking(false);
    setWhy("");
    setDone("");
  };
  const leaveCompose = () => {
    setComposing(false);
    setComment("");
    focusOn(".fpr-changes");
  };
  /** Merge pressed: sent, where the ask is the question; else its second press is asked for, the keyboard left on Cancel. */
  const merge = (e: Event) => {
    if (props.direct) return void run(e, "merge");
    if (busy()) return;
    // Cancel stands under the thumb (or the pointer) that pressed Merge, Confirm on the other line or beside it, and
    // nothing on the page moves.
    const pressed = bar?.querySelector<HTMLElement>(".fpr-split");
    const row = [...(pressed?.parentElement?.children ?? [])] as HTMLElement[];
    const under = (x?: HTMLElement) => !!x && x.offsetTop >= row[0]!.offsetTop + row[0]!.offsetHeight;
    const stacked = row.some(under);
    // On two lines, Cancel takes the line Merge was on; on one, the end of it.
    setHeld({ height: bar?.offsetHeight ?? 0, stacked, first: stacked ? !under(pressed ?? undefined) : row[0] === pressed, width: pressed?.offsetWidth ?? 0 });
    armedAt = performance.now();
    setPicking(false);
    setWhy("");
    setDone("");
    setArmed(armKey());
    focusOn(".fpr-confirm-x");
  };
  const disarm = () => {
    setArmed("");
    focusOn(".fpr-merge-b");
  };
  const pick = (m: MergeMethod) => {
    setPicked(m);
    setPicking(false);
    focusOn(".fpr-merge-m");
  };
  /** Escape takes back the step it is pressed in, and nothing behind it. */
  const onEscape = (back: () => void) => (e: KeyboardEvent) => {
    if (e.key !== "Escape" || e.isComposing || busy()) return;
    e.preventDefault();
    e.stopPropagation();
    back();
  };
  /** The merge method's radiogroup: one stop on Tab (the checked one), the arrows, Home and End move the choice and the focus. */
  const roam = (e: KeyboardEvent) => {
    const group = (e.target as HTMLElement | null)?.closest<HTMLElement>(".fpr-seg");
    if (!group) return;
    if (e.key === "Escape") return onEscape(() => pick(method()))(e);
    const next = nextMergeMethod(methods(), method(), e.key, getComputedStyle(group).direction === "rtl");
    if (!next) return;
    e.preventDefault();
    setPicked(next);
    group.querySelector<HTMLButtonElement>(`.fpr-seg-b[data-method="${next}"]`)?.focus();
  };

  const confirmButton = () => (
    <button type="button" class="u-btn pri fpr-confirm-b" aria-busy={busy() === "merge" ? "true" : undefined} disabled={!!busy()} onClick={(e) => void (tooSoon(e) || run(e, "merge"))}>
      <span>{mergeConfirmLabel(method())}</span>
    </button>
  );
  const cancelButton = () => (
    <button type="button" class="u-btn fpr-confirm-x" style={held().first && !held().stacked ? `min-width:${held().width}px` : undefined} disabled={!!busy()} onClick={(e) => void (tooSoon(e) || disarm())}>
      <span>Cancel</span>
    </button>
  );

  return (
    <Show when={prActionsOpen(s())}>
      <section class="fpr-bar" aria-label="Review" style={confirming() ? `min-height:${held().height}px` : undefined} ref={(el: HTMLElement) => void (bar = el)}>
        <Show when={!composing() && !confirming()}>
          <div class="fpr-bar-row">
            <For each={controls()}>
              {(c) => (
                <Switch>
                  <Match when={c === "approve"}>
                    <button type="button" class={["u-btn", "fpr-approve", { pri: leads("approve") }]} aria-busy={busy() === "approve" ? "true" : undefined} disabled={!!busy()} onClick={(e) => void run(e, "approve")}>
                      <span>Approve</span>
                    </button>
                  </Match>
                  <Match when={c === "changes"}>
                    <button type="button" class="u-btn fpr-changes" disabled={!!busy()} onClick={compose}>
                      <span>Request changes</span>
                    </button>
                  </Match>
                  <Match when={c === "merge"}>
                    <div class={["fpr-split", { pri: leads("merge") }]} role="group" aria-label="Merge">
                      <button
                        type="button"
                        class="u-btn fpr-merge-b"
                        aria-busy={busy() === "merge" ? "true" : undefined}
                        disabled={!!busy() || !prMergeable(s())}
                        title={s().state === "draft" ? "A draft is not ready to merge" : undefined}
                        onClick={merge}
                      >
                        <span>{mergeActionLabel(method())}</span>
                      </button>
                      <button
                        type="button"
                        class="fpr-ic fpr-merge-m"
                        title="Merge method"
                        aria-label={`Merge method: ${mergeMethodLabel(method())}`}
                        aria-expanded={picking() ? "true" : "false"}
                        aria-controls={segId}
                        disabled={!!busy() || !prMergeable(s())}
                        onClick={() => {
                          if (!picking()) focusOn('.fpr-seg-b[aria-checked="true"]');
                          setPicking((v) => !v);
                        }}
                      >
                        <Ic i="i-chev" class="u-ic" />
                      </button>
                    </div>
                  </Match>
                  <Match when={c === "decline"}>
                    <button type="button" class="u-btn quiet fpr-decline" aria-busy={busy() === "decline" ? "true" : undefined} disabled={!!busy()} onClick={(e) => void decline(e)}>
                      <span>{props.decline?.label}</span>
                    </button>
                  </Match>
                </Switch>
              )}
            </For>
          </div>
          <Show when={picking() && prMergeable(s())}>
            <div class="fpr-seg" id={segId} role="radiogroup" aria-label="Merge method" onKeyDown={roam}>
              <For each={methods()}>
                {(m) => (
                  <button
                    type="button"
                    role="radio"
                    class="fpr-seg-b"
                    data-method={m}
                    aria-checked={method() === m ? "true" : "false"}
                    tabindex={method() === m ? 0 : -1}
                    disabled={!!busy()}
                    onClick={() => pick(m)}
                  >
                    {mergeMethodLabel(m)}
                  </button>
                )}
              </For>
            </div>
          </Show>
        </Show>
        <Show when={confirming()}>
          <div class="fpr-confirm" data-stacked={held().stacked ? "true" : undefined} role="group" aria-label={mergeConfirmLabel(method())} onKeyDown={onEscape(disarm)}>
            <Show
              when={untrack(() => held().first)}
              fallback={
                <>
                  {confirmButton()}
                  {cancelButton()}
                </>
              }
            >
              {cancelButton()}
              {confirmButton()}
            </Show>
          </div>
        </Show>
        <Show when={composing()}>
          <div class="fpr-compose" role="group" aria-label="Request changes" onKeyDown={onEscape(leaveCompose)}>
            <textarea
              ref={(el: HTMLTextAreaElement) => {
                // Opened, its words take the focus (once it is on the page).
                requestAnimationFrame(() => el.isConnected && el.focus());
              }}
              class="fpr-ta"
              rows={3}
              maxlength={4000}
              spellcheck="true"
              placeholder="What should change"
              aria-label="What should change"
              value={comment()}
              onInput={(e) => setComment((e.currentTarget as HTMLTextAreaElement).value)}
            />
            <div class="fpr-compose-acts">
              <button type="button" class="u-btn quiet fpr-cancel" disabled={busy() === "request_changes"} onClick={leaveCompose}>
                <span>Cancel</span>
              </button>
              <button type="button" class="u-btn pri fpr-send" aria-busy={busy() === "request_changes" ? "true" : undefined} disabled={!!busy() || !comment().trim()} onClick={(e) => void run(e, "request_changes")}>
                <span>Request changes</span>
              </button>
            </div>
          </div>
        </Show>
        <Show when={why()}>
          <PrFault text={why()} />
        </Show>
        <Show when={done()}>
          <PrDone text={done()} />
        </Show>
      </section>
    </Show>
  );
}
