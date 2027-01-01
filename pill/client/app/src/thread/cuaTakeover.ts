// Who drives the desktop a thread holds, and this device's part in it: Take over and Hand back, for every form of computer
// use's preview (`CuaPreview.tsx`) and for the line that stands in its place while it is hidden (`Thread.tsx`).
//
// The machine's row alone says who drives (`computer_use.lease.controller`), so what is said is true on every device. What
// is done here reaches the machine only once this device took it over too (`mine`): a person who took it over elsewhere
// never makes every open view a second pair of hands. Built as a cloud sandbox's take over is (`LiveSessionPreview.tsx`).
//
// Handed back as this device lets go of it: the enlarged view closed, another thread shown, the pane out of sight or gone.
// Not so on the computer that is driven (`here`): there the person goes on in the machine's own windows. The machine hands
// back one that nobody drove from Pill for 5 minutes, there too: a page left open says nothing of a person being there.
//
// What is done goes in the order it was done, and never twice. Input the hub refuses as from a device that does not drive
// (its line is new, and the take over is still on its way) was not passed on: the desktop is taken over again, once, and
// that input sent after it. Any other that did not go is said.

import { createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { CuaHumanInput } from "@pill/sync";
import { link, sendCuaInput, status, takeOverCua } from "../sync";
import { toast } from "../kit/Toast";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/thread";
import { onPark, useParked } from "./parked";
import { TAKEOVER_WITHIN_MS } from "./sandboxScreen";

/** How long the hub holds a desktop for a device whose line dropped (`TAKEOVER_GRACE_MS`): back later than this, it is not taken again unasked. */
export const GRACE_MS = 15_000;
/** The hub's words for input from a line that did not take the desktop over (`cua_takeover.rs`, `NOT_DRIVING`): none of it was passed on. */
export const NOT_DRIVING = "Take over this screen first";

export interface CuaTakeoverOptions {
  thread: Accessor<string>;
  /** The driven machine, where it is not the thread's own. */
  node: Accessor<string | null>;
  /** The hub, the machine and this member can: the desktop may be taken over now. */
  can: Accessor<boolean>;
  /** This member is the owner, on a hub that offers it: anyone else is told who drives, and can change nothing. */
  owner: Accessor<boolean>;
  /** The thread holds the desktop. */
  active: Accessor<boolean>;
  /** The machine's row says a person drives it. */
  human: Accessor<boolean>;
  /** This device is the machine. */
  here: Accessor<boolean>;
}

export interface CuaTakeover {
  /** This member may take it over and hand it back: the owner alone, where the hub offers it. */
  owner: Accessor<boolean>;
  /** Taken over or handed back from here: offered at all. */
  offered: Accessor<boolean>;
  /** A person drives it, and it is not on its way back. */
  held: Accessor<boolean>;
  /** This device is the one that does. */
  mine: Accessor<boolean>;
  /** Another device does, and this one asked for nothing. */
  elsewhere: Accessor<boolean>;
  /** What was asked and is not on the row yet. */
  asking: Accessor<"human" | "agent" | null>;
  /** Takes it over, or joins the device that did. */
  take: () => void;
  handBack: () => void;
  /** The view it is driven in closed. */
  letGo: () => void;
  input: (event: CuaHumanInput) => void;
}

/** One input, and its place among those of this device. */
interface Done {
  n: number;
  event: CuaHumanInput;
}

/** The status where a person drives: here, on another of the owner's devices, or, to anyone else, taken over. */
export const controlSaid = (c: Pick<CuaTakeover, "held" | "mine" | "owner">): string => (c.held() ? t(c.mine() ? "thread.live.inControl" : c.owner() ? "thread.cua.takenElsewhere" : "thread.cua.takenOver") : "");

export function createCuaTakeover(o: CuaTakeoverOptions): CuaTakeover {
  const [asked, setAsked] = createSignal<{ to: "human" | "agent" } | null>(null, { ownedWrite: true });
  const [mine, setMine] = createSignal(false, { ownedWrite: true });
  let waits: ReturnType<typeof setTimeout> | undefined;
  /** What was done while the desktop is taken over again, in order: none of it kept once that is answered. */
  let held: Done[] | null = null;
  let made = 0;
  /** When this device last said it drives, or was last on its line. */
  let there = 0;
  const human = createMemo(() => o.active() && o.human());
  const settle = () => {
    clearTimeout(waits);
    setAsked(null);
  };
  const send = (to: "human" | "agent", thread: string, node: string | null): Promise<boolean> => {
    there = Date.now();
    try {
      return Promise.resolve(takeOverCua(thread, to, node).answer).then((a) => a.ok, () => false);
    } catch {
      return Promise.resolve(false);
    }
  };
  const ask = (to: "human" | "agent") => {
    const [thread, node] = [untrack(o.thread), untrack(o.node)];
    const had = untrack(mine);
    const now = { to };
    clearTimeout(waits);
    setAsked(now);
    setMine(to === "human");
    const failed = (late: boolean) => {
      if (untrack(asked) !== now) return;
      settle();
      // The agent's already, or let go: there was nothing left to hand back.
      if (to === "agent" && !untrack(human)) return;
      setMine(to === "agent" && had);
      // Said not to have happened, so it may not happen yet: a take over still on its way is given back.
      if (to === "human" && late) void send("agent", thread, node);
      toast(t(to === "human" ? "thread.note.live.notTakenOver" : "thread.note.live.notHandedBack"));
    };
    waits = setTimeout(() => failed(true), TAKEOVER_WITHIN_MS);
    void send(to, thread, node).then((ok) => {
      if (!ok) return failed(false);
      // Joined, or handed back before the row said it was taken: it has nothing more to say.
      if (untrack(asked) === now && untrack(human) === (to === "human")) settle();
    });
  };
  const giveBack = () => {
    if (!untrack(mine)) return;
    // Nobody is there to be told how it went: the hub hands back what a device left.
    const [thread, node] = [untrack(o.thread), untrack(o.node)];
    settle();
    setMine(false);
    void send("agent", thread, node);
  };
  const letGo = () => void (!untrack(o.here) && giveBack());

  // The row says what was asked, or that it is the agent's again (handed back elsewhere, or after a while of nothing).
  createEffect(human, (now, was) => {
    const to = untrack(asked)?.to;
    if (to === (now ? "human" : "agent")) settle();
    if (was && !now && to !== "human") setMine(false);
  });
  createEffect(o.active, (on) => void (!on && (settle(), setMine(false))));
  let of = untrack(o.thread);
  let on = untrack(o.node);
  createEffect(
    () => [o.thread(), o.node()] as const,
    ([thread, node]) => {
      const was = [of, on] as const;
      [of, on] = [thread, node];
      if (was[0] === thread && (was[1] === node || untrack(human))) return;
      const drove = untrack(mine);
      settle();
      setMine(false);
      if (drove && !untrack(o.here)) void send("agent", ...was);
    },
  );
  onPark(useParked(), letGo);
  onCleanup(() => {
    clearTimeout(waits);
    letGo();
  });

  // The line came back: this device's hold on it is the line's, so it is taken again, unless the hub gave it back by now.
  createEffect(
    () => status()?.line === "open",
    (open) => void (!open && untrack(mine) && (there = Date.now())),
  );
  createEffect(link, (_, was) => {
    if (was === undefined || !untrack(mine)) return;
    if (Date.now() - there > GRACE_MS || !untrack(human)) return void setMine(false);
    void send("human", untrack(o.thread), untrack(o.node)).then((ok) => void (!ok && setMine(false)));
  });

  const asking = () => asked()?.to ?? null;
  const driven = () => human() && asking() !== "agent";
  /** This device drives it still, as the row and the person last said. */
  const drives = () => untrack(driven) && untrack(mine) && !untrack(asking) && untrack(o.owner);
  // ── What is done on it ──
  // One notice, however many went nowhere at once.
  const unsent = () => void toast({ id: "cua-input", text: t("thread.cua.inputFailed"), icon: "i-warn" });
  /** Sends one input. `again`: one that was refused, sent after the desktop was taken over again. */
  const tell = (one: Done, again = false) =>
    sendCuaInput(untrack(o.thread), one.event, untrack(o.node)).catch((err: unknown) => {
      // Handed back meanwhile: no longer wanted.
      if (!drives()) return;
      if ((err as Error | null)?.message !== NOT_DRIVING) return unsent();
      if (!again) return void (held ? held.push(one) : ((held = [one]), retake()));
      setMine(false);
      unsent();
    });
  const retake = () => {
    const [thread, node] = [untrack(o.thread), untrack(o.node)];
    void send("human", thread, node).then((ok) => {
      const was = (held ?? []).sort((a, b) => a.n - b.n);
      held = null;
      if (!drives() || untrack(o.thread) !== thread || untrack(o.node) !== node) return;
      if (ok) return was.forEach((one) => void tell(one, true));
      setMine(false);
      unsent();
    });
  };
  return {
    owner: o.owner,
    offered: () => o.active() && (o.can() || human()),
    held: driven,
    // Once the hub took this device's word for it: what is pressed before then would be refused.
    mine: () => driven() && mine() && asking() !== "human" && o.owner(),
    elsewhere: () => driven() && !mine() && !asking(),
    asking,
    take: () => void (!untrack(asking) && untrack(o.can) && untrack(o.owner) && ask("human")),
    handBack: () => void (!untrack(asking) && untrack(o.owner) && ask("agent")),
    letGo,
    input: (event) => {
      if (!drives()) return;
      // Behind what waits for the desktop to be taken again.
      const one = { n: made++, event };
      if (held) return void held.push(one);
      void tell(one);
    },
  };
}
