// A project's Roles, a page of its own from the project's sidebar (`#/p/<project>/roles`): a flat ledger of the
// project's roles on the page's ground. A strip at the top says the fleet at a glance (how many roles, how many of
// their threads run, the turns waiting for their room, and where a role runs that names no place of its own), then a
// hairline row per role: its pal standing beside who it is and when to use it (two lines until More), what it runs
// on, where its threads run (its own place, else the project's, else the workspace's), and how full it is now (its
// threads running of its `at_once`, and the turns waiting for its room, counted as the hub counts them) with how many
// of its threads run at once. Wide, five columns under their heads; narrower, the controls under who it is. A role is
// added or edited in the kit's sheet.

import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { PlaceTargets, Row } from "@pill/sync";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@ui-sdk/solid/menu";
import { Meter, MeterIndicator, MeterTrack } from "@ui-sdk/solid/meter";
import { AtOnceStepper } from "../kit/AtOnceStepper";
import { Field, Toggle, fieldId } from "../kit/Field";
import { Sheet } from "../kit/Sheet";
import { useModel } from "../model";
import { back, discussBrief, phone } from "../route";
import { backLabel } from "../shell/backLabel";
import { send } from "../sync";
import { Picker } from "../thread/Picker";
import { sourceSaid } from "../thread/effortChoice";
import { sourcesOn } from "../settings/sourcesOn";
import { usePickerData } from "../thread/pickerData";
import { CACHE_HARNESS, runsOnHarness } from "../thread/promptCache";
import { useStartModel } from "../thread/startModel";
import { hasFeature } from "../features";
import { Select } from "../Select";
import { Advanced } from "../settings/Advanced";
import { CACHE_TTLS, ROTATE_ROLE, presetOptions, roleAdvancedChange, roleAdvancedSays } from "../settings/advancedWords";
import { chipSpeedWord } from "../kit/modelPick";
import { RoleBotAvatar } from "../board/RoleBotAvatar";
import { hiveSeed } from "../board/pillPal/traits";
import { useAct } from "../settings/Form";
import { newRole, refineRole } from "../settings/briefs";
import { PlaceTargetPicker, useTargets } from "../settings/PlaceTargetPicker";
import { Ic, cap, str } from "../ui";
import { atOnceOf, fill } from "./capacity";
import type { RoleLoad } from "./capacity";
import { useProjectRoles, useRoleLoads } from "./load";
import { inheritedParts, inheritedSaid, whereArgs } from "./where";
import { FailoverBadge } from "../thread/FailoverBadge";
import type { Inherited } from "./where";
import { SyncChromeStatus, SyncOfflineBar } from "../shell/InitialSync";

const ROLE_HELP: Record<string, string> = {
  hive: "The thread you talk to. It starts, hands out and tracks the project's other threads.",
  workhorse: "Takes the tasks Hive hands out when no other role fits.",
};

/** Live role stages at once: the rest stay cached stills until hovered or focused. */
const LIVE_ROLES = 6;

/** A pal's height in its row: full form beside the words; smaller where the list is a phone's width. roles.css keeps the
 *  widths they are drawn at (`--rl-pal`) and centres them (`--rl-pal-y`): change one, change it there. */
const PAL = 54;
const PAL_NARROW = 44;
/** At or under this list width a row stacks (roles.css `rlpl`), and its pal is the smaller one. */
const NARROW = 600;
/** Below this list width the page's actions go under its title, not beside it. */
const CRAMPED = 420;
/** From this list width the rows are five columns (roles.css), and a "Runs on" is too narrow for a chain's whole words. */
const COLUMNS = 980;

/** A role's harness, model, effort and speed (none: Standard), as the model picker takes them. */
export const choiceOf = (r: Row | null | undefined) => ({ model: str(r?.model) || null, harness: str(r?.harness) || null, effort: str(r?.effort) || null, speed: str(r?.speed) || null, source: str(r?.source) || null, place: null });

/** What a role's change says of its source: only one the member picked, and only where several are offered. */
const sourceArgs = (now: { model: string | null; harness: string | null; source?: string | null }, role: Row): { source?: string } => {
  const source = sourcesOn() ? sourceSaid(now, role) : undefined;
  return source ? { source } : {};
};

