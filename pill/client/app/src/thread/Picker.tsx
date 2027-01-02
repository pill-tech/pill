// The model picker as every screen mounts it (spec 5.4; ruling 41). The model, its harness and its effort are chosen in
// the kit's one picker (`kit/ModelPicker.tsx`): a popover from its chip on the desktop, a sheet on the phone, every
// change applied at once. Where a thread runs is its own chip beside it, never inside it (spec 5.4, "From the app"):
// read from Places (`places.targets`, spec 18 rev 6) when the hub offers targets; the older list of places stands in
// when it offers none.
//
// Opening is instant: the catalogue is worked out once for every picker on the screen (`pickerData.ts`, `baseRows`),
// a shut chip finds its own row through the catalogue's lookups, the desktop's popover leaves the page live (no inert
// walk), and an open picker draws one view (Favourites or one harness), not every model under every harness.

import { For, Show, createEffect, createMemo, createSignal, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { allTargets, coversThread, reachOf, targetLabel } from "@pill/sync";
import type { Reaching, Row } from "@pill/sync";
import { runningOnPlace } from "../queue/placeLoad";
import { Listbox, ListboxGroup, ListboxGroupLabel, ListboxItem } from "@ui-sdk/solid/listbox";
import { Popover, PopoverContent, PopoverTrigger } from "@ui-sdk/solid/popover";
import { useModel } from "../model";
import { phone } from "../route";
import { Ic, cap, str } from "../ui";
import { useRow } from "../sync";
import { useTargets } from "../settings/useTargets";
import type { TargetScope } from "../settings/useTargets";
import { onAddressChange } from "../kit/frame";
import { ModelPicker, staysUp, stoodAway, useStand, useStandWidth, useUnseen, wentTo } from "../kit/ModelPicker";
import type { CloseWhy } from "../kit/ModelPicker";
import { readValue, sameValue } from "../kit/modelPick";
import type { PickRow, PickValue } from "../kit/modelPick";
import { isOn, serves } from "./modelHarnesses";
import { onPark, onUnpark, useParked } from "./parked";
import { usePickerData } from "./pickerData";
import { rowsFor, withModel, withPlace } from "./pickRows";
import { holdPage } from "./scrollHold";
import { LOST_TARGET, agentManagedAt, agentManagedNodeOf, mobilityLock, placeBeforeTargets, placeChoiceBeforeTargets, sandboxRunsThreads, sandboxTargetName, showPlacePicker, startsStuck, targetWords, vmMachine, unlistedTarget } from "./execLocation";
import type { MobilityLock } from "./execLocation";
import { groupSaid, targetSaid } from "./targetSaid";
import { offeredChain } from "./failover";
import type { FailoverChain } from "./failover";
import { FailoverBadge, FailoverOrder } from "./FailoverBadge";
import { effectivePickerReaching } from "../settings/threadReach";
import { AgentManagedPill, useExecEnv } from "./ExecBadge";
import { afterFonts } from "../md/codeStop";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/composer";
import type { Key } from "../i18n/types";

export { withModel, withPlace } from "./pickRows";

export interface Choice {
  model: string | null;
  harness: string | null;
  effort: string | null;
  /** The speed (service tier) picked: none (`null`, or left out) is Standard. */
  speed?: string | null;
  /** The source picked, for a harness on several (OpenCode, Pi): none is the first of them that runs the model. */
  source?: string | null;
  place: string | null;
  /** Where it runs (`sandbox:…`, `vm:…`, `node:…`); null: its role's, else its project's, else the workspace's. */
  target?: string | null;
}

/** The least room (px) a model's name, or a lone place's, is cut to on the choice line: some eight letters. With less, its mark says it. */
const NAME_LEAST = 64;
/** The least of a locked machine's name (px), beside an Isolated VM's badge. With less ("St…") the badge stands alone. */
const MACHINE_LEAST = 40;

/** An Isolated VM, after its machine's name. Never said to a screen reader: what holds it says "Isolated VM" whole. */
const VmBadge = () => (
  <span class="u-mp-place-v" aria-hidden="true">
    VM
  </span>
);

/**
 * The work the choice of where it runs is for, and the target it inherits when it names none. `home`: where it
 * starts while nothing is picked (a project's new discussions), shown even while that target is unavailable, so
 * the choice says where the hub sends it.
 */
export type Where = TargetScope & { inherited?: string | null; home?: string | null };

/**
 * A place's words in the open list: its name, then a quiet hint beside it. Providers tried in order stack instead: the
 * first with how many stand behind it (so it never reads as that provider alone), the hint, then the rest in order.
 */
function PlaceWords(props: { label: string; hint?: string; chain: FailoverChain | null }): JSX.Element {
  const hint = () => (
    <Show when={props.hint}>
      <span class="sr">, </span>
      <span class="pka">{props.hint}</span>
    </Show>
  );
  return (
    <Show
      when={props.chain}
      fallback={
        <>
          <span class="pkn">{props.label}</span>
          {hint()}
        </>
      }
    >
      {(c) => (
        <>
          <span class="pkn">
            <span class="pkfn">{c().primary}</span>
            <FailoverBadge count={c().count} />
          </span>
          {hint()}
          <span class="sr">, </span>
          <FailoverOrder class="pka" failovers={c().failovers} />
        </>
      )}
    </Show>
  );
}

const hintSaid = (available: boolean): string | undefined => (available ? undefined : t("composer.place.unavailable"));

/** Each open place sheet's mark on its own panel, so the page hold knows what may still scroll. */
let pickers = 0;

/**
 * While `open()`, the page behind holds still (`holdPage`): only the panel marked `data-pkhold={id}` may scroll. Let go
 * when it closes or the picker goes.
 */
function useHold(open: () => boolean, id: string): void {
  createEffect(open, (o) => {
    if (!o) return;
    return holdPage(() => document.querySelector(`[data-pkhold="${id}"]`));
  });
}

/**
 * Brings the place chosen into sight in a list with more than it has room for: about its middle, a whole row or a group's
 * name at its top. Only the list scrolls: never the panel, whose name stays in sight, nor the page (as `scrollIntoView`
 * would).
 */
function showChosen(list: HTMLElement): void {
  const row = list.querySelector<HTMLElement>(":is([data-selected],[aria-selected=true])");
  if (!row) return;
  // Its rows start under the band its top fades in.
  const lead = parseFloat(getComputedStyle(list).paddingTop) || 0;
  const topOf = (e: HTMLElement) => e.offsetTop - list.offsetTop - lead;
  const top = topOf(row), room = list.clientHeight - lead;
  const middle = top - (room - row.offsetHeight) / 2;
  const starts = [...list.querySelectorAll<HTMLElement>("[role=option],.pkgl")].map(topOf);
  list.scrollTop = top + row.offsetHeight <= room ? 0 : Math.min(top, ...starts.filter((y) => y >= middle));
}

/**
 * `reaching`: the work the choice is for. Only places, and models of accounts
 * (a harness's sign-in or an API provider), whose reach covers it are offered
 * (a model no account lists is left in: a harness's own sign-in serves it).
 * `reachingIncomplete`: the device's copy could not read it whole (a parent not
 * come yet, removed, or past what it watches): the hub's (`places.targets`
 * `reaching`) is read instead, where it has said it. `reachingPending`: only a
 * parent not come yet, so `reaching` is the loaded part's: it still says what to
 * list, but not that a target set is lost.
 */
/**
 * `clear`: the name of a first option that picks no model (back to what it inherits); its trigger then reads `none`.
 * `side`: where the popovers open: `top` from a composer's chip (one that places work, `where`), else `bottom`.
 * `onClose`: told whenever the open model picker (or the place or lock popover) closes (Escape, a press outside, a pick that ends it, its Close), but
 *   not when the picker is unmounted while open (an unmount says no close), as when the work turns place-only
 *   (`modelless`) under an open picker. `away`: the focus has no chip to go back to (`stoodAway`). `left`: whichever
 *   was open (the model picker too) closed because the address changed under it, or the place or lock popover because its
 *   thread went out of sight or its chip went: nobody closed it, so a phone's keyboard is not to be raised for it. `to`: the
 *   control a person went to instead, which has the focus (`wentTo`).
 * `only`: the models it may offer at all (Dictation's cleanup: only models an account serves).
 * `harnesses`: the harnesses it may offer them under (a system job's: only those that run it bare, `runsBare`).
 * `stand`: what an open picker stands on while its chip is not drawn (`useStand`): a composer's own box.
 * `modelless`: only where it runs (a project's threads talk to the hive). `placeless`: only the model.
 * `allowSpeed`: whether a speed may be picked (left out, yes); false where the hub takes none (a cleanup's model).
 * `allowSource`: whether the source may be picked (left out, no): only a thread's and a role's commands take one.
 * `revert`: counts the picks refused: each puts an open model picker back on `value` (`ModelPicker`).
 * `heading`: where a pick on its way to the hub takes it: a pick back to `value` is then a change, and that pick again none.
 */
export function Picker(props: { value: Choice; heading?: PickValue | null; revert?: number; onChange: (c: Choice) => void; allowSpeed?: boolean; allowSource?: boolean; placeless?: boolean; modelless?: boolean; label?: string | ((v: PickValue, row: PickRow | null) => string); none?: string; clear?: string; side?: "top" | "bottom"; reaching?: Reaching; reachingIncomplete?: boolean; reachingPending?: boolean; where?: Where; only?: (model: Row) => boolean; harnesses?: (harness: string) => boolean; onClose?: (away: boolean, left?: boolean, to?: Element | null) => void; opener?: (open: (mine?: boolean) => boolean) => void; stand?: () => HTMLElement | null | undefined }): JSX.Element {
  const m = useModel();
  // Targets only for a picker that places work; the others never read them.
  const targets = untrack(() => props.where && !props.placeless) ? useTargets(() => ({ project: props.where?.project ?? null, thread: props.where?.thread ?? null, fresh: props.where?.fresh === true })) : () => null;
  const hasTargets = () => (targets()?.groups.length ?? 0) > 0;
  // Shown even while its machine is offline (its row says Unavailable): the hub still sends new discussions there. A
  // cloud sandbox the answer does not list (`sandbox:auto` with one provider that runs threads) still takes them while
  // a provider runs threads (as the hub checks a discussion target: `targets.rs` `check`).
  const home = () => {
    const h = props.where?.home;
    const t = naming();
    if (!h || !t) return null;
    if (allTargets(t).some((x) => x.target === h)) return h;
    return h.startsWith("sandbox:") && ((m.workspace()?.sandbox_providers as Row[] | undefined) ?? []).some(sandboxRunsThreads) ? h : null;
  };
  // What is shown as chosen: the pick, else where it starts while nothing is picked.
  const shown = () => props.value.target ?? home();
  // A target's words as the answer lists them; a cloud sandbox it does not list, as the header says it (never "Any
  // place", nor where it would otherwise inherit, for a thread set to run in one).
  const named = (target: string | null | undefined) => {
    const t = naming();
    return t && target ? targetLabel(t, target) || sandboxTargetName(target, m.workspace(), t) : "";
  };
  const targetName = () => named(shown());
  const inheritedName = () => named(props.where?.inherited);
  // A target picked before that the targets do not list: a pool of cloud sandboxes ("Cloud sandbox"), else one no
  // longer offered (its machine revoked or disconnected). Kept and said, never read as where it inherits, so the member
  // sees it and can move it. Before the targets answer, as the rows say it (`placeBeforeTargets`).
  const unlisted = () => (waiting() ? (before()?.unlisted ?? null) : hasTargets() ? unlistedTarget(targets(), props.value.target, m.workspace()) : null);
  // A target as an order of providers, when it is one: as the answer lists it, else (a list of providers it never
  // lists) by the providers' own names.
  const chainOf = (target: string | null | undefined): FailoverChain | null => {
    const t = naming();
    if (!t || !target) return null;
    return targetLabel(t, target) ? offeredChain(allTargets(t), target) : (targetWords(target, [], m.workspace())?.chain ?? null);
  };
  const unlistedChain = () => (unlisted() === LOST_TARGET ? null : chainOf(props.value.target));
  // The accounts, the harnesses, the catalogue and how each runs now, read once for every picker on the screen.
  const d = usePickerData(m);
  const accounts = d.accounts;
  // A place's room counts the running threads: watched once a picker that shows places is drawn.
  if (untrack(() => !props.placeless || props.modelless)) d.placing();
  const hold = `pk${++pickers}`;
  // The work's reach: the device's, else the hub's while the device's copy cannot read it whole.
  const reaching = () => effectivePickerReaching(props.reaching, props.reachingIncomplete, targets()?.reaching);
  const inReach = (row: Row | undefined) => {
    const at = reaching();
    return !at || coversThread(reachOf(row), at);
  };
  // In reach: an account that is on and serves it reaches the work. One no account serves is the harnesses' to say
  // (`couldRun`); one served only by accounts that are off, or out of reach, is not offered.
  const servable = (model: Row) => {
    if (!reaching()) return true;
    const by = accounts().filter((a) => serves(a, model));
    return !by.length || by.some((a) => isOn(a) && inReach(a));
  };
  // The rows this picker offers: the shared catalogue itself when it offers every model (no reach, no `only`), else
  // that catalogue filtered by model. Lazy: worked out only when the picker opens (`ModelPicker` reads its rows then),
  // never while it is shut; a shut chip finds its row through the shared lookups (`index`).
  const filtered = createMemo(
    () => {
      const only = props.only;
      return rowsFor(d.baseRows(), m.models(), (model) => servable(model) && (!only || only(model)), props.harnesses);
    },
    { lazy: true },
  );
  const rows = () => (reaching() || props.only || props.harnesses ? filtered() : d.baseRows());
  const side = () => props.side ?? (props.where ? "top" : "bottom");
  const place = () => m.places().find((p) => p.id === props.value.place);
  // A place's room: how many more threads it takes now (board 16a: "1 free").
  const running = d.running;
  const room = (p: Row) => {
    if (p.state !== "on") return p.state === "off" ? t("composer.place.off") : cap(str(p.state));
    // As the hub counts its slots: a cloud sandbox's run is at no place, and a top-level assistant main thread takes none.
    const busy = runningOnPlace(running(), str(p.id), str(m.workspace()?.assistant_thread) || null);
    return t("composer.place.free", { n: String(Math.max(0, Number(p.at_once ?? 0) - busy)) });
  };
  // The places a thread can be pinned to: those in its reach.
  const pickable = () => m.places().filter((p) => inReach(p));
  // Where it runs is offered only when there is a choice: two targets a thread can run on (a job-only cloud sandbox
  // is none), or one already set that the member must be able to see and clear; a hub that offers none leaves the
  // places to say. Until the targets are read, the synced rows say whether there is a choice, counted for the same
  // work the hub's answer is for (the thread, and only what it can stay on once it lives on a node; else the project's
  // reach), so a workspace with one shows the picker at once and work with a single target never flashes it. Only a
  // picker that places work reads them.
  const readsTargets = untrack(() => !!props.where && !props.placeless);
  const env = readsTargets ? useExecEnv() : null;
  // The thread's row, for the node it lives on: its pane already holds it, so it is read at once.
  const threadRow = readsTargets ? useRow("thread", () => props.where?.thread ?? null) : () => null;
  // Not answered yet: the synced rows stand for the answer, for whether there is a choice, for the chip's name and for
  // the list it opens, so what a press finds is what the chip said, and stays under the finger when the answer comes.
  const waiting = () => readsTargets && targets() === null;
  const fromRows = () => ({
    nodes: env!.nodes(),
    workspace: env!.workspace(),
    offline: env!.offline(),
    places: m.places(),
    where: props.where,
    thread: threadRow(),
    reached: reaching() ? inReach : null,
    target: props.value.target,
    home: props.where?.home,
    inherited: props.where?.inherited,
  });
  // While a parent has not come yet, the reach is the loaded part's: the list offers what that reaches, but a target set
  // out of it is still named, never called lost. With one missing (swept, say) it fails closed, and every machine would
  // read as out of reach: what is said and listed leaves the reach out then. The hub's own comes with its answer, and it
  // refuses a pick the work does not reach.
  const before = createMemo(() => {
    if (!waiting()) return null;
    const rows = fromRows();
    if (!props.reachingIncomplete) return placeBeforeTargets(rows);
    return placeBeforeTargets(props.reachingPending ? { ...rows, reachUnsettled: true } : { ...rows, reached: null });
  });
  /** The targets as this picker lists them: the hub's answer, else what the rows say it will be. */
  const listed = () => targets() ?? before()?.targets ?? null;
  /** The targets it names a place by: the same, but for one the work may yet reach (`placeBeforeTargets`, `naming`). */
  const naming = () => targets() ?? before()?.naming ?? null;
  const showPlaceChoice = () => {
    const t = targets();
    if (waiting()) return placeChoiceBeforeTargets({ ...fromRows(), offered: before()?.naming });
    const known = t && t.groups.length ? t : null;
    // Where new work would start is unavailable (a job-only sandbox as a project's discussions' target): kept, so it
    // can be moved.
    if (known && startsStuck(known, props.where?.home, props.where?.inherited)) return true;
    return showPlacePicker(known, pickable(), props.value.target, props.value.place);
  };
  const places = () => (
    <Listbox class="pkl" aria-label={t("composer.place.place")} value={props.value.place ?? ""} onValueChange={(v: string | null) => props.onChange(withPlace(props.value, { place: v || null }))}>
      <ListboxItem value="">
        <span class="pkn">{t("composer.place.any")}</span>
        <span class="pka">{t("composer.place.byRules")}</span>
      </ListboxItem>
      <For each={pickable()}>
        {(p) => (
          <ListboxItem value={str(p.id)}>
            <span class="pkn">{str(p.name)}</span>
            <span class="sr">, </span>
            <span class="pka">{room(p)}</span>
          </ListboxItem>
        )}
      </For>
    </Listbox>
  );
  // Where it runs, grouped as Places groups it. The first choice names nothing, so the thread runs where its
  // project's (or the workspace's) new runs start; it says where that is.
  const where = () => (
    <Listbox class="pkl" aria-label={t("composer.place.where")} value={shown() ?? ""} onValueChange={(v: string | null) => props.onChange(withPlace(props.value, { target: v || null }))}>
      <ListboxItem value="" class={chainOf(props.where?.inherited) ? "pkfr" : undefined}>
        <PlaceWords label={targetSaid(inheritedName()) || t("composer.place.anywhere")} hint={t("composer.place.startsHere")} chain={chainOf(props.where?.inherited)} />
      </ListboxItem>
      <Show when={unlisted()}>
        {(label) => (
          <ListboxItem value={props.value.target!} class={unlistedChain() ? "pkfr" : undefined}>
            <PlaceWords label={targetSaid(label())} chain={unlistedChain()} />
          </ListboxItem>
        )}
      </Show>
      <For each={listed()?.groups ?? []}>
        {(g) => (
          <ListboxGroup>
            <ListboxGroupLabel class="pkgl">{groupSaid(g.name)}</ListboxGroupLabel>
            <For each={g.targets}>
              {(t) => (
                <ListboxItem value={t.target} disabled={!t.available && t.target !== shown()} class={chainOf(t.target) ? "pkfr" : undefined}>
                  <PlaceWords label={targetSaid(t.label)} hint={hintSaid(t.available)} chain={chainOf(t.target)} />
                </ListboxItem>
              )}
            </For>
          </ListboxGroup>
        )}
      </For>
    </Listbox>
  );
  /** Whether it chooses among targets; a hub that answers with none leaves its places to choose from. */
  const byTarget = () => waiting() || hasTargets();
  const whereWord = () => t(byTarget() ? "composer.place.where" : "composer.place.place");
  // Where it runs: its own chip, beside the model's (or alone, with no model to pick), and only when there is a choice.
  const [popOpen, setPopOpen] = createSignal(false);
  const [lockOpen, setLockOpen] = createSignal(false);
  // Opened by a caller that moves the focus itself once it closes: ui-sdk moves none (kit/ModelPicker.tsx `opener`).
  const [mine, setMine] = createSignal(false, { ownedWrite: true });
  // Closed by what is under it, not by a person: said as such, once, and only if one was open.
  const shutPlaces = () => {
    if (!untrack(popOpen) && !untrack(lockOpen)) return;
    setPopOpen(false);
    setLockOpen(false);
    props.onClose?.(false, true);
  };
  // On a phone the place popover is a sheet over the page: the page behind holds still under it too.
  useHold(() => popOpen() && phone(), hold);
  // The chip that says where it runs, locked or not: one at a time.
  const placeEl = () => document.querySelector<HTMLElement>(`[data-pkline="${hold}"]`);
  const popStand = useStand(popOpen, placeEl, () => props.stand?.());
  const popWidth = useStandWidth(popOpen, popStand);
  const [popBox, setPopBox] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  useUnseen(popOpen, popBox, () => (setPopOpen(false), props.onClose?.(stoodAway(popStand))));
  // It opens with the place chosen in sight. Until a person does anything in it, each size its placement gives the list
  // (the room over the composer) shows it again, and so do the targets as they come; from then on the scroll is theirs.
  let reveal: (() => void) | undefined;
  createEffect(
    () => (popOpen() ? popBox() : null),
    (el) => {
      if (!el || typeof ResizeObserver === "undefined") return;
      let touched = false;
      const touch = () => void (touched = true);
      reveal = () => {
        const list = touched ? null : el.querySelector<HTMLElement>(".pkl");
        if (list) showChosen(list);
      };
      const seen = new ResizeObserver(() => reveal?.());
      seen.observe(el);
      const does = ["wheel", "pointerdown", "keydown"];
      for (const type of does) el.addEventListener(type, touch, { passive: true });
      return () => {
        reveal = undefined;
        seen.disconnect();
        for (const type of does) el.removeEventListener(type, touch);
      };
    },
  );
  // The place chip shown: where there is a choice, beside the model's (or alone). A chip that goes while its popover
  // is open takes the open state (and the page hold) with it, and does not open again by itself should it come back.
  // A thread bound to an Agent-Managed server stays there: never a choice of where, its server said in a pill instead.
  const managed = createMemo(() => {
    if (!readsTargets) return null;
    const t = threadRow();
    const n = agentManagedNodeOf(t, env!.nodes());
    return n ? agentManagedAt(n, str(t?.state) === "running" && !!str(t?.node)) : null;
  });
  // A thread moves mid-thread wherever it reaches (Thread Mobility), but for an Isolated VM's thread and a contact's
  // conversation: their chip says where it runs, locked, and why (`mobilityLock`), and offers nothing to pick. A VM's
  // is always said (it is worth knowing); a contact's only where there would be a choice.
  const lock = () => {
    if (!readsTargets || !props.where?.thread || managed()) return null;
    const t = threadRow();
    if (!t || str(t.id) !== props.where.thread) return null;
    const l = mobilityLock({ thread: t, inherited: props.where.inherited, nodes: env!.nodes(), workspace: env!.workspace(), label: (target) => (targets() ? targetLabel(targets()!, target) : "") });
    return l && (l.kind === "vm" || showPlaceChoice()) ? l : null;
  };
  const placeShown = () => (props.modelless || !props.placeless) && !managed() && !lock() && showPlaceChoice();
  const lockShown = () => (props.modelless || !props.placeless) && !!lock();
  createEffect(placeShown, (shown) => {
    if (!shown && untrack(popOpen)) shutPlaces();
  });
  // Its place (where it last ran) is said only by a hub that offers no targets, never while the answer is on its way
  // (#64000 m3: a thread opened again read "This Mac" for a moment, then "Any place").
  const placeName = () => (hasTargets() ? targetSaid(unlisted() ?? (targetName() || inheritedName())) || t("composer.place.anyPlace") : waiting() ? targetSaid(before()?.words ?? "") || t("composer.place.anyPlace") : place() ? str(place()!.name) : t("composer.place.anyPlace"));
  // What the chip says is an order of providers: the first, how many stand behind it, and the whole order as its name
  // and tooltip. The same choice `placeName` makes, in its parts.
  const placeChain = createMemo(() => {
    if (waiting()) return before()?.chain ?? null;
    if (!hasTargets()) return null;
    if (unlisted()) return unlistedChain();
    return chainOf(targetName() ? shown() : props.where?.inherited);
  });
  // The machine, where the place said is its Isolated VM: drawn as its name and the badge, said whole.
  const placeVm = createMemo(() => (!env || unlisted() || placeChain() ? "" : vmMachine(targetName() ? shown() : inheritedName() ? props.where?.inherited : null, env.nodes(), env.workspace())));
  const placeSaid = () => t("composer.place.said", { where: whereWord(), place: placeChain()?.full ?? placeName() });
  // Whether part of the locked place's name is not drawn, as last fitted (below): its tooltip says it whole then.
  const [lockCut, setLockCut] = createSignal(false);
  // The choice line never wraps (spec 7.2): where the chips do not fit, the effort's word leaves the model chip first
  // (and the failovers' word the place's, its count kept), then the place's name is cut to about five letters, and only
  // then the model's name. The row they stand in is stepped through those (`data-pk-fit`, picker-rows.css) until it
  // fits, whenever its width or their words change. Alone (no model to pick) the place's chip is never wider than its
  // row, so it is its name being cut short that says it does not fit, and the word is the one thing to give. A model's
  // name with no room to say it goes last, for its mark.
  // Beside a locked place the model's chip steps in as ever, by its own name being cut (it is what shrinks, so the row
  // never overflows). An Isolated VM's keeps its badge at any width and gives up its lock before a letter of either name
  // (`data-pk-lock="name"`), then its machine's name: cut, and under `MACHINE_LEAST` gone whole ("badge").
  // Compared first (a memo: an effect runs again on any change it reads, equal or not): the rows behind these words are
  // told again and again as threads are switched, and each fitting is several layouts.
  const parked = useParked();
  let fitAgain: (() => void) | undefined;
  onUnpark(parked, () => fitAgain?.());
  const chipWords = createMemo(() => (placeShown() || lockShown() ? [props.modelless ? "alone" : "", props.value.model, props.value.effort, props.allowSpeed === false ? null : props.value.speed, props.allowSource ? props.value.source : null, lock()?.kind, lock() ? targetSaid(lock()!.label) : placeVm(), placeChain()?.full ?? placeName()].join("\u0001") : null));
  createEffect(
    chipWords,
    (words) => {
      if (words === null) return;
      const alone = words.startsWith("alone");
      const chip = document.querySelector<HTMLElement>(`[data-pkline="${hold}"]`);
      const row = chip?.parentElement;
      if (!row) return;
      const name = chip.querySelector<HTMLElement>(".u-mp-place-n");
      const said = () => row.querySelector<HTMLElement>(":scope > .u-mp-chip > .u-mp-chip-n");
      const cut = (e: HTMLElement | null) => !!e && e.scrollWidth > e.clientWidth + 1;
      // The model's chip is never wider than its row either: with the place's not drawn beside it (a phone's row while
      // there are words to steer), its own name being cut is what says so.
      const over = () => (alone ? !!name && name.scrollWidth > name.clientWidth : row.scrollWidth > row.clientWidth + 1 || (!chip.getClientRects().length && cut(said())));
      const held = chip.dataset.locked !== undefined;
      const inVm = held && chip.dataset.vm !== undefined;
      // Beside a lock, to a fraction of a pixel: `scrollWidth` and `clientWidth` are whole ones, so a name half of one
      // short would pass for whole, drawn with its ellipsis already.
      const wide = (e: HTMLElement) => e.getBoundingClientRect().width;
      const short = (e: HTMLElement | null) => {
        if (!e) return false;
        const r = document.createRange();
        r.selectNodeContents(e);
        return r.getBoundingClientRect().width > wide(e) + 0.05;
      };
      const nameCut = () => (held ? short(name) : !!name && name.scrollWidth > name.clientWidth);
      const tight = () => (held ? short(said()) : over());
      const most = alone ? (held ? 0 : 1) : 3;
      if (alone) row.dataset.pkAlone = "";
      // Cut to a stub ("Choos…"), the model's name says nothing: its mark stands for it (`data-pk-mark`), in a row that
      // draws it so (a composer's, composer-next.css). So does the place's for its own, alone in its row.
      // Beside a lock the words for no model picked (`data-short`) are never cut at all: "Choose…" says nothing at any width.
      const stub = (e: HTMLElement | null) => (held ? short(e) && (e!.dataset.short !== undefined || wide(e!) < NAME_LEAST) : cut(e) && e!.clientWidth < NAME_LEAST);
      // Out of sight (a thread kept for coming back to, shell/keptPanes.ts) it has no width to fit: what it had is kept, and
      // back at the same size nothing is tried again, each try being a layout. Asked meanwhile, it is fitted once back.
      let away = false, asked = false, box = "", drawn = false;
      const fit = () => {
        if (untrack(parked) || !row.getClientRects().length) {
          asked = true;
          return;
        }
        asked = false;
        drawn = chip.getClientRects().length > 0;
        let n = 0;
        row.dataset.pkFit = "0";
        delete row.dataset.pkMark;
        delete row.dataset.pkLock;
        while (n < most && tight()) row.dataset.pkFit = String(++n);
        // Its lock steps aside for the names, and is back if the model's mark alone makes the room.
        const unlock = () => inVm && (nameCut() || tight()) && (row.dataset.pkLock = "name");
        unlock();
        if (alone ? !held && stub(name) : n === 3 && stub(said())) {
          row.dataset.pkMark = "";
          delete row.dataset.pkLock;
          unlock();
        }
        if (inVm && nameCut() && wide(name!) < MACHINE_LEAST) row.dataset.pkLock = "badge";
        if (held) setLockCut(nameCut());
      };
      fit();
      // The model's chip can say something else with the same choice picked (the source it runs on, once a second one
      // runs that model too), and the row's size does not tell of it: what is in the chip is watched, never its size,
      // which each fitting changes. Beside a lock a spoken draft's pill comes and goes as quietly: what stands in that row is watched too.
      const heard = typeof MutationObserver === "undefined" ? null : new MutationObserver(fit);
      const model = row.querySelector(":scope > .u-mp-chip");
      if (model) heard?.observe(model, { subtree: true, childList: true, characterData: true });
      if (held) heard?.observe(row, { childList: true });
      // Nor does the row change size where a phone puts the lock away for words to steer, and back: its icon says so, or an
      // Isolated VM's badge (fitting puts that lock away too), which no fitting resizes. It goes with its whole pane too,
      // and then nothing is tried (the row has no box, or on the way back the lock is drawn as it was fitted).
      const still = held && typeof ResizeObserver !== "undefined" ? chip.querySelector(inVm ? ":scope > .u-mp-place-v" : ":scope > .u-ic") : null;
      const sight = still && new ResizeObserver(() => {
        if (row.getClientRects().length && chip.getClientRects().length > 0 !== drawn) fit();
      });
      sight?.observe(still!);
      // A web font that comes after the first paint changes the chips' widths, not the row's: read again once the faces
      // are in, and as any face loads later (`ready` may have settled before the chips' own face started, #51924 m1).
      const faces = afterFonts(row, fit);
      const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(([e]) => {
        const { width, height } = e!.contentRect;
        if (!width && !height) return void (away = true);
        const same = away && !asked && box === `${width}x${height}`;
        away = false;
        box = `${width}x${height}`;
        if (!same) fit();
      });
      ro?.observe(row);
      // Back at the size it had, no size is told: told afresh, so what was asked meanwhile is fitted.
      fitAgain = () => asked && (ro?.unobserve(row), ro?.observe(row));
      return () => {
        faces();
        ro?.disconnect();
        fitAgain = undefined;
        heard?.disconnect();
        sight?.disconnect();
        delete row.dataset.pkFit;
        delete row.dataset.pkAlone;
        delete row.dataset.pkMark;
        delete row.dataset.pkLock;
      };
    },
  );
  // Its thread out of sight: closed, so a phone's sheet never holds the page still under the thread in its place. So it
  // is as the address changes under it, as the model picker is: a sheet whose chip has stepped out has none to go with.
  onPark(parked, () => shutPlaces());
  onAddressChange(shutPlaces);
  // The lock gone (the thread moved, or its row came), its popover goes with it and never opens again by itself.
  createEffect(
    () => !!lock(),
    (locked) => {
      if (!locked && untrack(lockOpen)) shutPlaces();
    },
  );
  createEffect(
    () => (popOpen() ? [listed(), byTarget(), pickable().length] : null),
    (open) => void (open && reveal?.()),
  );
  // On a phone the lock's popover is a sheet over the page, as the place chip's is: the page behind holds still.
  const lockHold = `${hold}l`;
  const lockStand = useStand(lockOpen, placeEl, () => props.stand?.());
  const lockWidth = useStandWidth(lockOpen, lockStand);
  const [lockBox, setLockBox] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  useUnseen(lockOpen, lockBox, () => (setLockOpen(false), props.onClose?.(stoodAway(lockStand))));
  useHold(() => lockOpen() && phone(), lockHold);
  const whyLocked = (kind: string) => t(kind === "vm" ? "composer.place.vmStays" : "composer.place.byContact");
  // Read through `l`, never once: its words follow the rows as they come (the machine's name once its row is in).
  // Locked: the same chip, its mark a lock, that opens only to say where it runs and why it stays there. Always one
  // place, never an order of providers: a contact is pinned to one (crates/proto `RunsAt`), a VM is one machine's.
  // `title`: an Isolated VM's says its badge in full, any other's only while part of its name is not drawn; never on a
  // phone, where a press opens the sheet that says it.
  const lockedChip = (l: () => MobilityLock) => (
    <Popover open={lockOpen()} onOpenChange={(o: boolean, why?: CloseWhy) => void (staysUp(o, why, props.stand) || (o && setMine(false), setLockOpen(o), !o && props.onClose?.(stoodAway(lockStand, why), false, wentTo(why))))}>
      <PopoverTrigger class="u-btn u-mp-place pkc plc pkc-lock" data-pkline={hold} data-locked={l().kind} data-vm={l().machine ? "" : undefined} aria-label={t("composer.place.locked", { place: targetSaid(l().label), why: whyLocked(l().kind) })} title={(l().machine || lockCut()) && !phone() ? targetSaid(l().label) : undefined}>
        <Ic i="i-lock" class="u-ic" />
        <span class="u-mp-place-n pkcm">{l().machine ?? targetSaid(l().label)}</span>
        <Show when={l().machine}>
          <VmBadge />
        </Show>
      </PopoverTrigger>
      <PopoverContent class={phone() ? "pkp upop pksh plp pkp-lock" : "pkp upop plp pkp-lock"} side={side()} align="start" sideOffset={8} collisionPadding={8} anchor={lockStand()} style={lockWidth()} ref={setLockBox} finalFocus={mine() ? "none" : "trigger"} aria-label={t("composer.place.where")} data-pkhold={lockHold}>
        <div class="pkr">
          <div class="pkpl">
            <p class="pkh">{t("composer.place.where")}</p>
            <dl class="pklk">
              <div>
                <dt>{t("composer.place.runs")}</dt>
                <dd>{targetSaid(l().label)}</dd>
              </div>
              <div>
                <dt>{t("composer.place.move")}</dt>
                <dd>
                  <Ic i="i-lock" class="ic s" />
                  {whyLocked(l().kind)}
                </dd>
              </div>
            </dl>
          </div>
        </div>
      </PopoverContent>
    </Popover>
  );
  const placeChip = () => (
    <Show when={!managed() && showPlaceChoice()} fallback={<Show when={managed()?.agentManaged ? managed() : null}>{(l) => <AgentManagedPill at={l().agentManaged!} detail={l().detail} chip />}</Show>}>
      <Popover open={popOpen()} onOpenChange={(o: boolean, why?: CloseWhy) => void (staysUp(o, why, props.stand) || (o && setMine(false), setPopOpen(o), !o && props.onClose?.(stoodAway(popStand, why), false, wentTo(why))))}>
        {/* The kit's chip (spec 7.2: named "Where it runs:" and the place), as tall and spaced as the model's beside it. */}
        <PopoverTrigger class="u-btn u-mp-place pkc plc" data-pkline={hold} data-vm={placeVm() ? "" : undefined} aria-label={props.modelless && typeof props.label === "string" && props.label ? props.label : placeSaid()} title={placeChain() || (placeVm() && !phone()) ? placeSaid() : undefined}>
          {/* Its mark, for a composer's row too narrow for its name (composer-next.css). */}
          <Ic i="i-server" class="u-mp-place-i" />
          <span class="u-mp-place-n pkcm">{placeChain()?.primary ?? (placeVm() || placeName())}</span>
          <Show when={placeVm()}>
            <VmBadge />
          </Show>
          <Show when={placeChain()}>{(c) => <FailoverBadge count={c().count} />}</Show>
          <Ic i="i-down" class="u-ic" />
        </PopoverTrigger>
        <PopoverContent class={phone() ? "pkp upop pksh plp" : "pkp upop plp"} side={side()} align="start" sideOffset={8} collisionPadding={8} anchor={popStand()} style={popWidth()} ref={setPopBox} finalFocus={mine() ? "none" : "trigger"} aria-label={whereWord()} data-pkhold={hold}>
          <div class="pkr">
            <div class="pkpl">
              <p class="pkh">{whereWord()}</p>
              <Show when={byTarget()} fallback={places()}>
                {where()}
              </Show>
            </div>
          </div>
        </PopoverContent>
      </Popover>
    </Show>
  );
  // Opened by the composer (`/model`): the model picker where it is drawn, else where the work runs (a project's
  // composer, which names no model); false when neither is drawn.
  let openModel: ((mine?: boolean) => boolean) | null = null;
  untrack(() => props.opener)?.((own = false) => {
    if (!props.modelless && openModel?.(own)) return true;
    if (!props.modelless && props.placeless) return false;
    if (lock()) return (setMine(own), setLockOpen(true), true);
    if (!managed() && showPlaceChoice()) return (setMine(own), setPopOpen(true), true);
    return false;
  });
  return (
    <>
      <Show when={!props.modelless}>
        <ModelPicker
          opener={(open) => (openModel = open)}
          stand={() => props.stand?.()}
          rows={rows}
          ready={d.ready}
          settled={d.settled}
          index={d.index}
          favs={d.favs}
          iconOf={d.iconOf}
          value={props.value}
          revert={props.revert}
          // A press on the row already chosen gives an equal value: no change, so nothing is sent (spec 5.4).
          onChange={(v) => {
            if (!sameValue(readValue(v), readValue(props.heading ?? props.value))) props.onChange(withModel(props.value, v));
          }}
          none={props.none}
          clear={props.clear}
          label={props.label}
          side={side()}
          onClose={props.onClose}
          allowSpeed={props.allowSpeed}
          allowSource={props.allowSource}
        />
      </Show>
      <Show when={props.modelless || !props.placeless}>
        <Show when={lock()} fallback={placeChip()}>
          {(l) => lockedChip(l)}
        </Show>
      </Show>
    </>
  );
}
