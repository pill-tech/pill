// A project's Roles as redesigned (drawn where the hub offers it: RolesScreen.tsx), a page of its own from the project's sidebar (`#/p/<project>/roles`): a flat ledger of the
// project's roles on the page's ground. A strip at the top says the fleet at a glance (how many roles, how many of
// their threads run, the turns waiting for their room, and where a role runs that names no place of its own), then a
// hairline row per role: who it is and when to use it (two lines), what it runs on and how many stand behind that, where
// its threads run (its own place, else the project's, else the workspace's), and how many run now, beside how many of
// them run at once. Roles whose tasks the hub starts none of stand after the rest, under a head of their own. Wide,
// the rows are columns under their heads; narrower, the controls under who it is. A row opens the role on a page of
// its own (`#/p/<project>/roles/<role>`, RolePage.tsx), where everything else is set; a role is added in the kit's
// sheet (AddRole.tsx).

import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@ui-sdk/solid/menu";
import { Meter, MeterIndicator, MeterTrack } from "@ui-sdk/solid/meter";
import { useModel } from "../model";
import { back, discussBrief, go, hashOf, phone, place } from "../route";
import { backLabel } from "../shell/backLabel";
import { plainWords } from "../shell/refusals";
import { send } from "../sync";
import { RoleBotAvatar } from "../board/RoleBotAvatar";
import { hiveSeed } from "../board/pillPal/traits";
import { newRole, refineRole } from "../settings/briefs";
import { fallbacksOf } from "../settings/effortPick";
import type { FallbackPick } from "../settings/effortPick";
import { useTargets } from "../settings/PlaceTargetPicker";
import { Ic, cap, str } from "../ui";
import { AddRole } from "./AddRole";
import { atOnceOf, fill, startsItself } from "./capacity";
import type { RoleLoad } from "./capacity";
import { AtOnce, RunsAt, RunsOn, useRunsOn } from "./controls";
import type { Where } from "./controls";
import { copyName, heldBy } from "./facts";
import type { Held } from "./facts";
import { useProjectRoles, useRoleLoads } from "./load";
import { ROLE_HELP, RolePage } from "./RolePage";
import { StillUsed } from "./StillUsed";
import { inheritedParts } from "./where";
import { FailoverBadge } from "../thread/FailoverBadge";
import type { Inherited } from "./where";
import { SyncChromeStatus, SyncOfflineBar } from "../shell/InitialSync";

/** Live role stages at once: the rest stay cached stills until hovered or focused. */
const LIVE_ROLES = 6;

/** A pal's height in its row: full form beside the words; smaller where the list is a phone's width. roles-ux.css keeps the
 *  widths they are drawn at (`--rl-pal`) and centres them (`--rl-pal-y`): change one, change it there. */
const PAL = 54;
const PAL_NARROW = 44;
/** At or under this list width a row stacks (roles-ux.css `rlpl`), and its pal is the smaller one. */
const NARROW = 600;
/** Below this list width the page's actions go under its title, not beside it. */
const CRAMPED = 420;
/** From this list width the rows are columns (roles-ux.css), and a "Runs on" is too narrow for a chain's whole words. */
const COLUMNS = 980;

/** When to use a role: its own words, else what a project's Hive or Workhorse is for. */
const wordsOf = (r: Row): string => str(r.text).trim() || (r.project_role ? (ROLE_HELP[str(r.name).toLowerCase()] ?? "") : "");

/** A role's page. */
const pageOf = (project: string, role: Row) => ({ project, screen: { kind: "roles" as const, role: str(role.id) } });