/** Where a role's threads run, read once for the whole page: every row and the sheet share it. */
type Where = { targets: Accessor<PlaceTargets | null>; inherited: Accessor<Inherited>; tight: Accessor<boolean> };

export function Roles(props: { project: string }): JSX.Element {
  const m = useModel();
  const roles = useProjectRoles(() => props.project);
  const { loads } = useRoleLoads(() => props.project, roles);
  // The sheet: adding a role (no role), or editing one.
  const [sheet, setSheet] = createSignal<{ role: Row | null } | null>(null);
  // A role just made: its stage plays the spawn clip once.
  const [made, setMade] = createSignal<string | null>(null);
  const where = () => str(m.projects().find((p) => p.id === props.project)?.name) || "This project";
  // One read of the places a run can start for the whole page, shared by every row and the sheet.
  const targets = useTargets(() => ({ project: props.project }));
  const inherited = createMemo(() => inheritedParts(targets(), m.projects().find((p) => p.id === props.project), m.workspace()));
  const [width, setWidth] = createSignal(1024);
  const runsAt: Where = { targets, inherited, tight: () => width() >= COLUMNS };
  let ro: ResizeObserver | undefined;
  onCleanup(() => ro?.disconnect());
  const measure = (el: HTMLElement) => {
    if (typeof ResizeObserver !== "function") return;
    // Whole pixels, floored: 600.6 is under 601, as roles.css's `width < 601px` reads it.
    (ro = new ResizeObserver(([e]) => e && setWidth(Math.floor(e.contentRect.width)))).observe(el);
  };
  const cramped = () => width() < CRAMPED;
  const loadOf = (r: Row): RoleLoad => loads().get(str(r.id)) ?? { role: str(r.id), used: 0, waiting: 0, atOnce: atOnceOf(r), full: false };
  const discuss = () => discussBrief(newRole(props.project, where()));
  const actions = () => (
    <span class="rlp-acts">
      <button type="button" class="btn" onClick={discuss}>
        Discuss with Hive
      </button>
      <button type="button" class="btn rl-add" onClick={() => setSheet({ role: null })}>
        Add manually
      </button>
    </span>
  );
  return (
    <div class={{ main: true, rlp: true, s10h: true, s10e: true }}>
      <Show
        when={!phone()}
        fallback={
          <header class="pgh">
            <button type="button" class="ib" aria-label={backLabel()} title={backLabel()} onClick={() => void back()}>
              <Ic i="i-back" />
            </button>
            <h1 class="tt who" id="rl-h">
              Roles
            </h1>
            <SyncChromeStatus />
          </header>
        }
      >
        <header class="mh">
          <h1 id="rl-h">Roles</h1>
          <SyncChromeStatus />
          <Show when={!cramped()}>{actions()}</Show>
        </header>
      </Show>
      <SyncOfflineBar />
      {/* On a phone, or beside the sidebar with little room: the actions under the title, not squeezed beside it. */}
      <Show when={phone() || cramped()}>
        <div class="rlp-bar">{actions()}</div>
      </Show>
      <section class="rlp-sec" aria-labelledby="rl-h" ref={measure}>
        <Show when={roles().length > 0} fallback={<p class="nil">No roles yet</p>}>
          <Summary loads={roles().map(loadOf)} where={inherited()} />
          <div class="rl-led">
            {/* The columns' heads, for the eye: each control says what it is to a screen reader itself. */}
            <div class="rl-hd" aria-hidden="true">
              <span class="rl-hd-r">Role</span>
              <span>Model</span>
              <span>Runs on</span>
              <span>Capacity</span>
            </div>
            <ul class="rlg">
              <For each={roles()} keyed={(r) => str(r.id)}>
                {(r, i) => (
                  <RoleRow
                    role={r()}
                    project={props.project}
                    load={loadOf(r())}
                    still={i() >= LIVE_ROLES}
                    pal={width() <= NARROW ? PAL_NARROW : PAL}
                    spawn={made() === str(r().name)}
                    edit={() => setSheet({ role: r() })}
                    where={runsAt}
                  />
                )}
              </For>
            </ul>
          </div>
        </Show>
      </section>
      <Show when={sheet()} keyed>
        {(s) => (
          <RoleSheet
            project={props.project}
            role={s.role ?? undefined}
            used={s.role ? loadOf(s.role).used : 0}
            where={runsAt}
            done={(name) => {
              setSheet(null);
              if (name) setMade(name);
            }}
          />
        )}
      </Show>
    </div>
  );
}

