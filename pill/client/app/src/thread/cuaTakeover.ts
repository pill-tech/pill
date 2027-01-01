// Who drives the desktop a thread holds, and this device's part in it: Take over and Hand back, for every form of computer
// use's preview (`CuaPreview.tsx`) and for the line that stands in its place while it is hidden (`Thread.tsx`).
//
// The machine's row alone says who drives (`computer_use.lease.controller`), so what is said is true on every device. What
// is done here reaches the machine only once this device took it over too (`mine`): a person who took it over elsewhere
// never makes every open view a second pair of hands. Built as a cloud sandbox's take over is (`LiveSessionPreview.tsx`).
//
// Handed back as this device lets go of it: the enlarged view closed, another thread shown, the pane out of sight or gone.
// Never by itself on the computer that is driven (`here`): there the person goes on in the machine's own windows, and the
// agent waits until they say so.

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
/** How often the computer that is driven says its person is still there: the machine hands back one nobody drove for 5 minutes. */
export const BEAT_MS = 60_000;

export interface CuaTakeoverOptions {
  thread: Accessor<string>;
  /** The driven machine, where it is not the thread's own. */
  node: Accessor<string | null>;
  /** The hub, the machine and this member can: the desktop may be taken over now. */
  can: Accessor<boolean>;
  /** This member is the owner: anyone else is told who drives, and can change nothing. */
  owner: Accessor<boolean>;
  /** The thread holds the desktop. */
  active: Accessor<boolean>;
  /** The machine's row says a person drives it. */
  human: Accessor<boolean>;
  /** This device is the machine. */
  here: Accessor<boolean>;
}

export interface CuaTakeover {
  /** This member may take it over and hand it back: the owner alone. */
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

/** The status where a person drives: here, on another of the owner's devices, or, to anyone else, taken over. */
export const controlSaid = (c: Pick<CuaTakeover, "held" | "mine" | "owner">): string => (c.held() ? t(c.mine() ? "thread.live.inControl" : c.owner() ? "thread.cua.takenElsewhere" : "thread.cua.takenOver") : "");

export function createCuaTakeover(o: CuaTakeoverOptions): CuaTakeover {
  const [asked, setAsked] = createSignal<{ to: "human" | "agent" } | null>(null, { ownedWrite: true });
  const [mine, setMine] = createSignal(false, { ownedWrite: true });
  let waits: ReturnType<typeof setTimeout> | undefined;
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
  // On the computer that is driven the person works in its own windows, which nothing here hears.
  createEffect(
    () => mine() && human() && o.here(),
    (local) => {
      if (!local) return;
      const beat = setInterval(() => {
        // Asleep meanwhile: the machine gave it back, and it is not taken again unasked.
        if (Date.now() - there > 3 * BEAT_MS) return void setMine(false);
        if (untrack(() => status()?.line) === "open") void send("human", untrack(o.thread), untrack(o.node));
      }, BEAT_MS);
      return () => clearInterval(beat);
    },
  );

  const asking = () => asked()?.to ?? null;
  const held = () => human() && asking() !== "agent";
  return {
    owner: o.owner,
    offered: () => o.active() && (o.can() || human()),
    held,
    // Once the hub took this device's word for it: what is pressed before then would be refused.
    mine: () => held() && mine() && asking() !== "human",
    elsewhere: () => held() && !mine() && !asking(),
    asking,
    take: () => void (!untrack(asking) && untrack(o.can) && untrack(o.owner) && ask("human")),
    handBack: () => void (!untrack(asking) && untrack(o.owner) && ask("agent")),
    letGo,
    input: (event) => {
      if (!untrack(held) || !untrack(mine) || untrack(asking)) return;
      sendCuaInput(untrack(o.thread), event, untrack(o.node)).catch(() => undefined);
    },
  };
}
