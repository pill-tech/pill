// Add your phone: pill.link first (the owner's ruling: the default everywhere), switched on and off for real
// (`workspace.set_connection`) with its live state, then the app's own pairing link (`PairBox`: `device.pair_link`, its
// QR code, the link to copy, its fifteen minutes, and Approve or Deny for a device that opened it). The other ways
// (Tailscale, an address, Local) are folded under it. The devices listed are the workspace's own.

import { For, Show, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Switch as Toggle } from "@ui-sdk/solid/switch";
import { Collapsible, CollapsiblePanel, CollapsibleTrigger } from "@ui-sdk/solid/collapsible";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { str } from "../ui";
import { useAct } from "../settings/Form";
import { hubWords } from "../settings/AttachPlugin";
import { Asking, PairBox, TailscaleSetup, defaultVia, useMaker } from "../settings/Devices";
import type { Via } from "../settings/Devices";
import { WAYS } from "./data";
import type { Setup } from "./live";
import { setProgress } from "./live";
import { setViaPick, viaPick } from "./pick";
import { PAIR_MOVE, fallbackWay, pairMove } from "./state";
import { I, Pane, openOnboarding } from "./parts";
import { ModeBand } from "./ModeBand";

/** A device's icon: a phone or a tablet as a phone, anything else as a computer. */
export function DeviceIcon(props: { os: string }): JSX.Element {
  return <Show when={/ios|ipados|android|iphone|ipad/i.test(props.os)} fallback={<I i="i-laptop" />}>
    <I i="i-phone" />
  </Show>;
}

/** The pill.link switch, its live state, and why it cannot be turned on yet. */
export function RelayRow(props: { s: Setup }): JSX.Element {
  const s = props.s;
  const { why, busy, act } = useAct("Not changed", (r) => hubWords(r, "Not changed"));
  const c = () => s.conn();
  return (
    <div class="onb-relay" data-on={c().relayOn ? "" : undefined}>
      <div>
        <b id="onb-relay-t">pill.link</b>
        <small role="status" class={s.relay().tone === "wait" ? "onb-wait" : undefined}>
          {s.relay().word}
        </small>
      </div>
      <Toggle
        class="u-switch"
        checked={c().relayOn}
        disabled={busy() || (!c().relayOn && !c().relayKeyed)}
        aria-labelledby="onb-relay-t"
        aria-describedby={!c().relayKeyed && !c().relayOn ? "onb-relay-k" : undefined}
        onCheckedChange={(v: boolean) => void act("workspace.set_connection", { relay: v })}
      >
        <i />
      </Toggle>
      <Show when={!c().relayKeyed && !c().relayOn}>
        <p class="onb-note onb-fault" id="onb-relay-k">
          Pill hasn't made its pill.link key yet. Restart it on a version with pill.link.
        </p>
      </Show>
      <Show when={why()}>
        <p class="onb-fault" role="alert">
          {why()}
        </p>
      </Show>
    </div>
  );
}

/** Devices waiting on the person's approval now, with the app's own Approve and Deny. */
export function PairRequests(props: { s: Setup }): JSX.Element {
  const maker = useMaker();
  return (
    <Show when={props.s.waiting().length}>
      <div class="plc onb-pairw onb-real">
        <ul class="ppas" aria-label="Waiting to sign in">
          <For each={props.s.waiting()} keyed={(r) => str(r.id)}>
            {(r) => <Asking request={r()} maker={maker(r())} onDenied={() => {}} />}
          </For>
        </ul>
      </div>
    </Show>
  );
}

/** The way a link goes now, and whether it can: pill.link while it is on and keyed, the rest as Settings says. */
export function useVia(s: Setup) {
  // pill.link first (the owner's ruling): the default whenever this hub can use it, on or off; else as Settings picks.
  const via = (): Via => viaPick() ?? (fallbackWay(s.conn()) === "relay" ? "relay" : defaultVia(s.conn()));
  const ready = (v: Via) => {
    const c = s.conn();
    return v === "relay" ? c.relayReady : v === "tailscale" ? c.tsOn && !!c.tsFound : v === "custom" ? !!c.custom : true;
  };
  return { via, pick: (v: Via) => setViaPick(v), ready, canPair: () => ready(via()), move: () => pairMove(via(), s.conn()) };
}