/** The fleet at a glance, as tokens: how many roles, their threads running, the turns waiting, and where they run. */
function Summary(props: { loads: RoleLoad[]; where: Inherited }): JSX.Element {
  const active = () => props.loads.reduce((n, l) => n + l.used, 0);
  const waiting = () => props.loads.reduce((n, l) => n + l.waiting, 0);
  return (
    <ul class="rl-sum" aria-label="All roles">
      <li>
        <b class="num">{props.loads.length}</b> {props.loads.length === 1 ? "role" : "roles"}
      </li>
      <li>
        <b class="num">{active()}</b> active
      </li>
      <Show when={waiting() > 0}>
        <li class="rl-sum-wait">
          <b class="num">{waiting()}</b> waiting
        </li>
      </Show>
      <li class="rl-sum-at">
        <span>{props.where.word}</span>
        <Show when={props.where.at}>
          {" "}
          <Show when={props.where.chain} fallback={<b>{props.where.at}</b>}>
            {(c) => (
              <span class="rl-sum-ch" role="img" title={c().full} aria-label={c().full}>
                <b>{c().primary}</b>
                <FailoverBadge count={c().count} />
              </span>
            )}
          </Show>
        </Show>
      </li>
    </ul>
  );
}

function RoleRow(props: { role: Row; project: string; load: RoleLoad; still: boolean; pal: number; spawn: boolean; edit: () => void; where: Where }): JSX.Element {
  const label = () => cap(str(props.role.name));
  const lid = `rl-${str(props.role.id)}`;
  const fixed = () => !!props.role.project_role;
  const desc = () => str(props.role.text).trim() || (fixed() ? (ROLE_HELP[str(props.role.name).toLowerCase()] ?? "") : "");
  const { why, act } = useAct("Not removed");
  // Up to six live stages at once; the rest are cached stills until hovered or focused.
  const [hot, setHot] = createSignal(false, { ownedWrite: true });
  // Its menu: refine it in a new discussion with Hive, or remove it at once (a project's Hive and Workhorse stay).
  const more = (value: string) => {
    if (value === "refine") discussBrief(refineRole(props.project, props.role, desc()));
    if (value === "remove") void act("role.remove", { role: str(props.role.id) });
  };
  return (
    <li class="rlc pal-plinth" aria-labelledby={lid} data-full={props.load.full ? "" : undefined} onPointerEnter={() => setHot(true)} onFocusIn={() => setHot(true)}>
      <div class="rls" data-spawn={props.spawn ? "" : undefined}>
        <RoleBotAvatar role={str(props.role.name)} harness={str(props.role.harness) || null} seed={hiveSeed(str(props.role.name), props.project)} size={props.pal} live still={props.still && !hot()} interactive spawn={props.spawn} edge />
      </div>
      <div class="rlb">
        <div class="rlh">
          <b id={lid}>{label()}</b>
          <Show when={props.role.reads_only}>
            <span class="rl-tag">Read only</span>
          </Show>
        </div>
        <Show when={desc()}>
          <Clamped text={desc()} label={label()} />
        </Show>
      </div>
      {/* What it runs on and where: a column each when wide; side by side under the name, wrapping, when narrow. */}
      <div class="rl-ctl">
        <span class="rlm" role="group" aria-labelledby={lid}>
          <span class="cr mc">
            <Picker
              placeless
              allowSource={sourcesOn()}
              none="Choose a model"
              label={(v, row) => [`${label()}'s harness, model and effort`, chipSpeedWord(row, v)].filter(Boolean).join(", ")}
              value={choiceOf(props.role)}
              // The speed is always said with its model: Standard as empty, which clears the role's own.
              onChange={(c) => c.model && send("role.update", { role: str(props.role.id), model: c.model, harness: c.harness, effort: c.effort, speed: c.speed ?? "", ...sourceArgs(c, props.role) })}
            />
          </span>
        </span>
        <RunsAt role={props.role} label={label()} where={props.where} />
      </div>
      <div class="rl-cap rl-load" data-full={props.load.full ? "" : undefined}>
        <Readout load={props.load} />
        <Bar load={props.load} label={label()} />
        <AtOnce role={props.role} used={props.load.used} label={label()} />
      </div>
      <span class="rla">
        <button type="button" class="btn rl-edit" aria-label={`Edit ${label()}`} onClick={() => props.edit()}>
          Edit
        </button>
        <Menu onAction={more}>
          <MenuTrigger class="ib" aria-label={`More for ${label()}`}>
            <Ic i="i-more" />
          </MenuTrigger>
          <MenuContent class="pop upop" side="bottom" align="end" sideOffset={4} collisionPadding={8}>
            <MenuItem class="mi" value="refine">
              Refine with Hive
            </MenuItem>
            <Show when={!fixed()}>
              <MenuItem class="mi" value="remove">
                Remove
              </MenuItem>
            </Show>
          </MenuContent>
        </Menu>
      </span>
      {/* Why a removal was refused: a line of its own under the row, from the name's edge, never widening the actions. */}
      <Show when={why()}>
        <span class="q rl-why" role="alert">
          {why()}
        </span>
      </Show>
    </li>
  );
}

