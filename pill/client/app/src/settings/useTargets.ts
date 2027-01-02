// The targets a run may be sent to, as the hub answers for some work: what every picker of where a run goes reads.
// In a module of its own, as the composer reads it on the first screen, where Settings' picker is not drawn.

import { createEffect, createMemo, createSignal } from "solid-js";
import type { Accessor } from "solid-js";
import { targetsOf } from "@pill/sync";
import type { PlaceTargets, Row } from "@pill/sync";
import { lineDown, link, read, useHealth } from "../sync";
import { useModel } from "../model";
import { useSharedRows } from "../thread/sharedRows";
import { str } from "../ui";
import { displayedTargets } from "./placesWords";
import { hubLacksRead, retryIn } from "./targetsRefused";

/**
 * `fresh`: a thread this page just started in `project`, on no machine yet. Until its own answer comes, what the
 * project's work was last told stands for it: a new top-level discussion reaches what its project's work reaches and
 * lives nowhere, so the hub's answer for it is the same (`hub/src/targets.rs` `read`).
 */
export type TargetScope = { project?: string | null; thread?: string | null; fresh?: boolean };

export const NONE: PlaceTargets = { groups: [], default: null, safest: null };

// The last answer for each work, as the hub gave it (never a refusal's NONE): only a `fresh` thread's picker reads it,
// so a screen that changes from the new discussion to its thread never draws "Any place" while the answer comes.
const ANSWERS_MAX = 32;
const answers = new Map<string, PlaceTargets>();
function kept(scope: string, targets: PlaceTargets): void {
  answers.delete(scope);
  answers.set(scope, targets);
  while (answers.size > ANSWERS_MAX) answers.delete(answers.keys().next().value!);
}

/**
 * `places.targets` for some work (a project, a thread, or the workspace with neither), read again whenever what it
 * is drawn from changes: a node (its state, its VM, its name), the workspace (its providers and default), the
 * project, a node coming or going. `null` until the first answer; a hub with no such read gives no targets. The line
 * down is no answer, nor is any other refusal (the hub's reads queue full, say): what was last told stays, else still
 * `null`, and it is asked again (`retryIn`; the line down, on the next line).
 */
export function useTargets(scope?: () => TargetScope | null): Accessor<PlaceTargets | null> {
  const m = useModel();
  const health = useHealth();
  const nodes = useSharedRows("node").rows;
  // What the hub's `reaching` is read from: each project's compartment and whether each compartment is sealed.
  const compartments = useSharedRows("compartment").rows;
  // Each answer is kept with the work it was read for: another's (its targets, its `reaching`) is never shown while
  // this one's comes, not even within the flush that moves to it.
  const [got, setGot] = createSignal<{ scope: string; targets: PlaceTargets } | null>(null, { ownedWrite: true });
  const scopeKey = createMemo(() => {
    const s = scope ? scope() : {};
    return s === null ? null : scopeOf(s.project ?? null, s.thread ?? null);
  });
  const key = createMemo(() => {
    const s = scope ? scope() : {};
    if (s === null) return "";
    const project = s.project ? m.projects().find((p) => p.id === s.project) : undefined;
    const up = ((health()?.places as Row[] | undefined) ?? []).filter((x) => x.kind === "node").map((x) => `${str(x.id)}:${x.up ? 1 : 0}`);
    const w = m.workspace();
    // Only what a target is made of: a heartbeat that moves a row's rev and nothing else reads nothing.
    const ws = [w?.default_target ?? null, w?.hub_state ?? null, w?.local_node ?? null, w?.sandbox_paused ?? null, ((w?.sandbox_providers as Row[] | undefined) ?? []).map((p) => [p?.id, p?.name, p?.state])];
    const ns = nodes().map((n) => {
      const r = (n.microvm ?? null) as Row | null;
      // An Agent-Managed server attached or detached reads the targets again (the hub never offers one).
      return [n.id, n.name, n.state ?? null, !!n.revoked, n.sandbox ?? null, !!n.agent_managed, n.vm ?? null, r ? [r.available, r.reason ?? null] : null];
    });
    const reach = m.places().map((p) => [p.id, p.node ?? null, p.reach ?? null]);
    const walls = [m.projects().map((p) => [p.id, p.compartment ?? null]), compartments().map((c) => [c.id, c.sealed === true])];
    return JSON.stringify([link(), s.project ?? null, s.thread ?? null, ws, ns, reach, project?.target ?? null, project?.compartment ?? null, up, walls]);
  });
  createEffect(key, (k) => {
    if (!k) return;
    const [, project, thread] = JSON.parse(k) as [number, string | null, string | null];
    const scope = scopeOf(project, thread);
    let live = true;
    let t: ReturnType<typeof setTimeout>;
    const ask = (tried: number) => {
      read<unknown>("places.targets", { ...(project ? { project } : {}), ...(thread ? { thread } : {}) })
        .then((a) => {
          const targets = targetsOf(a);
          kept(scope, targets);
          if (live) setGot({ scope, targets });
        })
        .catch((e) => {
          // The line down is no answer: still none, and the next line (`link` in the key) asks again.
          if (!live || lineDown(e)) return;
          if (hubLacksRead(e)) return void setGot((was) => (was && was.scope === scope ? was : { scope, targets: NONE }));
          const wait = retryIn(tried);
          if (wait !== null) t = setTimeout(() => ask(tried + 1), wait);
        });
    };
    // A burst of changes (a node's report and the default it moved) is read once.
    t = setTimeout(() => ask(0), 40);
    return () => {
      live = false;
      clearTimeout(t);
    };
  });
  const answer = (): PlaceTargets | null => {
    const g = got();
    const k = scopeKey();
    if (g && g.scope === k) return g.targets;
    // A thread just started here, its own answer still on its way: its last one, else its project's (`fresh`).
    const s = scope ? scope() : null;
    if (k === null || !s?.fresh) return null;
    return answers.get(k) ?? answers.get(scopeOf(s.project ?? null, null)) ?? null;
  };
  // As a screen says it (#36979): the hub's own machine named by its container reads "Pill hub", in every picker,
  // inherited choice and row read from here (Places, a project, a role, a thread's picker). Read in the same flush as
  // the answer (never a memo a flush behind it); the same answer gives back the same object.
  const shown = displayedTargets();
  return () => {
    const a = answer();
    return a && shown(a, localNodeOf(m.workspace()));
  };
}

/** The hub's own machine, as the workspace names it; null with none. */
export const localNodeOf = (w: Row | null | undefined): string | null => str(w?.local_node) || null;

/** The work an answer of `places.targets` is for, as one string. */
const scopeOf = (project: string | null, thread: string | null) => `${project ?? ""}\u0000${thread ?? ""}`;
