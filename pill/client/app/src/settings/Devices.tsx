// Settings, Devices (docs/places.md): the screens signed in to the hub, and
// pairing another one. A screen runs no agent code; it views and steers the
// hub. Pairing is a one-time link with the hub's key after the `#`, drawn
// here as a QR code (src/qr.ts, no fetch) and as the link itself. A screen
// that opens it waits here, named, until a member approves or denies it.

import { REVIEW, plays, samplePaired } from "../kit/pieces";
import { Seal } from "../kit/Seal";
import { For, Show, createEffect, createMemo, createRoot, runWithOwner, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { Switch as Toggle } from "@ui-sdk/solid/switch";
import { Collapsible, CollapsiblePanel, CollapsibleTrigger } from "@ui-sdk/solid/collapsible";
import { useModel } from "../model";
import { qrSvg } from "../qr";
import { asked, read, send, status, useRows, useRowsLoaded } from "../sync";
import { Ic, str } from "../ui";
import { Why, uid, useAct } from "./Form";
import { Cmd, clock, plural, since, useSecond } from "./Overlay";
import { makerOf } from "./pairing";
import { hubWords } from "./AttachPlugin";
import { DeviceConnections, connectionWord } from "./DeviceConnections";
import { Btn } from "../kit/Button";
import { Code } from "../kit/Code";
import { Field } from "../kit/Field";
import { appearanceListed } from "../appearance/store";
import { Row as LRow, Sec } from "../kit/Row";
import { Confirm, Sheet } from "../kit/Sheet";
import { phone } from "../kit/frame";
import { LDanger, LMore } from "./DetailParts";
import type { LMoreProps } from "./DetailParts";
import { toast } from "../kit/Toast";
import { Select } from "../Select";
import { Making } from "../kit/Making";
import { getPlatform, isConnectOnly } from "../platform";
import { offersSignOutHere } from "../shell/link";
import { selfDevice, signOutThisDevice } from "../shell/leave";
import { desktopMode } from "../shell/workspace";
import { DisconnectOther } from "../shell/DisconnectOther";
import { ConnectedTo } from "./ConnectedTo";
import "../design/r5b-ops.css";

export type Via = "relay" | "tailscale" | "custom" | "local";

export { selfDevice };

/** The button's words: what it does, for this device alone. */
export const SIGN_OUT_HERE = "Disconnect & sign out this device";

/**
 * "Disconnect & sign out this device", behind a confirm: the hub asked to revoke this device (best effort), its push
 * registration and its kept hub and token let go of (`signOutHere`), and the page loaded again onto the sign-in page.
 * `us`: Settings' own row grammar (General's last thing, `LDanger`); else a device page's danger button. None in the
 * desktop app while Pill runs on its computer, which signs its window in again before each load; connected to another
 * device, on this device's own page alone, as Settings' Disconnect.
 */
export function SignOutHere(props: { us?: boolean }): JSX.Element {
  const [asking, setAsking] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const run = () => {
    if (busy()) return;
    setBusy(true);
    void signOutThisDevice();
  };
  return (
    <Show when={offersSignOutHere(isConnectOnly(), location.origin, globalThis, !props.us)}>
      <Show
        when={props.us}
        fallback={
          <div class="u-set-danger" data-sign-out-here="">
            <Btn kind="danger" onClick={() => setAsking(true)}>
              {SIGN_OUT_HERE}
            </Btn>
          </div>
        }
      >
        <div data-sign-out-here="">
          <LDanger label={SIGN_OUT_HERE} onPress={() => setAsking(true)} />
        </div>
      </Show>
      <Show when={desktopMode() !== "connected"} fallback={<DisconnectOther open={asking()} onClose={() => setAsking(false)} />}>
        <Confirm
          open={asking()}
          title="Sign out this device?"
          lead="It has to be paired again to sign in."
          ok="Sign out"
          danger
          busy={busy()}
          onCancel={() => !busy() && setAsking(false)}
          onOk={run}
        />
      </Show>
    </Show>
  );
}

/** How screens reach the hub, as the record keeps it (`workspace.connection`). */
export function connectionOf(ws: Row | undefined) {
  const c = ((ws?.connection ?? {}) as Row) || {};
  const ts = (c.tailscale ?? {}) as Row;
  const lan = c.lan && typeof c.lan === "object" ? (c.lan as Row) : null;
  const relay = (c.relay ?? {}) as Row;
  return {
    local: str(c.local),
    /** The hub says how it stands on the local network: an earlier hub says nothing. */
    lanKnown: !!lan,
    /** The hub's address on the local network, while it listens beyond its own machine. */
    lanFound: str(lan?.found),
    lanOn: lan?.on !== false,
    /** The hub listens on its own machine alone: the setting that opens it to the network. */
    lanSetup: str(lan?.setup),
    tsFound: str(ts.found),
    tsOn: ts.on !== false,
    /** Tailscale runs and serves nothing to the hub: the line that makes it. */
    tsSetup: str(ts.setup),
    preferTailnet: c.prefer_tailnet !== false,
    custom: str(c.custom),
    relayOn: relay.on === true,
    relayAvailable: relay.available === true,
    /** The owner's own relay, when set; else pill.link's. */
    relayUrl: str(relay.url),
    /** The hub said its relay key: the relay can be turned on. */
    relayKeyed: relay.available === true && !!str(relay.hub_id) && !!str(relay.hub_key),
    /** On and keyed: a pairing link can go through it. */
    relayReady: relay.on === true && relay.available === true && !!str(relay.hub_id) && !!str(relay.hub_key),
  };
}

/** The screens waiting for a member's approval now. */
function useWaiting(): () => Row[] {
  const m = useModel();
  const now = useSecond();
  return createMemo(() => (((m.workspace()?.pairing_requests as Row[] | undefined) ?? []) as Row[]).filter((r) => r.state === "waiting" && Number(r.expires_at) > now()));
}

/** Who made a pairing link: the member it pairs the screen to, the only one who may let it in. */
export function useMaker(): (request: Row) => { mine: boolean; name: string } {
  const m = useModel();
  const members = useRows("member", () => ({ kind: "member" }));
  return (request) => makerOf(request, ((m.workspace()?.enrollments as Row[] | undefined) ?? []) as Row[], status()?.member ?? "", members());
}

/**
 * A screen that showed a pairing link, named as it said, with Deny and Approve. Only the member who made the link
 * lets the screen in (`device.approve_pairing`): anyone else sees Approve held, and who can.
 */
export function Asking(props: { request: Row; maker: { mine: boolean; name: string }; onDenied: (request: Row) => void }): JSX.Element {
  const { why, busy, act } = useAct("Not answered");
  const r = () => props.request;
  const hint = uid("pa");
  return (
    <li class="ppa" data-request={str(r().id)}>
      <Ic i="i-bubble" />
      <span>
        <b>{str(r().name)}</b>
        <span class="q">{str(r().os) ? `${str(r().os)}, wants to sign in` : "Wants to sign in"}</span>
      </span>
      <span class="ppab">
        <button type="button" class="btn ton" disabled={busy()} onClick={() => void act("device.deny_pairing", { request: str(r().id) }).then((ok) => ok && props.onDenied(r()))}>
          Deny
        </button>
        <button
          type="button"
          class="btn pri"
          disabled={busy() || !props.maker.mine}
          aria-describedby={props.maker.mine ? undefined : hint}
          onClick={() => void act("device.approve_pairing", { request: str(r().id) })}
        >
          Approve
        </button>
      </span>
      <Show when={!props.maker.mine}>
        <span class="q ppaw" id={hint}>
          {props.maker.name ? `Only ${props.maker.name} can approve` : "Only whoever made the link can approve"}
        </span>
      </Show>
      <Why why={why()} />
    </li>
  );
}

/**
 * A pairing link for one way, as the hub mints it: made when the way can carry one, again once a screen was let in
 * with it, and revoked when it leaves the screen unused. Expired or revoked (a newer link took its place), it says so
 * and `mint` makes a new one. While one is being made (`loading`: the first, a way switched, New link, Try again, a
 * new one after a use or a deny) the link before it is off the screen, so nobody scans a code about to be replaced.
 * Asks are counted: a newer one overtakes one still out, and an answer that comes after a newer ask, or after the
 * screen went, is never shown; the link it made works for nobody, so it is revoked. Shared by the window's PairBox and
 * the page "Pair a device".
 */
function usePairLink(via: () => Via | null) {
  const m = useModel();
  const now = useSecond();
  const waiting = useWaiting();
  const [link, setLink] = createSignal<Row | null>(null, { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const [loading, setLoading] = createSignal(false, { ownedWrite: true });
  let seq = 0;
  let gone = false;
  const drop = (made: Row | null | undefined) => {
    const e = str(made?.enrollment);
    if (e) void send("token.revoke", { enrollment: e }).answer.catch(() => {});
  };
  const mint = async () => {
    await null;
    const v = via();
    if (!v || gone) return;
    const mine = ++seq;
    // The link on screen now, unless a screen was let in with it, is the one the new link replaces.
    const replaces = link() && !used() ? str(link()!.enrollment) : "";
    setWhy("");
    setLink(null);
    setLoading(true);
    try {
      const made = await asked<Row>("device.pair_link", { via: v, ...(replaces ? { replaces } : {}) });
      if (mine !== seq || gone) return void drop(made);
      setLink(made);
    } catch (e) {
      if (mine !== seq || gone) return;
      setLink(null);
      setWhy("Couldn't make a pairing link. Try again in a moment.");
    } finally {
      if (mine === seq) setLoading(false);
    }
  };
  // A memo, so a change elsewhere on the workspace row mints nothing: only the way changing does. A pill.link link
  // names its relay, so switching relays (or the relay going off and on) makes a new one at once.
  const target = createMemo((): string | null => {
    const v = via();
    if (!v) return null;
    if (v !== "relay") return v;
    const c = connectionOf(m.workspace());
    return `relay ${c.relayUrl} ${c.relayOn}`;
  });
  createEffect(target, (key) => {
    if (key) void mint();
  });
  const left = () => (link() ? (Number(link()!.expires_at) - now()) / 1000 : 0);
  const enrollment = createMemo(() => {
    const id = str(link()?.enrollment);
    return (((m.workspace()?.enrollments as Row[] | undefined) ?? []).find((x) => x.id === id) ?? null) as Row | null;
  });
  // Used: a screen was let in with it, and the next link is made at once.
  const used = createMemo(() => Number(enrollment()?.uses ?? 0) > 0);
  // Held: a screen waits on it, so its fifteen minutes no longer matter.
  const held = createMemo(() => waiting().some((r) => r.enrollment === link()?.enrollment));
  // Done with, and not used: it expired, or was revoked. A new one is a tap away.
  const stale = createMemo((): "" | "expired" | "revoked" => {
    if (!link() || used() || held()) return "";
    if (enrollment()?.revoked === true) return "revoked";
    return left() <= 0 ? "expired" : "";
  });
  const spent = createMemo(() => !!link() && used());
  createEffect(spent, (isSpent) => {
    if (isSpent) void mint();
  });
  // Off screen, a link nobody used or waits on works for nobody: revoked. One still being made is revoked as it comes.
  onCleanup(() => {
    gone = true;
    const e = str(link()?.enrollment);
    if (e && !used() && !held()) send("token.revoke", { enrollment: e });
  });
  // Being made: asked and not answered yet, or not asked yet (the first ask waits a tick).
  const making = () => loading() || (!link() && !why());
  return { link, url: () => str(link()?.url), why, left, held, stale, mint, waiting, loading: making };
}

/**
 * A pairing link, its QR code, and its countdown: minted on open, and again once a screen used it. Expired or
 * revoked (a newer link took its place), it offers a new one. A screen that opened a link waits above it.
 */
export function PairBox(props: { via: Via }): JSX.Element {
  const m = useModel();
  const joined = useJoined();
  const maker = useMaker();
  // Over a tailnet that does not serve the hub yet, no link works: the line that serves it, in its place.
  const setup = () => {
    const c = connectionOf(m.workspace());
    return props.via === "tailscale" && c.tsOn && !c.tsFound ? c.tsSetup : "";
  };
  const p = usePairLink(() => (setup() ? null : props.via));
  const { link, left, held, stale, waiting } = p;
  const url = p.url;
  const mint = (_via?: Via) => void p.mint();
  return (
    <div class="ppx">
      <Show when={waiting().length}>
        <ul class="ppas" aria-label="Waiting to sign in">
          {/* Keyed by the request: a row keeps its own busy state and refusal while the list around it changes. */}
          <For each={waiting()} keyed={(r) => str(r.id)}>
            {(r) => <Asking request={r()} maker={maker(r())} onDenied={(d) => d.enrollment === link()?.enrollment && void mint(props.via)} />}
          </For>
        </ul>
      </Show>
      <Show when={!setup()} fallback={<TailscaleSetup line={setup()} />}>
      <Show
        // The next link may run out behind a device just paired: what is said is still that device.
        when={!stale() || joined.device()}
        fallback={
          <div class="pwt" data-stale={stale()}>
            <span>{stale() === "revoked" ? "Link replaced" : "Link expired"}</span>
            <button type="button" class="btn" onClick={() => void mint(props.via)}>
              New link
            </button>
          </div>
        }
      >
        <Show when={joined.device()} keyed>
          {(d) => <Joined device={d} onAnother={() => (joined.clear(), stale() && void mint(props.via))} />}
        </Show>
        <Show
          when={!joined.device()}
        >
        <Show
          when={url() || p.loading()}
          fallback={
            <div class="pwt" data-failed="">
              <span role="alert">Couldn't make a pairing link.</span>
              <button type="button" class="btn" onClick={() => void mint(props.via)}>
                Try again
              </button>
            </div>
          }
        >
        <div class="ppr">
          <Show when={url()} fallback={<Making class="pqw" pending="link" label="Generating pairing link…" />}>
            <div class="pqr" innerHTML={qrSvg(url(), { label: "Pairing code" })} />
            <div class="pplk">
              <Cmd lines={[url()]} label="Copy pairing link" />
              <Show when={!held()}>
                <span class="q num" data-ttl>
                  Expires in {clock(left())}. Works once.
                </span>
              </Show>
            </div>
          </Show>
        </div>
        </Show>
        </Show>
      </Show>
      </Show>
    </div>
  );
}

/**
 * The device that signed in while its pairing code was on screen: the code's place is its own until another is asked for.
 * One signed in before the box was opened is no news, nor is another member's: a link lets a screen in as whoever made
 * it, so only this member's can have used the one shown here. The next link is made meanwhile, as ever, so Pair another is at once.
 */
function useJoined() {
  const { rows: devices, loaded } = useRowsLoaded("device", () => ({ kind: "device" }));
  const live = () => devices().filter((d) => !d.revoked);
  const [device, setDevice] = createSignal<Row | null>(null, { ownedWrite: true });
  let known: Set<string> | null = null;
  createEffect(
    () => (loaded() ? live().map((d) => str(d.id)) : null),
    (ids) => {
      if (!ids) return;
      const fresh = known ? ids.filter((id) => !known!.has(id)) : [];
      known = new Set(ids);
      const me = str(untrack(status)?.member);
      const mine = fresh.length && me ? untrack(live).filter((d) => fresh.includes(str(d.id)) && str(d.member) === me).at(-1) : undefined;
      if (mine && plays("seal")) setDevice(mine);
      // Signed out again while it is shown: it is no longer there to say so.
      else if (untrack(device) && !REVIEW && !ids.includes(str(untrack(device)!.id))) setDevice(null);
    },
  );
  createEffect(samplePaired, (d) => {
    if (REVIEW && d) setDevice({ ...d } as unknown as Row);
  });
  return { device, clear: () => setDevice(null) };
}

/** Paired: the device seated where its code stood, its name and what it is, and the way to the next one. */
function Joined(props: { device: Row; onAnother: () => void }): JSX.Element {
  let words: HTMLDivElement | undefined;
  const phoneLike = /ios|ipados|android|iphone|ipad/i.test(str(props.device.os));
  return (
    <div class="ppr ppj">
      <div class="ppj-c">
        <Seal class="lg" words={() => [...(words?.children ?? [])]}>
          <Show when={phoneLike} fallback={<Ic i="i-laptop" class="ic" />}>
            <Ic i="i-phone" />
          </Show>
        </Seal>
      </div>
      <div class="ppj-w" role="status" ref={(el: HTMLDivElement) => (words = el)}>
        <b>{str(props.device.name) || "A device"}</b>
        <span class="q">{["Paired", str(props.device.os)].filter(Boolean).join(" · ")}</span>
        <button type="button" class="btn" onClick={() => props.onAnother()}>
          Pair another
        </button>
      </div>
    </div>
  );
}

/**
 * Tailscale runs on the hub's computer and serves nothing to it yet: said in words, with the one line that turns it
 * on folded under it for whoever sets the hub up.
 */
export function TailscaleSetup(props: { line: string }): JSX.Element {
  return (
    <details class="ptsu">
      <summary>
        <span>Tailscale isn't sharing the hub yet</span>
        <span class="lk">How to turn it on</span>
      </summary>
      <Cmd lines={[props.line]} label="Copy the line to run on the hub's computer" />
    </details>
  );
}

/**
 * The hub listens on its own machine alone, so nothing on the local network reaches it: said in words, with the
 * setting that opens it folded under it for whoever sets the hub up.
 */
export function LanSetup(props: { setup: string }): JSX.Element {
  const line = () => /PILL_HUB_CLIENTS=\S+/.exec(props.setup)?.[0] ?? "";
  return (
    <details class="ptsu">
      <summary>
        <span>Only this computer can reach the hub</span>
        <span class="lk">How to open it to your network</span>
      </summary>
      <Show when={line()} fallback={<p class="q">Set the hub to listen on your network where it starts, then restart it.</p>}>
        <p class="q">Set this where the hub starts, then restart it.</p>
        <Cmd lines={[line()]} label="Copy the setting" />
      </Show>
    </details>
  );
}

// ------------------------------------------------------------ the pill.link relay

export const DEFAULT_RELAY_HOST = "pill.link";
const hostOf = (url: string) => {
  try {
    return new URL(url).host || DEFAULT_RELAY_HOST;
  } catch {
    return url || DEFAULT_RELAY_HOST;
  }
};

// The relay's live state, read once for every panel that shows it (Devices, Places' Connection): one poll however
// many are open, paused while the page is hidden or the relay is off, and an answer older than one already shown is
// dropped.
const [relayLive, setRelayLive] = createSignal<Row | null>(null, { ownedWrite: true });
const relayPoll = { users: 0, on: false, asked: 0, shown: 0, timer: undefined as ReturnType<typeof setInterval> | undefined };
function lookRelay() {
  const n = ++relayPoll.asked;
  void read<Row>("places.list")
    .then((a) => {
      if (n <= relayPoll.shown) return;
      relayPoll.shown = n;
      setRelayLive(() => (a.relay_status ?? null) as Row | null);
    })
    .catch(() => {});
}
function pollRelay() {
  const want = relayPoll.users > 0 && relayPoll.on && !document.hidden;
  if (want && !relayPoll.timer) relayPoll.timer = setInterval(lookRelay, 3000);
  else if (!want && relayPoll.timer) {
    clearInterval(relayPoll.timer);
    relayPoll.timer = undefined;
  }
}
function relayShown() {
  if (!document.hidden && relayPoll.users > 0) lookRelay();
  pollRelay();
}

/**
 * The relay's live state (`places.list` → `relay_status`): it changes with no record event, so it is read every 3 s
 * while a panel shows it and the relay is on, once when it is first shown, and again when it is turned on or off.
 */
export function useRelayStatus(on: () => boolean): () => Row | null {
  createEffect(on, (v) => {
    if (v !== relayPoll.on) {
      relayPoll.on = v;
      if (relayPoll.users > 0) lookRelay();
    }
    pollRelay();
  });
  onSettled(() => {
    if (relayPoll.users++ === 0) {
      document.addEventListener("visibilitychange", relayShown);
      lookRelay();
    }
    pollRelay();
    return () => {
      if (--relayPoll.users === 0) document.removeEventListener("visibilitychange", relayShown);
      pollRelay();
    };
  });
  return relayLive;
}

type Tone = "ok" | "wait" | "bad" | "off";
/** The relay's state in a word, and how it reads. */
export function relayWord(st: Row | null, on: boolean): { word: string; tone: Tone } {
  // Off is the switch's word at once: never a state from before it was turned off.
  if (!on) return { word: "Off", tone: "off" };
  const s = str(st?.state) || "connecting";
  if (s === "connected") return { word: "Connected", tone: "ok" };
  if (s === "connecting") return { word: "Connecting", tone: "wait" };
  if (s === "disconnected") return { word: "Reconnecting", tone: "wait" };
  if (s === "error") return { word: "Can't reach", tone: "bad" };
  if (s === "replaced") return { word: "Replaced", tone: "bad" };
  return { word: "Off", tone: "off" };
}

/**
 * pill.link: on or off, how it is now and how many screens use it, and the owner's own relay folded under it. Its
 * state is read live; turning it on or off and the relay's address are the record's (`workspace.set_connection`).
 */
export function RelayControl(): JSX.Element {
  const m = useModel();
  const c = () => connectionOf(m.workspace());
  const live = useRelayStatus(() => c().relayOn);
  const { why, busy, act } = useAct("Not changed", (r) => hubWords(r, "Not changed"));
  const id = uid("rl");
  const w = () => relayWord(live(), c().relayOn);
  const tunnels = () => Number(live()?.tunnels ?? 0);
  const host = () => hostOf(c().relayUrl || str(live()?.relay) || "https://pill.link");
  const detail = () => {
    const st = str(live()?.state);
    if (!c().relayOn) return "";
    if (st === "replaced") return "Another hub with this key took over. Turn the relay off and on again.";
    if ((st === "error" || st === "connecting" || st === "disconnected") && str(live()?.error)) return hubWords(live()?.error, "");
    return "";
  };
  const [url, setUrl] = createSignal("");
  const [own, setOwn] = createSignal(false);
  const saveUrl = (v: string) => void act("workspace.set_connection", { relay_url: v }).then((ok) => ok && setUrl(""));
  return (
    <div class="rly" data-tone={w().tone}>
      <div class="rlyh">
        <Ic i="i-shield" />
        <span class="rlyn">
          <b id={`${id}-t`}>pill.link relay</b>
          <span class="q one">{host()}</span>
        </span>
        <span class="rlys" role="status">
          <Show when={w().tone !== "off"}>
            <Ic i={w().tone === "ok" ? "i-check" : w().tone === "bad" ? "i-warn" : "i-loop"} class={w().tone === "wait" ? "ic s rlyi spin" : "ic s rlyi"} />
          </Show>
          <span class="num">{w().word}</span>
          <Show when={w().tone === "ok" && tunnels() > 0}>
            <span class="q num">{plural(tunnels(), "screen")}</span>
          </Show>
        </span>
        <Toggle class="u-switch" checked={c().relayOn} disabled={busy() || (!c().relayOn && !c().relayKeyed)} aria-labelledby={`${id}-t`} aria-describedby={!c().relayKeyed && !c().relayOn ? `${id}-k` : undefined} onCheckedChange={(v: boolean) => void act("workspace.set_connection", { relay: v })}>
          <i />
        </Toggle>
      </div>
      <Show when={!c().relayKeyed && !c().relayOn}>
        <p class="q rlyx" id={`${id}-k`}>
          This hub hasn't made its relay key yet. Restart it on a version with the relay.
        </p>
      </Show>
      <Show when={detail()}>
        <p class={w().tone === "bad" ? "rlyx bad" : "q rlyx"}>{detail()}</p>
      </Show>
      <Collapsible class="rlyo" open={own()} onOpenChange={(o: boolean) => setOwn(o)}>
        <CollapsibleTrigger class="lk rlyt">
          {c().relayUrl ? "Your own relay" : "Use your own relay"}
          <Ic i="i-chev" class="ic s rlyv" />
        </CollapsibleTrigger>
        <CollapsiblePanel class="rlyp">
          <form
            class="rlyf"
            onSubmit={(e) => {
              e.preventDefault();
              if (url().trim() && !busy()) saveUrl(url().trim());
            }}
          >
            <label class="fld cd">
              <span class="sr">Relay address</span>
              <input type="url" inputmode="url" value={url()} placeholder={c().relayUrl || "https://relay.example.com"} autocomplete="off" autocorrect="off" spellcheck="false" onInput={(e) => setUrl(e.currentTarget.value)} />
            </label>
            <button type="submit" class="btn ton" disabled={busy() || !url().trim()}>
              Save
            </button>
            <Show when={c().relayUrl}>
              <button type="button" class="lk" disabled={busy()} onClick={() => saveUrl("")}>
                Use pill.link
              </button>
            </Show>
          </form>
        </CollapsiblePanel>
      </Collapsible>
      <Why why={why()} />
    </div>
  );
}

// ------------------------------------------------------------ pairing

const VIA_NAME: Record<Via, string> = { relay: "pill.link", tailscale: "Tailscale", custom: "Address", local: "Local" };

/**
 * The way a new link goes when none is picked (section 1.5, R13; the owner's ruling, 12 Dec 2026: pill.link is the
 * default everywhere): the relay when it is ready (on, with the hub's relay key), then the tailnet and the owner's address
 * in the order `prefer_tailnet` gives, and the local address last.
 */
export function defaultVia(c: ReturnType<typeof connectionOf>): Via {
  if (c.relayReady) return "relay";
  const ts = c.tsOn && !!c.tsFound;
  if (ts && c.custom) return c.preferTailnet ? "tailscale" : "custom";
  if (ts) return "tailscale";
  if (c.custom) return "custom";
  return "local";
}

/** Pair a device: the way the link goes (each says if it is not ready, and what makes it), then the link. */
function PairSection(): JSX.Element {
  const m = useModel();
  const c = () => connectionOf(m.workspace());
  const [pick, setPick] = createSignal<Via | null>(null);
  const via = (): Via => pick() ?? defaultVia(c());
  const ready = (v: Via) => (v === "relay" ? c().relayReady : v === "tailscale" ? c().tsOn && !!c().tsFound : v === "custom" ? !!c().custom : true);
  const sub = (v: Via) =>
    v === "relay" ? "End-to-end encrypted, from anywhere" : v === "tailscale" ? "Devices on your tailnet" : v === "custom" ? c().custom || "Your own address" : c().local || "This network only";
  const { why, busy, act } = useAct("Not turned on", (r) => hubWords(r, "Not turned on"));
  const shown = (): Via | null => (ready(via()) ? via() : null);
  return (
    <section class="sec pls pair" aria-labelledby="pair-h">
      <div class="plh">
        <h2 id="pair-h">Pair a device</h2>
      </div>
      <SegmentedControl class="seg pairv" aria-label="Pair through" value={via()} onValueChange={(v: string | null) => v && setPick(v as Via)}>
        <For each={["relay", "tailscale", "custom", "local"] as Via[]}>
          {(v) => (
            <SegmentedControlItem value={v} data-ready={ready(v) ? "" : undefined}>
              {VIA_NAME[v]}
            </SegmentedControlItem>
          )}
        </For>
      </SegmentedControl>
      <p class="q pairs one">{sub(via())}</p>
      <Show
        when={shown()}
        keyed
        fallback={
          <div class="pwt pairn">
            <Show when={via() === "relay"}>
              <span>Turn on the pill.link relay to pair through it.</span>
              <button type="button" class="btn" disabled={!c().relayKeyed || busy()} onClick={() => void act("workspace.set_connection", { relay: true })}>
                Turn on relay
              </button>
            </Show>
            <Show when={via() === "tailscale"}>
              <Show
                when={!(c().tsOn && c().tsSetup)}
                fallback={<TailscaleSetup line={c().tsSetup} />}
              >
                <span>{c().tsFound ? "Turn on Tailscale to pair through it." : "Tailscale isn't on the hub's computer."}</span>
                <Show when={c().tsFound}>
                  <button type="button" class="btn" disabled={busy()} onClick={() => void act("workspace.set_connection", { tailscale: true })}>
                    Turn on Tailscale
                  </button>
                </Show>
              </Show>
            </Show>
            <Show when={via() === "custom"}>
              <span>No address of your own is set for this hub.</span>
            </Show>
            <Why why={why()} />
          </div>
        }
      >
        {(v) => <PairBox via={v} />}
      </Show>
    </section>
  );
}

export function DevicesPart(): JSX.Element {
  const devices = useRows("device", () => ({ kind: "device", order: [{ field: "name" }] }));
  const shown = createMemo(() => devices().filter((d) => !d.revoked));
  const self = createMemo(selfDevice);
  const now = useSecond();
  const { why, act } = useAct("Not revoked");
  const client = () => shown().some((d) => str(d.client));
  const seen = (d: Row) => (d.id === self() ? "Now" : d.last_seen ? since(Number(d.last_seen), now()) : "");
  return (
    <div class="stk s10g plc">
      <section class="sec pls" aria-labelledby="dev-h">
        <div class="plh">
          <h2 id="dev-h">Signed in</h2>
          <span class="q num">{plural(shown().length, "device")}</span>
        </div>
        <Show when={shown().length} fallback={<p class="q">No devices yet</p>}>
          <table class="ptb dev">
            <thead>
              <tr>
                <th>Device</th>
                <Show when={client()}>
                  <th>Client</th>
                </Show>
                <th>Last seen</th>
                <th>
                  <span class="sr">Actions</span>
                </th>
              </tr>
            </thead>
            <tbody>
              <For each={shown()}>
                {(d) => (
                  <tr data-device={str(d.id)}>
                    <td class="pnm">
                      <div class="pnm-in">
                        <Ic i="i-laptop" />
                        <span>
                          <b>{str(d.name)}</b>
                          <Show when={str(d.os)}>
                            <span class="q">{str(d.os)}</span>
                          </Show>
                        </span>
                      </div>
                    </td>
                    <Show when={client()}>
                      <td class="q">{str(d.client)}</td>
                    </Show>
                    <td class="q num">{seen(d)}</td>
                    <td class="pac">
                      <Show
                        when={d.id !== self()}
                        fallback={<span class="chip">This device</span>}
                      >
                        <button type="button" class="btn ton" aria-label={`Sign out ${str(d.name)}`} onClick={() => void act("device.revoke", { device: str(d.id) })}>
                          <Ic i="i-x" class="ic s" />
                          Sign out
                        </button>
                      </Show>
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </Show>
        <Why why={why()} />
      </section>
      <section class="sec pls" aria-labelledby="rly-h">
        <div class="plh">
          <h2 id="rly-h">Relay</h2>
        </div>
        <RelayControl />
      </section>
      <PairSection />
    </div>
  );
}

// ================================================================ Settings > Devices, the area (section 7.12, Devices)
//
// The screens signed in to the hub, and pairing one more, as pages of the place Settings: `devices` (who waits, who is
// signed in, the row out to the connection), `devices/<device>` (its facts, its name, and signing it out behind a
// confirm) and `devices/pair` (the way a link goes, the relay first, Tailscale kept in each of its states; the code to
// scan and the link). The shell draws the bar from `devicesTitle` and mounts `DevicesArea` for each address; `go`
// moves inside Settings. The window's `DevicesPart` above stays until the window goes (section 9, Settings 1).

/** How the shell moves inside Settings: an area and the path inside it. */
export type SettingsGo = (area: string, path?: string[]) => void;

/** What a way is called, as Places' page "Connection" names it: the relay is pill.link's unless the hub has its own. */
export function wayName(c: ReturnType<typeof connectionOf>, v: Via): string {
  if (v === "relay") return c.relayUrl ? "Your relay" : "pill.link";
  return { tailscale: "Tailscale", custom: "Your address", local: "Local network" }[v];
}
/** What a way reaches, under its name. The owner's address has none: the link under it starts with the address. */
export const WAY_LINE: Record<Via, string> = { relay: "End-to-end encrypted, from anywhere", tailscale: "Devices on your tailnet", custom: "", local: "This network only" };
/** Why a way cannot carry a link now, in the Connection page's words; "" when it can. It can still be picked. */
export function wayLacks(c: ReturnType<typeof connectionOf>, v: Via): string {
  if (v === "relay") return c.relayReady ? "" : "Off";
  if (v === "tailscale") {
    if (c.tsOn && c.tsFound) return "";
    // The hub fills `found` and `setup` whatever the owner's switch says: Tailscale is on its computer with either.
    if (!c.tsFound && !c.tsSetup) return "Not on the hub's computer";
    if (!c.tsOn) return "Off";
    return "Not sharing the hub yet";
  }
  if (v === "custom") return c.custom ? "" : "Not set";
  return "";
}
/**
 * Whether screens on the local network reach the hub: on, at an address beyond its own machine. A hub that says
 * nothing of it (an earlier one) is taken to, as before.
 */
export function lanReady(c: ReturnType<typeof connectionOf>): boolean {
  return c.lanKnown ? c.lanOn && !!c.lanFound : true;
}

/**
 * The ways screens reach the hub now, as Places' row "Connection" says them (one helper for both): the relay first
 * ("pill.link", or "your relay" where the hub has its own), the local network while it reaches the hub (else only
 * this computer does), Tailscale while it shares the hub, and the owner's address. "Local network only",
 * "pill.link and local network", then "3 ways".
 */
export function waysInUse(c: ReturnType<typeof connectionOf>): string {
  // As `lanReady` says (inline: the tests read this function alone).
  const lan = c.lanKnown ? c.lanOn && !!c.lanFound : true;
  const names = [c.relayOn ? (c.relayUrl ? "your relay" : "pill.link") : "", lan ? "local network" : "this computer", c.tsOn && c.tsFound ? "Tailscale" : "", c.custom ? "your address" : ""].filter(Boolean);
  if (names.length === 1) return lan ? "Local network only" : "This computer only";
  if (names[0] !== "pill.link") names[0] = names[0]!.replace(/^./, (l) => l.toUpperCase());
  return names.length === 2 ? `${names[0]} and ${names[1]}` : `${names.length} ways`;
}
/** A person's first name, from the member row. */
const first = (name: string) => name.trim().split(/\s+/)[0] ?? "";
/** What a device runs: "iOS 26, Safari". */
const runsOf = (d: Row) => [str(d.os), str(d.client)].filter(Boolean).join(", ");

// The devices' names, as the area last read them: the bar's title and the search read them with no hook of their own.
const [deviceNames, setDeviceNames] = createSignal<Array<{ id: string; name: string; runs: string }>>([], { ownedWrite: true });

/** The bar's name for a page of the area. */
export function devicesTitle(path: string[]): string {
  if (!path.length) return "Devices";
  if (path[0] === "pair") return "Pair a device";
  if (path[0] === "connections") return "Connections";
  return deviceNames().find((d) => d.id === path[0])?.name || "Device";
}

/** What the search of Settings finds in the area, area-relative. Its Connected to row is General's too, and found there. */
export function devicesIndex(): Array<{ words: string; name: string; path: string[] }> {
  return [
    { name: "Pair a device", path: ["pair"], words: "pairing link code scan qr add phone tablet sign in tailscale relay pill.link" },
    { name: "Signed in", path: [], words: "devices sessions screens" },
    { name: "Connections", path: ["connections"], words: "ways to reach your hub this device route address pill.link tailscale local network lan pin hub key trust" },
    ...deviceNames().map((d) => ({ name: d.name, path: [d.id], words: `${d.runs} rename` })),
    { name: "Sign out a device", path: [], words: "revoke remove log out" },
  ];
}

/** What Devices says of itself on the list of areas: "Approve sign-in" while one waits, else how many are signed in. */
export function devicesSaysOf(devices: number, waiting: number): string {
  if (waiting) return "Approve sign-in";
  return devices ? (devices === 1 ? "1 device" : `${devices} devices`) : "No devices yet";
}
// The rows the list of areas reads Devices by, made once, outside any page of Devices.
let devicesLook: (() => { devices: number; waiting: number }) | null = null;
function devicesNow(): { devices: number; waiting: number } {
  devicesLook ??= runWithOwner(null, () =>
    createRoot(() => {
      const devices = useRows("device", () => ({ kind: "device" }));
      const ws = useRows("workspace", () => ({ kind: "workspace" }));
      const members = useRows("member", () => ({ kind: "member" }));
      return createMemo(() => {
        const w = ws()[0];
        const at = Date.now();
        const asks = (((w?.pairing_requests as Row[] | undefined) ?? []) as Row[]).filter((r) => r.state === "waiting" && Number(r.expires_at) > at);
        const enrollments = ((w?.enrollments as Row[] | undefined) ?? []) as Row[];
        // Only the sign-ins this member can approve: the ones that used a link of theirs.
        const waiting = asks.filter((r) => makerOf(r, enrollments, status()?.member ?? "", members()).mine).length;
        return { devices: devices().filter((d) => !d.revoked).length, waiting };
      });
    }),
  )!;
  return devicesLook();
}
export const devicesSays = (): string => devicesSaysOf(devicesNow().devices, devicesNow().waiting);
export const devicesWaits = (): number => devicesNow().waiting;

/**
 * The devices let in since "Pair a device" opened: none until the rows were read (`before` is null while they load,
 * so a page that opens before its rows never counts every device as new), then those not in that first list.
 */
export function pairedSince(before: ReadonlySet<string> | null, shown: readonly Row[]): Row[] {
  return before ? shown.filter((x) => !before.has(str(x.id))) : [];
}
/** Whether a denied sign-in revoked the link on screen, so a new one is made: it used that very link. */
export const remintsOnDeny = (denied: string, enrollment: string): boolean => !!denied && denied === enrollment;

/** The devices, this member, the people and the connection, as every page of the area reads them. */
function useDevicesData() {
  const m = useModel();
  const { rows: devices, loaded } = useRowsLoaded("device", () => ({ kind: "device", order: [{ field: "name" }] }));
  const members = useRows("member", () => ({ kind: "member" }));
  const self = createMemo(selfDevice);
  const me = () => status()?.member ?? "";
  const shown = createMemo(() => {
    const list = devices().filter((d) => !d.revoked);
    // This device first, then the others by name.
    return [...list].sort((a, b) => Number(b.id === self()) - Number(a.id === self()) || str(a.name).localeCompare(str(b.name)));
  });
  createEffect(shown, (list) => void setDeviceNames(list.map((d) => ({ id: str(d.id), name: str(d.name), runs: runsOf(d) }))));
  /** Whether a device is this member's own. One that names nobody counts as theirs: the hub decides. */
  const mine = (d: Row) => !str(d.member) || !me() || str(d.member) === me();
  const person = (id: string) => (members().find((x) => x.id === id) ?? null) as Row | null;
  const c = () => connectionOf(m.workspace());
  return { m, shown, self, mine, person, c, loaded };
}

/** "Waiting to sign in": a row a screen, Deny and Approve at its end, each at once; Approve only on this member's link. */
function WaitingSection(props: { onAnswered?: (request: Row, yes: boolean) => void }): JSX.Element {
  const waiting = useWaiting();
  const maker = useMaker();
  return (
    <Show when={waiting().length}>
      <Sec title="Waiting to sign in" id={uid("dw")} class="u-set-sec">
        <ul class="u-list" aria-label="Waiting to sign in">
          <For each={waiting()} keyed={(r) => str(r.id)}>
            {(r) => <WaitingRow request={r()} maker={maker(r())} onAnswered={props.onAnswered} />}
          </For>
        </ul>
      </Sec>
    </Show>
  );
}

function WaitingRow(props: { request: Row; maker: { mine: boolean; name: string }; onAnswered?: (request: Row, yes: boolean) => void }): JSX.Element {
  const { why, busy, act } = useAct("Not answered");
  const r = () => props.request;
  const what = () => (props.maker.mine ? "wants to sign in" : props.maker.name ? `only ${first(props.maker.name)} can approve` : "only whoever made the link can approve");
  const second = () => (str(r().os) ? `${str(r().os)}, ${what()}` : what().replace(/^./, (l) => l.toUpperCase()));
  const answer = (yes: boolean) =>
    void act(yes ? "device.approve_pairing" : "device.deny_pairing", { request: str(r().id) }).then((ok) => ok && props.onAnswered?.(r(), yes));
  return (
    <li data-request={str(r().id)}>
      <LRow
        name={str(r().name)}
        second={second()}
        trail={
          <span class="u-set-acts">
            <Btn disabled={busy()} aria-label={`Deny ${str(r().name)}`} onClick={() => answer(false)}>
              Deny
            </Btn>
            <Show when={props.maker.mine}>
              <Btn kind="pri" disabled={busy()} aria-label={`Approve ${str(r().name)}`} onClick={() => answer(true)}>
                Approve
              </Btn>
            </Show>
          </span>
        }
      />
      <Why why={why()} />
    </li>
  );
}

/** "Hub": the one row out. How screens reach the hub is Places' page "Connection". */
function HubSection(props: { go: SettingsGo; c: ReturnType<typeof connectionOf> }): JSX.Element {
  const live = useRelayStatus(() => props.c.relayOn);
  const replaced = () => props.c.relayOn && str(live()?.state) === "replaced";
  return (
    <Sec title="Hub" id={uid("dh")} class="u-set-sec">
      <ul class="u-list">
        <li>
          <LRow
            name="Connection"
            trail={<span class={replaced() ? "u-set-v fault" : "u-set-v"}>{replaced() ? "Relay replaced" : waysInUse(props.c)}</span>}
            chevron
            onClick={() => props.go("places", ["connection"])}
          />
        </li>
      </ul>
    </Sec>
  );
}

/** A device's row: its name over what it runs and whose it is, when it was last seen at its end, to its page. */
function DeviceRow(props: { d: Row; here: boolean; who: string; go: SettingsGo; more?: LMoreProps }): JSX.Element {
  const now = useSecond();
  const mark = () => (props.here ? "this device" : props.who ? `paired by ${props.who}` : "");
  const second = () => {
    const runs = runsOf(props.d);
    return runs ? [runs, mark()].filter(Boolean).join(", ") : mark().replace(/^./, (l) => l.toUpperCase());
  };
  const seen = () => (props.here ? "Now" : props.d.last_seen ? since(Number(props.d.last_seen), now()) : "");
  return (
    <li data-device={str(props.d.id)} class={props.more ? "us-more-r" : undefined}>
      <LRow name={str(props.d.name)} second={second() || undefined} trail={<span class="u-set-v num">{seen()}</span>} chevron={!props.more} onClick={() => props.go("devices", [str(props.d.id)])} />
      {/* On the phone, Sign out of one of this member's other devices is behind a quiet More beside the row (#19458). */}
      <Show when={props.more}>{(mo) => <LMore {...mo()} />}</Show>
    </li>
  );
}

/** "This device": the one row out to the ways this screen reaches its hub, saying the way in use (or the hub's new key). */
function ThisDeviceSection(props: { go: SettingsGo }): JSX.Element {
  const said = () => connectionWord();
  return (
    <Sec title="This device" id={uid("dt")} class="u-set-sec">
      <ul class="u-list">
        <ConnectedTo kit />
        <li>
          <LRow
            name="Connections"
            second="Ways to reach your hub"
            trail={<span class={said().fault ? "u-set-v fault" : "u-set-v"}>{said().word}</span>}
            chevron
            onClick={() => props.go("devices", ["connections"])}
          />
        </li>
      </ul>
    </Sec>
  );
}

/** The page "Devices": the sign-ins that wait, who is signed in, this device's connections, the row out to the hub's. */
function DevicesPage(props: { go: SettingsGo }): JSX.Element {
  const d = useDevicesData();
  const whoOf = (x: Row) => (d.mine(x) ? "" : first(str(d.person(str(x.member))?.name)));
  // Sign out from the list on the phone: only this member's other devices (the hub lets only whoever paired one sign
  // it out), through the same confirm as the device's page.
  const out = useAct("Not revoked");
  const [asking, setAsking] = createSignal<Row | null>(null);
  const moreOf = (x: Row): LMoreProps | undefined =>
    phone() && d.mine(x) && x.id !== d.self()
      ? { label: `More for ${str(x.name)}`, items: [{ value: "out", label: "Sign out", danger: true }], onSelect: () => (out.setWhy(""), setAsking(x)) }
      : undefined;
  const signOut = () => {
    const x = asking();
    if (!x) return;
    const n = str(x.name);
    void out.act("device.revoke", { device: str(x.id) }).then((ok) => {
      if (!ok) return;
      setAsking(null);
      toast(`${n} signed out`);
    });
  };
  return (
    <div class="u-set-col u-set-dev">
      <WaitingSection />
      <Sec title="Signed in" id={uid("ds")} class="u-set-sec">
        <div class="u-set-head-act">
          <Btn icon="i-plus" onClick={() => props.go("devices", ["pair"])}>
            Pair a device
          </Btn>
        </div>
        <Show when={d.shown().length} fallback={<p class="u-set-none">No devices yet</p>}>
          <ul class="u-list" aria-label="Signed in">
            <For each={d.shown()} keyed={(x) => str(x.id)}>
              {(x) => <DeviceRow d={x()} here={x().id === d.self()} who={whoOf(x())} go={props.go} more={moreOf(x())} />}
            </For>
          </ul>
        </Show>
      </Sec>
      <ThisDeviceSection go={props.go} />
      <HubSection go={props.go} c={d.c()} />
      <Confirm
        open={!!asking()}
        title={`Sign out ${str(asking()?.name)}?`}
        lead="It has to be paired again to sign in."
        ok="Sign out"
        danger
        busy={out.busy()}
        why={asking() ? out.why() : ""}
        onCancel={() => setAsking(null)}
        onOk={signOut}
      />
    </div>
  );
}

/** A device's page: its name (a text that renames it), its facts, what is kept on this one, and signing it out last. */
function DevicePage(props: { id: string; go: SettingsGo }): JSX.Element {
  const d = useDevicesData();
  const now = useSecond();
  const x = createMemo(() => (d.shown().find((r) => str(r.id) === props.id) ?? null) as Row | null);
  const here = () => props.id === d.self();
  const own = () => !!x() && d.mine(x()!);
  const who = () => (x() && !own() ? d.person(str(x()!.member)) : null);
  const seen = () => (x()?.last_seen ? since(Number(x()!.last_seen), now()) : "");
  const rename = useAct("Not renamed");
  const out = useAct("Not revoked");
  const [naming, setNaming] = createSignal(false);
  const [name, setName] = createSignal("");
  const [asking, setAsking] = createSignal(false);
  const saveName = () => {
    const v = name().trim();
    if (!v || v === str(x()?.name)) return void setNaming(false);
    void rename.act("device.rename", { device: props.id, name: v }).then((ok) => ok && setNaming(false));
  };
  const signOut = () => {
    const n = str(x()?.name);
    void out.act("device.revoke", { device: props.id }).then((ok) => {
      setAsking(false);
      if (!ok) return;
      props.go("devices");
      toast(`${n} signed out`);
    });
  };
  return (
    <Show when={x()} fallback={<p class="u-set-none">{d.loaded() ? "This device isn't signed in any more." : ""}</p>}>
      <div class="u-set-col u-set-dev">
        <Show when={here()}>
          <p class="u-set-lead">This device</p>
        </Show>
        <Sec title="Device" id={uid("dd")} class="u-set-sec">
          <ul class="u-list">
            <li>
              {/* Any member renames any device (`device.rename`); only signing out is the pairer's. */}
              <LRow
                name="Name"
                trail={<span class="u-set-v">{str(x()!.name)}</span>}
                chevron
                onClick={() => {
                  setName(str(x()!.name));
                  rename.setWhy("");
                  setNaming(true);
                }}
              />
            </li>
            <Show when={str(x()!.os)}>
              <li>
                <LRow name="System" trail={<span class="u-set-v">{str(x()!.os)}</span>} />
              </li>
            </Show>
            <Show when={str(x()!.client)}>
              <li>
                <LRow name="Client" trail={<span class="u-set-v">{str(x()!.client)}</span>} />
              </li>
            </Show>
            <Show when={who()}>
              {(w) => (
                <li>
                  <LRow name="Paired by" second={`Only ${first(str(w().name))} can sign out this device.`} trail={<span class="u-set-v">{str(w().name)}</span>} />
                </li>
              )}
            </Show>
            <Show when={!here() && seen()}>
              <li>
                <LRow name="Last seen" trail={<span class="u-set-v num">{seen()}</span>} />
              </li>
            </Show>
          </ul>
        </Sec>
        <Show when={here()}>
          <Sec title="Kept on this device" id={uid("dk")} class="u-set-sec">
            <ul class="u-list">
              <li>
                <LRow name="Appearance" chevron onClick={() => props.go(appearanceListed() ? "appearance" : "general")} />
              </li>
              <li>
                <LRow name="Snooze intervals" chevron onClick={() => props.go("general", ["snooze"])} />
              </li>
            </ul>
          </Sec>
          {/* The ways this screen reaches its hub: this device's own, so on its own page. */}
          <DeviceConnections />
        </Show>
        {/* This device signs itself out: the hub told, and its keys let go of here. */}
        <Show when={here()}>
          <SignOutHere />
        </Show>
        {/* Only this member's other devices: the hub lets only whoever paired one sign it out. */}
        <Show when={own() && !here()}>
          <div class="u-set-danger">
            <Btn kind="danger" onClick={() => (out.setWhy(""), setAsking(true))}>
              {`Sign out ${str(x()!.name)}`}
            </Btn>
            <Show when={!asking()}>
              <Why why={out.why()} />
            </Show>
          </div>
        </Show>
        <Sheet
          open={naming()}
          title="Name"
          onClose={() => setNaming(false)}
          initialFocus=".u-input"
          foot={
            <Btn kind="pri" disabled={rename.busy() || !name().trim()} onClick={saveName}>
              Save
            </Btn>
          }
        >
          <form
            onSubmit={(e) => {
              e.preventDefault();
              saveName();
            }}
          >
            <Field label="Name" value={name()} onInput={setName} error={rename.why() || undefined} required />
          </form>
        </Sheet>
        <Confirm
          open={asking()}
          title={`Sign out ${str(x()!.name)}?`}
          lead="It has to be paired again to sign in."
          ok="Sign out"
          danger
          busy={out.busy()}
          why={asking() ? out.why() : ""}
          onCancel={() => setAsking(false)}
          onOk={signOut}
        />
      </div>
    </Show>
  );
}

/** What stands in place of the link while the way picked cannot carry one: one line, and the press that readies it. */
function WayLacks(props: { via: Via; c: ReturnType<typeof connectionOf> }): JSX.Element {
  const { why, busy, act } = useAct("Not turned on", (r) => hubWords(r, "Not turned on"));
  const c = () => props.c;
  return (
    <div class="u-set-lack" data-via={props.via}>
      <Show when={props.via === "relay"}>
        <Show when={c().relayKeyed} fallback={<p class="u-set-none">This hub hasn't made its relay key yet. Restart it on a version with the relay.</p>}>
          <p class="u-set-none">{c().relayUrl ? "Turn on your relay to pair through it." : "Turn on the pill.link relay to pair through it."}</p>
          <Btn disabled={busy()} aria-busy={busy() ? "true" : undefined} onClick={() => void act("workspace.set_connection", { relay: true })}>
            {busy() ? "Turning on…" : "Turn on relay"}
          </Btn>
        </Show>
      </Show>
      <Show when={props.via === "tailscale"}>
        <Show
          when={!(c().tsOn && c().tsSetup)}
          fallback={
            <>
              <p class="u-set-none">Tailscale isn't sharing the hub yet. Run this on the hub's computer.</p>
              <Code code={c().tsSetup} bare label="The line to run on the hub's computer" copyLabel="Copy the line to run on the hub's computer" compact />
            </>
          }
        >
          <Show when={c().tsFound || c().tsSetup} fallback={<p class="u-set-none">Tailscale isn't on the hub's computer.</p>}>
            <p class="u-set-none">Turn on Tailscale to pair through it.</p>
            <Btn disabled={busy()} aria-busy={busy() ? "true" : undefined} onClick={() => void act("workspace.set_connection", { tailscale: true })}>
              {busy() ? "Turning on…" : "Turn on Tailscale"}
            </Btn>
          </Show>
        </Show>
      </Show>
      <Show when={props.via === "custom"}>
        <p class="u-set-none">No address set</p>
      </Show>
      <Why why={why()} />
    </div>
  );
}

/** The link of a way that is ready: the code to scan, the link as a code line, and how long it lasts. */
function WayLink(props: { via: Via; denied?: string }): JSX.Element {
  const p = usePairLink(() => props.via);
  // The screen that used this link was denied: the hub revoked the link, so the next one is made now.
  createEffect(
    () => props.denied ?? "",
    (e) => void (remintsOnDeny(e, str(p.link()?.enrollment)) && p.mint()),
  );
  // A link that failed and none on screen yet: the refusal, and a new try.
  return (
    <div class="u-set-link">
      <Show
        when={!p.stale()}
        fallback={
          <>
            <p class="u-set-none">{p.stale() === "revoked" ? "Link replaced" : "Link expired"}</p>
            <Btn onClick={() => void p.mint()}>New link</Btn>
          </>
        }
      >
        <Show
          when={p.url()}
          fallback={
            <Show when={!p.loading()} fallback={<Making class="u-set-qr" pending="link" label="Generating pairing link…" />}>
              <p class="u-set-fail" role="alert">
                Couldn't make a pairing link.
              </p>
              <Btn onClick={() => void p.mint()}>Try again</Btn>
            </Show>
          }
        >
          <div class="u-set-qr" innerHTML={qrSvg(p.url(), { label: "Pairing code" })} />
          <Code code={p.url()} bare wrap label="Pairing link" copyLabel="Copy pairing link" compact />
          <Show when={!p.held()}>
            <p class="u-set-lead" data-ttl>
              Expires in 15 minutes. Works once.
            </p>
          </Show>
        </Show>
      </Show>
    </div>
  );
}

/** The page "Pair a device": who was let in since it opened, who waits, the way the link goes and the link. */
function PairPage(props: { go: SettingsGo }): JSX.Element {
  const d = useDevicesData();
  const [pick, setPick] = createSignal<Via | null>(null);
  const via = (): Via => pick() ?? defaultVia(d.c());
  const ready = () => !wayLacks(d.c(), via());
  // Who was let in since the page opened: the devices it did not hold once its rows were read (review 1, P2-4: the
  // rows come a moment after the page, so the list is taken when they have loaded, never while it is still empty).
  const [before, setBefore] = createSignal<Set<string> | null>(null);
  createEffect(
    () => d.loaded(),
    (l) => void (l && !before() && setBefore(new Set(d.shown().map((x) => str(x.id))))),
  );
  const paired = createMemo(() => pairedSince(before(), d.shown()));
  // A screen denied on this page revoked the link it used (`device.deny_pairing`): a new one is made at once, not left
  // to read "Link replaced" (review 1, P2-5).
  const [denied, setDenied] = createSignal("");
  const pid = uid("pt");
  return (
    <div class="u-set-col u-set-dev">
      <Show when={paired().length}>
        <Sec title="Signed in" id={uid("dp")} class="u-set-sec">
          <ul class="u-list">
            <For each={paired()} keyed={(x) => str(x.id)}>
              {(x) => <DeviceRow d={x()} here={false} who="" go={props.go} />}
            </For>
          </ul>
        </Sec>
      </Show>
      <WaitingSection onAnswered={(r, yes) => void (!yes && setDenied(str(r.enrollment)))} />
      <Sec title="Pairing link" id={uid("dl")} class="u-set-sec">
        <ul class="u-list">
          <li>
            <div class="u-row u-set-choice">
              <span class="u-row-t">
                <label class="u-row-n" for={pid}>
                  Pair through
                </label>
                <Show when={WAY_LINE[via()]}>
                  <span class="u-row-s">{WAY_LINE[via()]}</span>
                </Show>
              </span>
              <span class="u-row-e">
                <Select
                  id={pid}
                  value={via()}
                  options={(["relay", "tailscale", "custom", "local"] as Via[]).map((v) => {
                    const lacks = wayLacks(d.c(), v);
                    return { value: v, name: lacks ? `${wayName(d.c(), v)}, ${lacks.toLowerCase()}` : wayName(d.c(), v) };
                  })}
                  onChange={(v) => setPick(v as Via)}
                />
              </span>
            </div>
          </li>
        </ul>
        <Show when={ready()} fallback={<WayLacks via={via()} c={d.c()} />}>
          {/* Keyed on the way: a new way makes a new link, and the old one is revoked as it leaves. */}
          <Show when={via()} keyed>
            {(v) => <WayLink via={v} denied={denied()} />}
          </Show>
        </Show>
      </Sec>
      <HubSection go={props.go} c={d.c()} />
    </div>
  );
}

/** The area Devices: the page at `path`, inside Settings (the shell draws the bar from `devicesTitle`). */
export function DevicesArea(props: { path: string[]; go: SettingsGo }): JSX.Element {
  const at = () => props.path[0] ?? "";
  return (
    <Show when={at()} fallback={<DevicesPage go={props.go} />} keyed>
      {(p) =>
        p === "pair" ? (
          <PairPage go={props.go} />
        ) : p === "connections" ? (
          // Its own address, so it opens at once (the health mark's Review), even while the hub's changed key holds
          // the line and no device row has come yet.
          <div class="u-set-col u-set-dev">
            <DeviceConnections />
          </div>
        ) : (
          <DevicePage id={p} go={props.go} />
        )
      }
    </Show>
  );
}