/**
 * When to use a role, two lines until More: a long one never stretches its row. More shows only when it is cut. The
 * cut is the eye's alone (the whole text is there for a screen reader), so the button says no more than it does. Its
 * name starts with the word it shows (WCAG 2.5.3, label in name), so "click More" by voice finds it among the names
 * that start with More.
 */
function Clamped(props: { text: string; label: string }): JSX.Element {
  const [open, setOpen] = createSignal(false);
  const [cut, setCut] = createSignal(false);
  let ro: ResizeObserver | undefined;
  let el: HTMLElement | undefined;
  onCleanup(() => ro?.disconnect());
  // Cut while shut: measured when its box resizes, when its words change (a shorter text in the same box), and when
  // it shuts again (words shortened while it was open).
  const measure = () => el && !open() && setCut(el.scrollHeight > el.clientHeight + 1);
  const later = () => void requestAnimationFrame(() => measure());
  createEffect(() => props.text, later);
  createEffect(open, (o) => void (o || later()));
  const watch = (p: HTMLElement) => {
    el = p;
    if (typeof ResizeObserver === "function") (ro = new ResizeObserver(() => measure())).observe(p);
    queueMicrotask(measure);
  };
  return (
    <div class="rl-when">
      <p class="rl-desc" data-open={open() ? "" : undefined} ref={watch}>
        {props.text}
      </p>
      <Show when={cut() || open()}>
        <button type="button" class="rl-more" aria-label={open() ? `Show less of when to use ${props.label}` : `More of when to use ${props.label}`} onClick={() => setOpen(!open())}>
          {open() ? "Show less" : "More"}
        </button>
      </Show>
    </div>
  );
}

/** A role's load in words, as a screen reader hears it (the meter's value) and as `No limit` roles read it. */
const loadWords = (l: RoleLoad): string =>
  `${l.atOnce === null ? `${l.used} active` : `${l.used} of ${l.atOnce} active`}${l.full ? ", at capacity" : ""}${l.waiting ? `, ${l.waiting} waiting` : ""}`;

/**
 * How full a role is, as figures: `30 / 30`, or `2 active` with no limit (the stepper under it says No limit), and
 * the turns waiting for its room at the line's end. With a limit the meter says it all to a screen reader, so the
 * figures are the eye's alone.
 */
function Readout(props: { load: RoleLoad }): JSX.Element {
  return (
    <p class="rl-ld num" aria-hidden={props.load.atOnce !== null ? "true" : undefined}>
      <span dir={props.load.atOnce === null ? undefined : "ltr"}>{props.load.atOnce === null ? `${props.load.used} active` : `${props.load.used} / ${props.load.atOnce}`}</span>
      <Show when={props.load.waiting > 0}>
        <span class="rl-wait">{props.load.waiting} waiting</span>
      </Show>
    </p>
  );
}

/** The meter under it, filled to its limit; with no limit there is no meter and nothing drawn, only its place kept (roles.css). */
function Bar(props: { load: RoleLoad; label: string }): JSX.Element {
  return (
    <Show when={fill(props.load) !== null} fallback={<span class="rl-tr rl-open" aria-hidden="true" />}>
      <Meter class="rl-bar" value={props.load.used} min={0} max={props.load.atOnce ?? 1} aria-label={`${props.label}: threads active`} getValueLabel={() => loadWords(props.load)}>
        <MeterTrack class="rl-tr">
          <MeterIndicator class="rl-in" />
        </MeterTrack>
      </Meter>
    </Show>
  );
}