export function DevicesStep(props: { s: Setup }): JSX.Element {
  const s = props.s;
  const w = useVia(s);
  const [ways, setWays] = createSignal(false, { ownedWrite: true });
  const relayWay = () => w.via() === "relay";
  const paired = () => s.others().length > 0;
  const turnOn = useAct("Not turned on", (r) => hubWords(r, "Not turned on"));
  const shown = createMemo((): Via | null => (w.canPair() ? w.via() : null));
  const way = () => WAYS.find((x) => x[0] === w.via()) ?? WAYS[0]!;
  // pill.link without its key cannot be turned on here (its switch says why); held, never `disabled`, so focus stays.
  const moveOff = () => turnOn.busy() || (w.move() === "relay-on" && !s.conn().relayKeyed);
  // The primary button swaps (the move for Continue once the way is ready, and back): focus follows to the new one when
  // the one it replaced held it, never dropped to the page. `held` is the primary button focused now: its focus says so,
  // a blur while it is still on the page clears it, and a button removed while focused (no blur to trust) is the swap.
  let held: HTMLButtonElement | null = null;
  const keep = (el: HTMLButtonElement) => {
    el.addEventListener("focus", () => (held = el));
    el.addEventListener("blur", () => queueMicrotask(() => held === el && el.isConnected && document.activeElement !== el && (held = null)));
    requestAnimationFrame(() => {
      const gone = held !== null && held !== el && !held.isConnected;
      if (!gone) return;
      held = null;
      // Only into a page that lost it: focus the person moved elsewhere meanwhile stays where they put it.
      const at = document.activeElement;
      if (el.isConnected && (!at || at === document.body || !at.isConnected)) el.focus();
    });
  };
  const doMove = () => {
    if (moveOff()) return;
    const m = w.move();
    if (m === "relay-on") void turnOn.act("workspace.set_connection", { relay: true });
    else if (m === "tailscale-on") void turnOn.act("workspace.set_connection", { tailscale: true });
    else w.pick(m === "use-relay" ? "relay" : "local");
  };
  return (
    <Pane
      h="Add your phone"
      lede="pill.link reaches your Pill from anywhere, end-to-end encrypted."
      band={<ModeBand agent={false} />}
      acts={
        <>
          <Show
            when={w.canPair()}
            fallback={
              /* Each way's own first move (`pairMove`): pill.link turned on, Tailscale turned on, or (a way that cannot
                 be made ready here) back to pill.link, or to Local while pill.link has no key to turn on with. One
                 button whatever the move, so focus stays on it as the move changes. */
              <button type="button" class="onb-btn pri" ref={keep} aria-disabled={moveOff() ? "true" : undefined} aria-describedby={w.move() === "relay-on" && !s.conn().relayKeyed && !s.conn().relayOn ? "onb-relay-k" : undefined} onClick={doMove}>
                {turnOn.busy() ? "Turning on" : PAIR_MOVE[w.move()]}
              </button>
            }
          >
            <button type="button" class="onb-btn pri" ref={keep} aria-disabled={paired() ? undefined : "true"} aria-describedby={paired() ? undefined : "onb-why"} onClick={() => paired() && openOnboarding("ready")}>
              Continue
            </button>
          </Show>
          <button
            type="button"
            class="onb-btn q"
            onClick={() => {
              setProgress((p) => ({ ...p, skipped: { ...p.skipped, devices: true } }));
              openOnboarding("ready");
            }}
          >
            Skip for now
          </button>
          <Show when={w.canPair() && !paired()}>
            <p class="onb-why" id="onb-why">
              Pair a phone to continue, or skip for now.
            </p>
          </Show>
          <Show when={turnOn.why()}>
            <p class="onb-why onb-fault" role="alert">
              {turnOn.why()}
            </p>
          </Show>
        </>
      }
    >
      <RelayRow s={s} />
      <Show when={!relayWay()}>
        <div class="onb-relay onb-way">
          <div>
            <b>{way()[1]}</b>
            <small>{way()[2]}</small>
          </div>
        </div>
      </Show>
      <Show
        when={shown()}
        keyed
        fallback={
          <Show when={w.via() !== "relay"}>
            <div class="plc onb-pairw onb-real">
              <Show when={w.via() === "tailscale"}>
                <Show
                  when={s.conn().tsOn && s.conn().tsSetup}
                  fallback={<p class="onb-note">{s.conn().tsFound ? "Turn on Tailscale to pair through it." : "Tailscale isn't on the hub's computer."}</p>}
                >
                  <TailscaleSetup line={s.conn().tsSetup} />
                </Show>
              </Show>
              <Show when={w.via() === "custom"}>
                <p class="onb-note">No address of your own is set for Pill. Add one in Settings, Places.</p>
              </Show>
            </div>
          </Show>
        }
      >
        {(v) => (
          <div class="plc onb-pairw onb-real">
            <PairBox via={v} />
          </div>
        )}
      </Show>
      {/* A device waiting on approval while no pairing link is on screen: its Approve and Deny all the same. */}
      <Show when={!shown()}>
        <PairRequests s={s} />
      </Show>
      <Collapsible class="onb-grp" open={ways()} onOpenChange={(o: boolean) => setWays(o)}>
        <CollapsibleTrigger class="onb-lk">
          Other ways to connect
          <I i={ways() ? "i-down" : "i-chev"} s />
        </CollapsibleTrigger>
        <CollapsiblePanel>
          <SegmentedControl class="onb-opts two" orientation="vertical" aria-label="How devices reach Pill" value={w.via()} onValueChange={(v: string | null) => v && w.pick(v as Via)}>
            <For each={WAYS}>
              {(x) => (
                <SegmentedControlItem value={x[0]}>
                  <I i="i-check" s />
                  <span>{x[1]}</span>
                  <small>{x[2]}</small>
                </SegmentedControlItem>
              )}
            </For>
          </SegmentedControl>
        </CollapsiblePanel>
      </Collapsible>
      <div class="onb-grp">
        <span class="onb-lab">Devices</span>
        <div class="onb-dev" data-device={s.self() || undefined}>
          <I i="i-laptop" />
          <span>This computer</span>
          <small>Here</small>
        </div>
        <For each={s.others()}>
          {(d: Row) => (
            <div class="onb-dev" data-device={str(d.id)}>
              <DeviceIcon os={str(d.os)} />
              <span>{str(d.name) || "A device"}</span>
              <small>{str(d.os)}</small>
            </div>
          )}
        </For>
      </div>
    </Pane>
  );
}