export function RolesLedger(props: { project: string }): JSX.Element {
  const m = useModel();
  const roles = useProjectRoles(() => props.project);
  const { loads } = useRoleLoads(() => props.project, roles);
  // The sheet: an empty role (`null`), or a copy of one.
  const [adding, setAdding] = createSignal<{ from: Row | null } | null>(null);
  // A role the hub would not remove, and what holds it. Kept here, not in its row: turning its auto start off moves the
  // row to the other list at once, and what the hub then answers is said in the same dialog.
  const [stuck, setStuck] = createSignal<{ role: string; held: Held } | null>(null);
  const holding = createMemo(() => {
    const s = stuck();
    const role = s && roles().find((r) => str(r.id) === s.role);
    return role ? [{ role, held: s!.held }] : [];
  });
  // A role just made: its stage plays the spawn clip once.
  const [made, setMade] = createSignal<string | null>(null);
  const where = () => str(m.projects().find((p) => p.id === props.project)?.name) || "This project";
  // One read of the places a run can start for the whole screen, shared by every row, a role's page and the sheet.
  const targets = useTargets(() => ({ project: props.project }));
  const inherited = createMemo(() => inheritedParts(targets(), m.projects().find((p) => p.id === props.project), m.workspace()));
  const [width, setWidth] = createSignal(1024);
  const runsAt: Where = { targets, inherited, tight: () => width() >= COLUMNS };
  let ro: ResizeObserver | undefined;
  onCleanup(() => ro?.disconnect());
  const measure = (el: HTMLElement) => {
    if (typeof ResizeObserver !== "function") return;
    // Whole pixels, floored: 600.6 is under 601, as roles-ux.css's `width < 601px` reads it.
    ro?.disconnect();
    (ro = new ResizeObserver(([e]) => e && setWidth(Math.floor(e.contentRect.width)))).observe(el);
  };
  const cramped = () => width() < CRAMPED;
  const loadOf = (r: Row): RoleLoad => loads().get(str(r.id)) ?? { role: str(r.id), used: 0, waiting: 0, atOnce: atOnceOf(r), full: false };

  // The role opened on its own page, kept as the screen is left so the ledger is never drawn on the way out.
  const at = createMemo<string | null>((was) => {
    const s = place().screen;
    return s.kind === "roles" ? (s.role ?? null) : (was ?? null);
  });
  const open = () => roles().find((r) => str(r.id) === at());
  const [renaming, setRenaming] = createSignal(false, { ownedWrite: true });
  // The two share one pane: a page starts at its top with its name focused, and the ledger comes back where it was left,
  // on the row that was opened.
  let main: HTMLElement | undefined;
  let left = 0;
  createEffect(at, (id, was) => {
    if (id === (was ?? null) || !main) return;
    setRenaming(false);
    if (id && !was) left = main.scrollTop;
    const pane = main;
    requestAnimationFrame(() => {
      if (!pane.isConnected) return;
      pane.scrollTop = id ? 0 : left;
      const to = id ? pane.querySelector<HTMLElement>(".rp-name") : pane.querySelector<HTMLElement>(`.rx-go[data-role="${CSS.escape(was ?? "")}"]`);
      to?.focus({ preventScroll: true });
    });
  });

  // The roles whose ready tasks the hub starts by itself, and the ones Hive places each task of, each in the project's order.
  const started = createMemo(() => roles().filter(startsItself));
  const placed = createMemo(() => roles().filter((r) => !startsItself(r)));
  const list = (of: Accessor<Row[]>, before: number) => (
    <For each={of()} keyed={(r) => str(r.id)}>
      {(r, i) => (
        <RoleRow
          role={r()}
          project={props.project}
          load={loadOf(r())}
          still={before + i() >= LIVE_ROLES}
          pal={width() <= NARROW ? PAL_NARROW : PAL}
          spawn={made() === str(r().name)}
          where={runsAt}
          duplicate={() => setAdding({ from: r() })}
          held={(role, held) => setStuck({ role, held })}
        />
      )}
    </For>
  );
  /** A role removed from its page: back to the list, unless the member has gone somewhere else since. */
  const gone = (role: string) => {
    const at = place();
    if (at.project === props.project && at.screen.kind === "roles" && at.screen.role === role) go({ project: props.project, screen: { kind: "roles" } }, { replace: true });
  };
  const discuss = () => discussBrief(newRole(props.project, where()));
  const actions = () => (
    <span class="rlp-acts">
      <button type="button" class="btn rx-act" onClick={discuss}>
        Discuss with Hive
      </button>
      <button type="button" class="btn rl-add rx-act" onClick={() => setAdding({ from: null })}>
        Add manually
      </button>
    </span>
  );
  const backTo = () => (
    <button type="button" class="ib" aria-label={backLabel()} title={backLabel()} onClick={() => void back()}>
      <Ic i="i-back" />
    </button>
  );
  /** A role's name in the bar, with what else is done to it at the bar's end. */
  const named = () => (
    <>
      <h1 id="rl-h" class={phone() ? "tt who rp-name" : "rp-name"} tabindex="-1">
        <bdi>{open() ? cap(str(open()!.name)) : "Role"}</bdi>
      </h1>
      <SyncChromeStatus />
      {/* Each role's own: why one was not removed is never said on another's page. */}
      <For each={open() ? [open()!] : []} keyed={(r) => str(r.id)}>
        {(r) => <RoleMenu role={r()} project={props.project} duplicate={() => setAdding({ from: r() })} rename={() => setRenaming(true)} gone={gone} held={(role, held) => setStuck({ role, held })} class="rp-more" />}
      </For>
    </>
  );
  return (
    <div class={{ main: true, rlp: true, s10h: true, s10e: true, "rlp-one": !!at() }} ref={(el) => (main = el)}>
      <Show
        when={at()}
        fallback={
          <>
            <Show
              when={!phone()}
              fallback={
                <header class="pgh">
                  {backTo()}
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
                <div class="rx-led">
                  {/* The columns' heads, for the eye: each control says what it is to a screen reader itself. */}
                  <div class="rx-hd" aria-hidden="true">
                    <span class="rx-hd-r">Role</span>
                    <span>Model</span>
                    <span>Runs on</span>
                    <span>Capacity</span>
                  </div>
                  <ul class="rxg">{list(started, 0)}</ul>
                  {/* Roles whose tasks the hub starts none of (Hive places each): kept apart, after the ones it does. */}
                  <Show when={placed().length > 0}>
                    <h2 class="rx-gh" id="rx-off">
                      Auto start off <span class="num">{placed().length}</span>
                    </h2>
                    <ul class="rxg rxg-off" aria-labelledby="rx-off">
                      {list(placed, started().length)}
                    </ul>
                  </Show>
                </div>
              </Show>
            </section>
          </>
        }
      >
        <Show when={phone()} fallback={<header class="mh rp-mh">{[backTo(), named()]}</header>}>
          <header class="pgh rp-mh">{[backTo(), named()]}</header>
        </Show>
        <SyncOfflineBar />
        <section class="rlp-sec" aria-labelledby="rl-h" ref={measure}>
          {/* A role removed, or an address kept from before: said once the project's roles are here to tell. */}
          {/* Each role's page is its own: words written on one and not yet saved never stand on another's. */}
          <For each={open() ? [open()!] : []} keyed={(r) => str(r.id)} fallback={<Show when={roles().length > 0}><p class="nil">This role is gone</p></Show>}>
            {(r) => <RolePage role={r()} project={props.project} load={loadOf(r())} where={runsAt} renaming={renaming()} renamed={() => setRenaming(false)} />}
          </For>
        </section>
      </Show>
      <Show when={adding()} keyed>
        {(a) => (
          <AddRole
            project={props.project}
            from={a.from ?? undefined}
            name={a.from ? copyName(cap(str(a.from.name)), roles().map((r) => str(r.name))) : undefined}
            where={runsAt}
            done={(name) => {
              setAdding(null);
              if (name) setMade(name);
            }}
          />
        )}
      </Show>
      <For each={holding()} keyed={(h) => str(h.role.id)}>
        {(h) => {
          const id = untrack(() => str(h().role.id));
          return <StillUsed role={h().role} project={props.project} held={h().held} close={() => setStuck((s) => (s?.role === id ? null : s))} />;
        }}
      </For>
    </div>
  );
}

/**
 * What else is done to a role: refined in a new discussion with Hive, copied, renamed (on its page), or removed at once. A
 * project's Hive and Workhorse keep their names and stay. A removal the hub refuses says what still holds the role
 * (`held`: StillUsed.tsx).
 */
function RoleMenu(props: { role: Row; project: string; duplicate: () => void; rename?: () => void; gone?: (role: string) => void; held: (role: string, held: Held) => void; class?: string }): JSX.Element {
  const label = () => cap(str(props.role.name));
  const fixed = () => !!props.role.project_role;
  const [why, setWhy] = createSignal("");
  // Removed at once; refused for what still holds it, that is shown and what can be done instead. Any other refusal is
  // said in place. The answer may come late: what holds the role is asked about only on the screen it was asked from.
  const remove = async () => {
    const role = str(props.role.id);
    const from = hashOf(place());
    setWhy("");
    try {
      const a = await send("role.remove", { role }).answer;
      if (a.ok) return props.gone?.(role);
      const reason = str((a as { reason?: unknown }).reason);
      const h = heldBy(reason);
      if (!h) setWhy(plainWords(reason, "Not removed"));
      else if (hashOf(place()) === from) props.held(role, h);
    } catch {
      setWhy("Not removed");
    }
  };
  const more = (value: string) => {
    if (value === "refine") discussBrief(refineRole(props.project, props.role, wordsOf(props.role)));
    if (value === "duplicate") props.duplicate();
    if (value === "rename") props.rename?.();
    if (value === "remove") void remove();
  };
  return (
    <>
      <span class={props.class ? `rxa ${props.class}` : "rxa"}>
        <Menu onAction={more}>
          <MenuTrigger class="ib" aria-label={`More for ${label()}`}>
            <Ic i="i-more" />
          </MenuTrigger>
          <MenuContent class="pop upop" side="bottom" align="end" sideOffset={4} collisionPadding={8}>
            <MenuItem class="mi" value="refine">
              Refine with Hive
            </MenuItem>
            <MenuItem class="mi" value="duplicate">
              Duplicate
            </MenuItem>
            <Show when={props.rename && !fixed()}>
              <MenuItem class="mi" value="rename">
                Rename
              </MenuItem>
            </Show>
            <Show when={!fixed()}>
              <MenuItem class="mi" value="remove">
                Remove
              </MenuItem>
            </Show>
          </MenuContent>
        </Menu>
      </span>
      {/* Why a removal was refused: a line of its own, never widening the actions. */}
      <Show when={why()}>
        <span class="q rx-why" role="alert">
          {why()}
        </span>
      </Show>
    </>
  );
}

/** The fleet at a glance, as tokens: how many roles, their threads running, the turns waiting, and where they run. */
function Summary(props: { loads: RoleLoad[]; where: Inherited }): JSX.Element {
  const active = () => props.loads.reduce((n, l) => n + l.used, 0);
  const waiting = () => props.loads.reduce((n, l) => n + l.waiting, 0);
  return (
    <ul class="rx-sum" aria-label="All roles">
      <li>
        <b class="num">{props.loads.length}</b> {props.loads.length === 1 ? "role" : "roles"}
      </li>
      <li>
        <b class="num">{active()}</b> active
      </li>
      <Show when={waiting() > 0}>
        <li class="rx-sum-wait">
          <b class="num">{waiting()}</b> waiting
        </li>
      </Show>
      <li class="rx-sum-at">
        <span>{props.where.word}</span>
        <Show when={props.where.at}>
          {" "}
          <Show when={props.where.chain} fallback={<b>{props.where.at}</b>}>
            {(c) => (
              <span class="rx-sum-ch" role="img" title={c().full} aria-label={c().full}>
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

function RoleRow(props: { role: Row; project: string; load: RoleLoad; still: boolean; pal: number; spawn: boolean; where: Where; duplicate: () => void; held: (role: string, held: Held) => void }): JSX.Element {
  const label = () => cap(str(props.role.name));
  const on = useRunsOn(() => props.role);
  const lid = `rx-${str(props.role.id)}`;
  // Up to six live stages at once; the rest are cached stills until hovered or focused.
  const [hot, setHot] = createSignal(false, { ownedWrite: true });
  return (
    <li class="rxc pal-plinth" aria-labelledby={lid} data-full={props.load.full ? "" : undefined} onPointerEnter={() => setHot(true)} onFocusIn={() => setHot(true)}>
      <div class="rxs" data-spawn={props.spawn ? "" : undefined}>
        <RoleBotAvatar role={str(props.role.name)} harness={str(props.role.harness) || null} seed={hiveSeed(str(props.role.name), props.project)} size={props.pal} live still={props.still && !hot()} interactive spawn={props.spawn} edge />
      </div>
      <div class="rxb">
        <div class="rxh">
          {/* The name is the way into the role; the row round its controls is its press (roles-ux.css, `.rx-go::after`). */}
          <b id={lid}>
            <a class="rx-go" data-role={str(props.role.id)} href={hashOf(pageOf(props.project, props.role))}>
              {label()}
              <Ic i="i-chev" class="ic s" />
            </a>
          </b>
          <Show when={props.role.reads_only}>
            <span class="rx-tag">Read only</span>
          </Show>
        </div>
        <Show when={wordsOf(props.role)}>
          <p class="rx-desc">{wordsOf(props.role)}</p>
        </Show>
      </div>
      {/* What it runs on and where: a column each when wide; side by side under the name, wrapping, when narrow. */}
      <div class="rx-ctl">
        <span class="rx-on">
          <span class="rxm" role="group" aria-labelledby={lid}>
            <RunsOn on={on} label={label()} />
          </span>
          <FallbackCount list={fallbacksOf(props.role)} href={hashOf(pageOf(props.project, props.role))} open={() => go(pageOf(props.project, props.role))} />
          {/* Why what it runs on was not changed: under the model it was asked of. */}
          <Show when={on.why()}>
            <span class="q rx-why" role="alert">
              {on.why()}
            </span>
          </Show>
        </span>
        <RunsAt role={props.role} label={label()} where={props.where} />
      </div>
      <div class="rx-cap rx-load" data-full={props.load.full ? "" : undefined} data-idle={props.load.used === 0 && props.load.waiting === 0 ? "" : undefined}>
        <Readout load={props.load} />
        <Bar load={props.load} label={label()} />
        <AtOnce role={props.role} used={props.load.used} label={label()} />
      </div>
      <RoleMenu role={props.role} project={props.project} duplicate={props.duplicate} held={props.held} />
    </li>
  );
}

/**
 * How many models stand behind a role's own for while it is down or refuses, as a small pill beside it, drawn as the
 * strip's failovers are (thread/FailoverBadge.tsx). Which they are, in the order it tries them, is said to a pointer that
 * rests on it and to a screen reader, and set on the role's page: a press goes there (`open`), as one on the row round it
 * does, and one that asks a link for a new tab (Cmd or Ctrl, the middle button) opens it in one (`href`). No link of its
 * own: the role's name is the row's one stop for the keyboard. None: nothing, it waits.
 */
function FallbackCount(props: { list: readonly FallbackPick[]; href: string; open: () => void }): JSX.Element {
  const said = () => `${props.list.length === 1 ? "Fallback" : "Fallbacks in order"}: ${props.list.map((f) => f.model).join(", ")}`;
  const apart = () => void window.open(new URL(props.href, location.href).href, "_blank", "noopener");
  const press = (e: MouseEvent) => {
    if (e.metaKey || e.ctrlKey) apart();
    else if (!e.shiftKey && !e.altKey) props.open();
  };
  return (
    <Show when={props.list.length}>
      <span
        class="rx-fb"
        role="img"
        title={said()}
        aria-label={said()}
        onClick={press}
        // The middle button would start the browser's own scrolling here, as over anything that is no link.
        onMouseDown={(e) => e.button === 1 && e.preventDefault()}
        onAuxClick={(e) => e.button === 1 && apart()}
      >
        <span class="u-mp-place-b" aria-hidden="true">
          {`+${props.list.length}`}
          <span class="rx-fb-w">{props.list.length === 1 ? " fallback" : " fallbacks"}</span>
        </span>
      </span>
    </Show>
  );
}

/** A role's load in words, as a screen reader hears it (the meter's value) and as `No limit` roles read it. */
const loadWords = (l: RoleLoad): string =>
  `${l.atOnce === null ? `${l.used} active` : `${l.used} of ${l.atOnce} active`}${l.full ? ", at capacity" : ""}${l.waiting ? `, ${l.waiting} waiting` : ""}`;

/**
 * How many of a role's threads run, and the turns waiting for its room. Its limit is the stepper's alone, on the same
 * line, so no row says one number twice. With a limit the meter says it all to a screen reader, so the figures are the
 * eye's alone.
 */
function Readout(props: { load: RoleLoad }): JSX.Element {
  return (
    <p class="rx-ld num" aria-hidden={props.load.atOnce !== null ? "true" : undefined}>
      <span>{`${props.load.used} active`}</span>
      <Show when={props.load.waiting > 0}>
        <span class="rx-wait">{props.load.waiting} waiting</span>
      </Show>
    </p>
  );
}

/** The meter under them, filled to the limit; with no limit, no meter at all: its track is kept for the row's rhythm. */
function Bar(props: { load: RoleLoad; label: string }): JSX.Element {
  return (
    <Show when={fill(props.load) !== null} fallback={<span class="rx-tr rx-open" aria-hidden="true" />}>
      <Meter class="rx-bar" value={props.load.used} min={0} max={props.load.atOnce ?? 1} aria-label={`${props.label}: threads active`} getValueLabel={() => loadWords(props.load)}>
        <MeterTrack class="rx-tr">
          <MeterIndicator class="rx-in" />
        </MeterTrack>
      </Meter>
    </Show>
  );
}
