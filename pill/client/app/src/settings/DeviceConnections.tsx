// Settings, Devices, Connections (and This device's own page): every way this screen reaches its hub
// (`docs/places.md`, "Many ways in"), in the order the person put them. The line goes on the best that answers, and
// moves to a better one without going offline; or it stays on the way the person pinned. Ways the hub offers are a
// click away; any other is typed in, and asked which hub it is before it is kept. Nothing is dialled that was not
// added here. Drawn from the kit as the other pages of Devices are: a way is a row like any other in Settings, its name
// and how it stands (in words, never a dot) over where it points, one control at the end, and the rest behind its `⋯`.

import { For, Show, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { mixedContentBlocked, routesOf, wayOf } from "@pill/sync";
import type { Route, RouteStatus } from "@pill/sync";
import { Switch } from "@ui-sdk/solid/switch";
import { useModel } from "../model";
import { editHub, hubConfig, pageSecure, status, the, trustHubKey, useRouteNow } from "../sync";
import { KIND_NAME, addRoute, moveRoute, pinRoute, removeRoute, savedOf, setRouteOn, viaWords, wayOfSaved } from "../hubConfig";
import type { HubConfig, SavedRoute } from "../hubConfig";
import { onHubsComputer, signInAgain } from "../shell/link";
import { getPlatform } from "../platform";
import { Btn } from "../kit/Button";
import { Field } from "../kit/Field";
import type { MenuLine } from "../kit/Menu";
import { Sec } from "../kit/Row";
import { toast } from "../kit/Toast";
import { Ic } from "../ui";
import { LMore } from "./DetailParts";
import { Why, uid } from "./Form";
import { typedRoute, typedWay } from "./manualRoute";

/** How a way stands, in a word or two; the one in use says so. */
export function stateWords(s: RouteStatus | undefined, inUse: boolean, on: boolean): string {
  if (!on) return "Off";
  if (inUse) return s?.rttMs !== undefined ? `In use, ${s.rttMs} ms` : "In use";
  switch (s?.state) {
    case "ok":
      return s.rttMs !== undefined ? `Ready, ${s.rttMs} ms` : "Ready";
    case "trying":
      return "Connecting";
    case "failed":
      return "Unreachable";
    case "blocked":
      return "Blocked on https";
    case "mismatch":
      return "Another hub";
    case "unverified":
      return "Waiting for hub key";
    default:
      return "Not tried yet";
  }
}

/** Where a way points, for its row: a relay by its host, any other by its address without the feed's scheme noise. */
export function whereOf(r: Pick<SavedRoute, "kind" | "url" | "relay">): string {
  try {
    if (r.kind === "relay") return new URL(r.relay?.relayUrl ?? r.url).host;
    const u = new URL(r.url);
    const scheme = u.protocol === "wss:" ? "https" : "http";
    return `${scheme}://${u.host}${u.pathname === "/" ? "" : u.pathname.replace(/\/$/, "")}`;
  } catch {
    return r.url;
  }
}

/**
 * The way this screen is on, in words, for Devices' row "Connections": the hub's changed key first (nothing goes
 * until the person decides), then signed out, then the way in use, else that it is connecting or offline.
 */
export function connectionWord(): { word: string; fault: boolean } {
  const s = status();
  if (s?.hubKeyChanged) return { word: "Hub key changed", fault: true };
  if (typeof s?.signedOut === "string") return { word: "Signed out", fault: true };
  const via = viaWords(s, hubConfig());
  if (via) return { word: via, fault: false };
  return { word: s?.line === "dialling" ? "Connecting" : "Offline", fault: false };
}

/**
 * A change to the kept ways: made (true), or refused with why in plain words, said where the person acted (another
 * tab signed out, or signed in again: nothing is written, and nothing goes silent).
 */
function editWith(say: (why: string) => void) {
  return (change: (c: HubConfig) => HubConfig): boolean => {
    const out = editHub(change);
    say("why" in out ? out.why : "");
    return !("why" in out);
  };
}

/**
 * The focus put on `want` as a row's menu closes. The menu gives it back to its own `⋯`; Remove takes that away with its
 * row, and it then lands on whatever is next on the page. Left where it is once the person has pressed anything since.
 */
function focusAfterMenu(want: () => HTMLElement | null | undefined) {
  let pressed = false;
  const saw = () => void (pressed = true);
  const on = ["pointerdown", "keydown"] as const;
  for (const e of on) window.addEventListener(e, saw, true);
  let tries = 25;
  const look = () => {
    const el = pressed ? null : want();
    el?.focus();
    if (el && document.activeElement !== el && --tries > 0) return void setTimeout(look, 40);
    for (const e of on) window.removeEventListener(e, saw, true);
  };
  setTimeout(look, 40);
}

/** What a way is: its name, how it stands beside it, and where it points under them (left out when that is its name). */
function Words(props: { name: string; where: string; held?: string; heldId?: string; state?: string; stateId?: string }): JSX.Element {
  return (
    <span class="u-toggle-t">
      <span class="dcx-w">
        <span class="u-toggle-n">
          <bdi>{props.name}</bdi>
        </span>
        <Show when={props.held}>
          <span class="dcx-pin" title={props.held}>
            <Ic i="i-pin" class="u-ic" />
            <span class="u-sr" id={props.heldId}>
              {props.held}
            </span>
          </span>
        </Show>
        <Show when={props.state}>
          <span class="dcx-st" id={props.stateId}>
            <bdi>{props.state}</bdi>
          </span>
        </Show>
      </span>
      <Show when={props.where !== props.name}>
        <span class="u-toggle-s mono">
          <bdi dir="ltr">{props.where}</bdi>
        </span>
      </Show>
    </span>
  );
}

function WayRow(props: {
  r: SavedRoute;
  at: number;
  count: number;
  st: RouteStatus | undefined;
  inUse: boolean;
  pinned: boolean;
  /** How this screen is held to this way ("Pinned", or "Temporary" after Use now); "" when it is not: no Use now on it then. */
  held: string;
  /** Its name for a screen reader: its kind's, with where it points when another way is of the same kind. */
  label: string;
  edit: (change: (c: HubConfig) => HubConfig) => boolean;
}): JSX.Element {
  const id = uid("dcx");
  const r = () => props.r;
  const name = () => KIND_NAME[r().kind];
  // Off, the switch says it: no word beside the name.
  const state = () => (r().on ? stateWords(props.st, props.inUse, true) : "");
  // What its switch is described by: how this screen is held to it, then how it stands, each only while it is drawn.
  const described = () => [props.held && `${id}-p`, state() && `${id}-s`].filter(Boolean).join(" ") || undefined;
  // The paired way alone has nothing to do with it but Test all.
  const menu = () => props.count > 1;
  // Use now only for a way the engine knows by this id: one it was given (more than the paired way on, or a pin).
  const items = (): MenuLine[] => [
    ...(r().on && !!props.st && !props.inUse && !props.held ? [{ value: "use", label: "Use now" }] : []),
    ...(r().on ? [props.pinned ? { value: "unpin", label: "Unpin" } : { value: "pin", label: "Pin" }] : []),
    { value: "up", label: "Move up", disabled: props.at === 0 },
    { value: "down", label: "Move down", disabled: props.at === props.count - 1 },
    ...(r().paired ? [] : (["-", { value: "remove", label: "Remove", danger: true }] as const)),
  ];
  let li: HTMLLIElement | undefined;
  const act = (what: string) => {
    const routeId = r().id;
    const list = li?.parentElement;
    const more = (of: string | undefined) => [...(list?.querySelectorAll<HTMLElement>(":scope > li") ?? [])].find((x) => !!of && x.dataset.route === of)?.querySelector<HTMLElement>(".us-more:not(:disabled)");
    if (what === "use") useRouteNow(routeId);
    else if (what === "pin") props.edit((c) => pinRoute(c, routeId));
    else if (what === "unpin") {
      if (props.edit((c) => pinRoute(c, null))) useRouteNow(null);
    } else if (what === "up" || what === "down") {
      if (props.edit((c) => moveRoute(c, routeId, what === "up" ? -1 : 1))) focusAfterMenu(() => more(routeId));
    } else if (what === "remove") {
      const n = name();
      const next = (li?.nextElementSibling as HTMLElement | null)?.dataset.route;
      const before = (li?.previousElementSibling as HTMLElement | null)?.dataset.route;
      const col = li?.closest(".u-set-col");
      if (!props.edit((c) => removeRoute(c, routeId))) return;
      toast(`${n} removed`);
      focusAfterMenu(() => more(next) ?? more(before) ?? col?.querySelector<HTMLElement>("form.dcx-add input"));
    }
  };
  const words = () => <Words name={name()} where={whereOf(r())} held={props.held} heldId={`${id}-p`} state={state()} stateId={`${id}-s`} />;
  return (
    <li
      ref={(el) => (li = el)}
      class={{ "dcx-r": true, "us-more-r": menu(), "is-off": !r().on, "is-bad": props.st?.state === "mismatch", use: props.inUse }}
      data-route={r().id}
    >
      {/* The paired way is always on: it says so, with no switch (not while it answers as another hub). Any other is a
          switch over its whole row. The row's More is beside that, never in it, or a press on it would turn the switch. */}
      <Show
        when={!r().paired}
        fallback={
          <div class="u-toggle dcx-h">
            {words()}
            <Show when={props.st?.state !== "mismatch"}>
              <span class="dcx-p">Paired</span>
            </Show>
          </div>
        }
      >
        <label class="u-toggle dcx-h">
          {words()}
          <Switch
            class="u-switch"
            checked={r().on}
            aria-label={props.label}
            aria-describedby={described()}
            onCheckedChange={(v: boolean) => void props.edit((c) => setRouteOn(c, r().id, v))}
          >
            <i />
          </Switch>
        </label>
      </Show>
      <Show when={menu()}>
        <LMore label={`More for ${props.label}`} items={items()} onSelect={act} />
      </Show>
    </li>
  );
}

/** The paired hub now says another key: what that means, and the two ways on. */
function KeyChanged(): JSX.Element {
  const id = uid("dck");
  return (
    <Sec title="Hub key changed" id={id} class="u-set-sec dcx-key">
      <div role="alert" class="dcx-kw">
        <p class="u-set-lead">Your hub has a new key. That happens when it was moved or set up again. If you didn't do that, sign in again instead.</p>
        <div class="u-set-foot">
          <Btn kind="pri" onClick={() => trustHubKey()}>
            Trust this hub
          </Btn>
          <Btn onClick={() => void signInAgain(undefined, undefined, getPlatform())}>Sign in again</Btn>
        </div>
      </div>
    </Sec>
  );
}

/**
 * This screen's ways to its hub: kept in order, each on or off, one pinned or none, and more to add. Its sections go
 * straight into the page's column (`.u-set-col`).
 */
export function DeviceConnections(): JSX.Element {
  const m = useModel();
  const ids = { ways: uid("dcw"), add: uid("dca") };
  const routes = () => hubConfig()?.routes ?? [];
  const st = () => status();
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const edit = editWith(setWhy);
  const byId = createMemo(() => new Map((st()?.routes ?? []).map((r) => [r.id, r])));
  // The engine names a way by its own id; a way kept here is matched by where it goes when the ids differ (the relay).
  const statusOf = (r: SavedRoute): RouteStatus | undefined => byId().get(r.id) ?? (st()?.routes ?? []).find((x) => x.url === r.url);
  const rowOf = (id: string | null | undefined) => (id ? (routes().find((r) => r.id === id || statusOf(r)?.id === id) ?? null) : null);
  const inUse = (r: SavedRoute) => {
    const a = st()?.activeRouteId ?? null;
    if (a) return a === r.id || statusOf(r)?.id === a;
    // One way alone: the line is on the paired way while it is open.
    return !!r.paired && st()?.line === "open" && !st()?.routes?.length;
  };
  // Pinned and kept; and the way chosen with Use now for this screen alone, over the pin or with none.
  const pinnedRow = createMemo(() => rowOf(hubConfig()?.pinned));
  const usingRow = createMemo(() => {
    const now = rowOf(st()?.pinnedRouteId);
    return now && now.id !== pinnedRow()?.id ? now : null;
  });
  // How the line is held, in one word beside the section's name; the way it is held to says it too, on its row.
  const heldBy = () => (usingRow() ? "Temporary" : pinnedRow() ? "Pinned" : "");
  const chosenId = () => (usingRow() ?? pinnedRow())?.id ?? null;
  // A way's name for a screen reader: where it points too, when another way is of its kind ("This computer" twice).
  const labelOf = (r: SavedRoute) => (routes().filter((x) => x.kind === r.kind).length > 1 ? `${KIND_NAME[r.kind]} (${whereOf(r)})` : KIND_NAME[r.kind]);
  // Back to the best that answers: the pin let go (when there is one) and this screen's own choice with it.
  const automatic = () => {
    if (pinnedRow() && !edit((c) => pinRoute(c, null))) return;
    useRouteNow(null);
  };
  const kept = createMemo(() => new Set(routes().map(wayOfSaved)));
  const connection = () => m.workspace()?.connection as never;
  // The ways the hub offers that this device has not added: this computer's only on the hub's own machine.
  // Not one an https page cannot reach (plain http to another machine), as a way typed in is refused.
  const offered = createMemo((): Route[] => {
    return routesOf(connection(), { local: onHubsComputer() }).filter((r) => !kept().has(wayOfSaved(savedOf(r, "hub"))) && !mixedContentBlocked(r, pageSecure()));
  });
  // Every way the hub lists, by where it goes: a way typed in that is none of these is proved only end to end.
  const listed = createMemo(() => new Set(routesOf(connection(), { local: true }).map(wayOf)));
  const relayOffer = () => routesOf(connection()).find((r) => r.kind === "relay") ?? null;
  const [typed, setTyped] = createSignal("", { ownedWrite: true });
  const [typedWhy, setTypedWhy] = createSignal("", { ownedWrite: true });
  const [checking, setChecking] = createSignal(false, { ownedWrite: true });
  const [anyway, setAnyway] = createSignal<Route | null>(null, { ownedWrite: true });
  const [probing, setProbing] = createSignal(false, { ownedWrite: true });
  const [offerWhy, setOfferWhy] = createSignal("", { ownedWrite: true });
  const add = (r: Route, from: SavedRoute["from"]): boolean => {
    setTypedWhy("");
    setOfferWhy("");
    setAnyway(null);
    const way = from === "manual" ? typedWay(r, listed()) : r;
    if (!editWith(from === "manual" ? setTypedWhy : setOfferWhy)((c) => addRoute(c, savedOf(way, from)))) return false;
    toast(`${KIND_NAME[r.kind]} added`);
    return true;
  };
  // Each check of what was typed, counted: an answer to text since changed (or checked again) is dropped.
  let asked = 0;
  const submit = async () => {
    if (checking()) return;
    const n = ++asked;
    setChecking(true);
    setTypedWhy("");
    setAnyway(null);
    try {
      const got = await typedRoute(typed(), {
        hubKey: st()?.hubKey ?? hubConfig()?.keys.hub ?? null,
        e2eKey: st()?.e2eKey ?? hubConfig()?.keys.e2e ?? null,
        relay: relayOffer(),
        secure: pageSecure(),
      });
      if (n !== asked) return;
      if ("route" in got) {
        if (add(got.route, "manual")) setTyped("");
      } else {
        setTypedWhy(got.why);
        setAnyway(got.anyway ?? null);
      }
    } finally {
      if (n === asked) setChecking(false);
    }
  };
  const probe = async () => {
    if (probing()) return;
    setProbing(true);
    try {
      await the().probeRoutes();
    } catch {
      /* each way says how it stands */
    } finally {
      setProbing(false);
    }
  };
  return (
    <>
      <Show when={st()?.hubKeyChanged}>
        <KeyChanged />
      </Show>
      <Sec title="Ways to reach your hub" id={ids.ways} class="u-set-sec dcx">
        <span class="u-set-note">{heldBy() || "Automatic"}</span>
        <ul class="u-list dcx-l" aria-label="Ways to reach your hub">
          <For each={routes()} keyed={(r) => r.id}>
            {(r, i) => (
              <WayRow
                r={r()}
                at={i()}
                count={routes().length}
                st={statusOf(r())}
                inUse={inUse(r())}
                pinned={!!pinnedRow() && pinnedRow()!.id === r().id}
                held={chosenId() === r().id ? heldBy() : ""}
                label={labelOf(r())}
                edit={edit}
              />
            )}
          </For>
        </ul>
        <div class="u-set-foot">
          <Btn icon="i-loop" class={probing() ? "dcx-spin" : undefined} aria-busy={probing() ? "true" : "false"} disabled={probing() || routes().filter((r) => r.on).length < 2} onClick={() => void probe()}>
            {probing() ? "Testing" : "Test all"}
          </Btn>
          <Show when={pinnedRow() || usingRow()}>
            <Btn onClick={automatic}>Use automatic</Btn>
          </Show>
        </div>
        <Why why={why()} />
      </Sec>
      {/* One way more: those the hub offers, a press away each, then any other typed in. */}
      <Sec title="Add another way" id={ids.add} class="u-set-sec dcx">
        <Show when={offered().length}>
          <ul class="u-list dcx-o" aria-label="Available from hub">
            <For each={offered()} keyed={(r) => r.id}>
              {(r) => (
                <li class="dcx-r">
                  <div class="u-toggle dcx-h">
                    <Words name={KIND_NAME[r().kind]} where={whereOf(r())} />
                    <Btn aria-label={`Add ${KIND_NAME[r().kind]}`} onClick={() => void add(r(), "hub")}>
                      Add
                    </Btn>
                  </div>
                </li>
              )}
            </For>
          </ul>
        </Show>
        <Why why={offerWhy()} />
        <form
          class="dcx-add"
          onSubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
        >
          <Field
            label="Address or link"
            labelHidden
            value={typed()}
            placeholder="URL, pairing link, or pill.link"
            mono
            error={typedWhy() || undefined}
            onInput={(v) => {
              asked++;
              setChecking(false);
              setTyped(v);
              setAnyway(null);
              setTypedWhy("");
            }}
          />
          <Btn type="submit" aria-busy={checking() ? "true" : "false"} disabled={checking() || !typed().trim()}>
            {checking() ? "Checking" : "Add"}
          </Btn>
          <Show when={anyway()}>
            {(r) => (
              <Btn class="dcx-any" onClick={() => add(r(), "manual") && setTyped("")}>
                Add anyway
              </Btn>
            )}
          </Show>
        </form>
      </Sec>
    </>
  );
}