/**
 * Where a role's threads run, chosen in place: a place of its own, or what it inherits (the project's, else the
 * workspace's). Inheriting, its row says the word alone (`Project default`), quietly: the strip at the top says where
 * that is. The choice shows at once and holds while the hub takes it; refused, it goes back and says why.
 *
 * `data-ptr`: a pointer pressed it last, so its focus is not the keyboard's and roles.css draws none. A `<select>` matches
 * `:focus-visible` after a click too (Chromium and WebKit), so CSS alone cannot tell. The next key pressed anywhere takes
 * it off, never the focus leaving: a window left and come back to focuses the select again with no key pressed, and a
 * swipe begun on it presses it with no focus to leave, then Tab may come to it.
 */
function RunsAt(props: { role: Row; label: string; where: Where }): JSX.Element {
  const cur = () => str(props.role.target) || null;
  const [shown, setShown] = createSignal<string | null>(cur(), { ownedWrite: true });
  createEffect(cur, (c) => void setShown(c));
  const { why, act } = useAct("Not changed");
  const [pressed, setPressed] = createSignal(false, { ownedWrite: true });
  const unpress = () => window.removeEventListener("keydown", onKey, true);
  const onKey = (e: KeyboardEvent) => {
    // A shortcut, or a modifier alone, is no move to the keyboard; Tab is with any (Safari's Option Tab).
    if (e.key !== "Tab" && (e.metaKey || e.ctrlKey || e.altKey || e.key === "Shift")) return;
    setPressed(false);
    unpress();
  };
  const onPress = () => {
    setPressed(true);
    window.addEventListener("keydown", onKey, true);
  };
  onCleanup(unpress);
  const change = async (next: string | null) => {
    if (next === shown()) return;
    setShown(next);
    if (!(await act("role.update", whereArgs(str(props.role.id), next)))) setShown(cur());
  };
  return (
    <span class="rl-at" data-inherit={shown() ? undefined : ""} data-ptr={pressed() ? "" : undefined} onPointerDown={onPress}>
      <PlaceTargetPicker value={shown()} none={props.where.inherited().word} short={props.where.tight()} label={`Where ${props.label} runs`} targets={props.where.targets()} onChange={(t) => void change(t)} />
      <Show when={why()}>
        <span class="q rl-atn" role="status">
          {why()}
        </span>
      </Show>
    </span>
  );
}

/**
 * A role's limit, stepped or typed in place (kit/AtOnceStepper): saved once a step or typing ends, so a held step sends
 * its last number alone. No limit is the empty field and its floor; a step up from it starts from what runs now, so it
 * never cuts a busy role short.
 */
function AtOnce(props: { role: Row; used: number; label: string }): JSX.Element {
  const cur = () => atOnceOf(props.role);
  // The stepper tells changes alone, against what it last told: `cur()` takes each save a moment later (sync draws
  // `role.update` of the limit at once, `sync/src/predict.ts`, over the worker's round trip), so a change back in that
  // moment (+ from no limit, then − at once) must not be checked against it here. Drawn ahead, `cur()` is the member's
  // last word while the answers land, so saves the hub merges into one row leave nothing told behind. Answers whether
  // the hub took it: a refusal shows the hub's value again.
  const save = (next: number | null) =>
    send("role.update", next === null ? { role: str(props.role.id), clear: ["at_once"] } : { role: str(props.role.id), at_once: next }).answer.then((a) => a.ok);
  return <AtOnceStepper class="rl-ao" tell="commit" value={cur()} used={props.used} label={props.label} onChange={save} />;
}

/**
 * Adds or edits a project's role in the kit's sheet: its name, when to use it, its model, where it runs, how many of
 * its threads run at once, whether it only reads, and under Advanced its Claude Code threads' prompt cache and when an
 * idle thread starts afresh. A project's Hive and Workhorse keep their names.
 */
function RoleSheet(props: { project: string; role?: Row; used: number; where: Where; done: (made?: string) => void }): JSX.Element {
  const editing = () => !!props.role;
  const fixed = () => !!props.role?.project_role;
  const [name, setName] = createSignal(fixed() ? cap(str(props.role?.name)) : str(props.role?.name));
  const [text, setText] = createSignal(str(props.role?.text));
  const [model, setModel] = createSignal(choiceOf(props.role));
  const [atOnce, setAtOnce] = createSignal<number | null>(props.role ? atOnceOf(props.role) : 2);
  const [readsOnly, setReadsOnly] = createSignal(!!props.role?.reads_only);
  const [runsAt, setRunsAt] = createSignal<string | null>(str(props.role?.target) || null);
  const { why, busy, act } = useAct(editing() ? "Not saved" : "Not added");
  const id = fieldId("rl-sh");
  // Advanced: only where the hub offers it. The prompt cache is Claude Code's alone: asked while the role runs on it, by
  // its own pick or by what new work starts on. Left as it was while the role runs on another harness.
  const advanced = () => hasFeature("token_efficiency_settings_ui");
  const wasTtl = str(props.role?.prompt_cache_ttl);
  const wasRotate = Number(props.role?.auto_rotate_over ?? 0) || 0;
  const [ttl, setTtl] = createSignal(wasTtl);
  const [rotate, setRotate] = createSignal(wasRotate);
  const app = useModel();
  const pickerData = usePickerData(app);
  const starts = useStartModel(app, () => advanced() && !model().harness && !model().model);
  const caches = createMemo(() => runsOnHarness(pickerData.index(), model(), starts.model()) === CACHE_HARNESS);
  const rotateOptions = createMemo(() => presetOptions(ROTATE_ROLE, rotate()));
  const tuned = () => (advanced() ? roleAdvancedChange(props.role ?? {}, caches() ? ttl() : wasTtl, rotate()) : { set: {}, clear: [] });
  const can = () => !!name().trim() && !busy();
  const save = async () => {
    const m = model();
    if (editing() && props.role) {
      // What was set and is now empty is cleared, not left as it was.
      const clear: string[] = [];
      if (!m.model && props.role.model) clear.push("model");
      if (!m.harness && props.role.harness) clear.push("harness");
      if (!m.effort && props.role.effort) clear.push("effort");
      if (!text().trim() && str(props.role.text).trim()) clear.push("text");
      if (!atOnce()) clear.push("at_once");
      if (!runsAt() && props.role.target) clear.push("target");
      const more = tuned();
      clear.push(...more.clear);
      const ok = await act("role.update", {
        role: str(props.role.id),
        // A project's Hive and Workhorse keep their names.
        ...(fixed() ? {} : { name: name().trim() }),
        // "When to use" is the role's text (the hub reads `when_to_use` as it; both at once is refused).
        ...(text().trim() ? { text: text().trim() } : {}),
        ...(m.model ? { model: m.model } : {}),
        ...(m.harness ? { harness: m.harness } : {}),
        ...(m.effort ? { effort: m.effort } : {}),
        // A speed picked is said; one the role had and the pick leaves at Standard is cleared (empty).
        ...(m.model && (m.speed || str(props.role.speed)) ? { speed: m.speed ?? "" } : {}),
        ...(m.model ? sourceArgs(m, props.role) : {}),
        ...(atOnce() ? { at_once: atOnce() } : {}),
        ...(runsAt() && runsAt() !== str(props.role.target) ? { target: runsAt() } : {}),
        reads_only: readsOnly(),
        ...more.set,
        ...(clear.length ? { clear } : {}),
      });
      if (ok) props.done();
      return;
    }
    const ok = await act("role.create", {
      scope: { kind: "project", project: props.project },
      name: name().trim(),
      text: text().trim(),
      ...(m.model ? { model: m.model } : {}),
      ...(m.harness ? { harness: m.harness } : {}),
      ...(m.effort ? { effort: m.effort } : {}),
      ...(m.model && m.speed ? { speed: m.speed } : {}),
      ...(m.model && m.source && sourcesOn() ? { source: m.source } : {}),
      ...(atOnce() ? { at_once: atOnce() } : {}),
      ...(readsOnly() ? { reads_only: true } : {}),
      ...(runsAt() ? { target: runsAt() } : {}),
      ...tuned().set,
    });
    if (ok) props.done(name().trim());
  };
  return (
    <Sheet
      open
      wide
      class="rl-sh"
      title={editing() ? `Edit ${cap(str(props.role?.name))}` : "Add a role"}
      onClose={() => props.done()}
      // A phone opens on its Close, never on a field that raises the keyboard over the sheet.
      initialFocus={phone() ? undefined : fixed() ? ".rl-sh textarea" : ".rl-sh input.u-input"}
      foot={
        <>
          <button type="button" class="u-btn" onClick={() => props.done()}>
            Cancel
          </button>
          <button type="submit" form={`${id}-f`} class="u-btn pri" disabled={!name().trim()} aria-busy={busy() ? "true" : undefined}>
            {editing() ? "Save" : "Add role"}
          </button>
        </>
      }
    >
      <form
        id={`${id}-f`}
        class="rl-shf"
        aria-label={editing() ? "Edit role" : "Add a role"}
        novalidate
        onKeyDown={(e) => {
          // Enter in the at-once field settles the number; it never sends the form.
          if (e.key === "Enter" && (e.target as Element | null)?.closest?.(".nst")) e.preventDefault();
        }}
        onSubmit={(e) => {
          e.preventDefault();
          if (can()) void save();
        }}
      >
        <Field label="Name" value={name()} onInput={setName} placeholder="Reviewer" required disabled={fixed()} />
        <Field
          label="When to use"
          value={text()}
          onInput={setText}
          multiline
          // A project's Hive and Workhorse, left empty, use their built-in words: the placeholder says them.
          placeholder={(fixed() && ROLE_HELP[str(props.role?.name).toLowerCase()]) || "Pull requests that touch release scripts or schema migrations, before merge."}
          hint="Written for the other agents: when they should hand work to this role."
        />
        <div class="rl-shp">
          <div class="rl-shr">
            <span class="rl-shk">Model</span>
            <span class="cr mc">
              <Picker placeless allowSource={sourcesOn()} none="Choose a model" label={(v, row) => ["Model", chipSpeedWord(row, v)].filter(Boolean).join(", ")} value={model()} onChange={(c) => setModel({ model: c.model, harness: c.harness, effort: c.effort, speed: c.speed ?? null, source: c.source ?? null, place: null })} />
            </span>
          </div>
          <div class="rl-shr">
            <span class="rl-shk" id={`${id}-w`}>
              Runs on
            </span>
            <span class="rl-at">
              {/* Half the sheet wide beside the model (roles.css `.rl-shp`), where "failovers" would be cut short; a phone gives it the whole line. */}
              <PlaceTargetPicker value={runsAt()} none={inheritedSaid(props.where.inherited(), !phone())} noneTitle={props.where.inherited().chain?.full} labelledby={`${id}-w`} targets={props.where.targets()} onChange={setRunsAt} />
            </span>
          </div>
        </div>
        <div class="rl-shr">
          <span class="rl-shk">At once</span>
          {/* Its presses are named by the role (More Tester threads at once); a role not yet named reads as the new role. */}
          <AtOnceStepper label={name().trim() || "new role"} value={atOnce()} used={props.used} onChange={setAtOnce} />
        </div>
        <Toggle label="Read only" hint={readsOnly() ? "Reads the project folder, never edits it" : "Edits files in a worktree of its own"} checked={readsOnly()} onChange={setReadsOnly} />
        <Show when={advanced()}>
          <Advanced id={`${id}-adv`} says={roleAdvancedSays(caches() ? ttl() : "", rotate())}>
            <div class="rl-shp">
              <Show when={caches()}>
                <div class="rl-shr">
                  <span class="rl-shk" id={`${id}-c`}>
                    Prompt cache lifetime
                  </span>
                  <span class="rl-at">
                    <Select aria-labelledby={`${id}-c`} value={ttl()} options={CACHE_TTLS} onChange={setTtl} />
                  </span>
                </div>
              </Show>
              <div class="rl-shr">
                <span class="rl-shk" id={`${id}-r`}>
                  Fresh session when idle over
                </span>
                <span class="rl-at">
                  <Select aria-labelledby={`${id}-r`} value={String(rotate())} options={rotateOptions()} onChange={(v) => setRotate(Number(v))} />
                </span>
              </div>
            </div>
          </Advanced>
        </Show>
        <Show when={why()}>
          <p class="u-note fault" role="alert">
            <Ic i="i-fault" class="u-ic" />
            <span>{why()}</span>
          </p>
        </Show>
      </form>
    </Sheet>
  );
}
