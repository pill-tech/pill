// The setup guide's API providers: one added for a harness is put on it here, not by the form that added it, so leaving
// that screen loses nothing; then its models are picked, in the one sheet the guide draws over its rows. What a harness
// has on, and whether that is enough to call it ready, is worked out here too.

import { createEffect, createMemo, createSignal } from "solid-js";
import type { Accessor } from "solid-js";
import type { Row } from "@pill/sync";
import { useRows } from "../sync";
import { squash } from "../home/installedHarnesses";
import { str } from "../ui";
import { harnessEntries } from "../settings/addModels";
import type { Added } from "../settings/addProvider";
import { connectProvider } from "../settings/connectProvider";
import { harnessId, runnable, severalAuths, waysKey } from "../settings/harnessAuth";
import type { Auth, HarnessSources } from "../settings/harnessAuth";
import type { Picking } from "../settings/PickModels";
import { picksModels } from "../settings/picksModels";

export interface ApiSetup {
  models: Accessor<Row[]>;
  routing: () => Row | null;
  /** The sheet open over the rows: for which harness. */
  picking: Accessor<(Picking & { row: string }) | null>;
  pick: (to: Picking | null) => void;
  /** The harness whose Add provider form is open, by its row in the guide; "" for none. */
  adding: Accessor<string>;
  setAdding: (row: string) => void;
  /** Whether a harness's row waits on a form, a provider being connected or the sheet: it never folds under one. */
  holds: (row: string) => boolean;
  /** A provider added for a harness: it is put on it, then its models are picked. */
  added: (to: { row: string; harness: string; label: string }, added: Added) => Promise<void>;
  /** The provider a harness did not switch to, by its name; "" for none. */
  missed: (row: string) => string;
  retry: () => void;
  connecting: Accessor<boolean>;
  /** How many models a harness has on, on one of the ways it runs. */
  on: (harness: string, auth: Auth) => number;
  /** Whether a harness can run: on an API provider, only with a model on, where models are picked here. */
  runs: (harness: string) => boolean;
}

type To = { row: string; harness: string; label: string };

export function useApiSetup(of: { accounts: Accessor<Row[]>; routing: () => Row | null; authOf: (harness: string) => Auth; pillRouter: () => Row | null; sourcesOf: (harness: string) => HarnessSources | undefined }): ApiSetup {
  const models = useRows("model", () => ({ kind: "model", order: [{ field: "name" }] }));
  const [picking, setPicking] = createSignal<(Picking & { row: string }) | null>(null, { ownedWrite: true });
  const [adding, setAdding] = createSignal("", { ownedWrite: true });
  const [moving, setMoving] = createSignal<To | null>(null, { ownedWrite: true });
  const [missed, setMissed] = createSignal<{ to: To; added: Added; was: string } | null>(null, { ownedWrite: true });
  const waysOf = (harness: string) => waysKey(of.authOf(harness), of.sourcesOf(harness));
  // Put on that provider by hand, or on anything else: that it didn't switch is no longer so, or no longer wanted.
  createEffect(
    () => !!missed() && waysOf(missed()!.to.harness) !== missed()!.was,
    (moved) => void (moved && setMissed(null)),
  );
  const same = (a: string | undefined, b: string) => !!a && squash(a) === squash(b);
  const added = async (to: To, one: Added): Promise<void> => {
    // Held from here to the sheet's close: ready meanwhile, its row stays open under them.
    setMoving(to);
    setMissed(null);
    setAdding("");
    const ok = await connectProvider(to.harness, one.provider, of.sourcesOf(to.harness));
    if (!ok) setMissed({ to, added: one, was: waysOf(to.harness) });
    else if (picksModels() && !one.named) setPicking({ row: to.row, harness: to.harness, label: to.label, added: `api:${one.provider}` });
    setMoving(null);
  };
  // Counted once a change: every row and the foot ask for it.
  const counts = createMemo(() => {
    const kept = new Map<string, number>();
    const base = { models: models(), accounts: of.accounts(), pillRouter: of.pillRouter(), routing: of.routing() };
    return (harness: string, auth: Auth): number => {
      const key = `${harnessId(harness)}|${auth.mode}|${auth.mode === "api" ? auth.name : ""}`;
      if (!kept.has(key)) kept.set(key, harnessEntries({ harness, auths: [auth], ...base }).filter((e) => e.on).length);
      return kept.get(key)!;
    };
  });
  const on = (harness: string, auth: Auth) => counts()(harness, auth);
  return {
    models,
    routing: of.routing,
    picking,
    pick: (to) => void setPicking(to && { ...to, row: to.harness }),
    adding,
    setAdding: (row) => void setAdding(row),
    holds: (row) => same(adding(), row) || same(moving()?.row, row) || same(picking()?.row, row),
    added,
    missed: (row) => (same(missed()?.to.row, row) ? missed()!.added.provider : ""),
    retry: () => {
      const m = missed();
      if (m && !moving()) void added(m.to, m.added);
    },
    connecting: () => !!moving(),
    on,
    runs: (harness) => (severalAuths(harness, of.accounts(), of.routing()) ?? [of.authOf(harness)]).some((a) => runnable(a, of.pillRouter()) && (a.mode !== "api" || !picksModels() || on(harness, a) > 0)),
  };
}

/** What a harness on API providers says under its name, a word each: what it runs on, and the models it has on there. */
export function apiSays(harness: string, ways: readonly Auth[], api: Pick<ApiSetup, "on">, nameOf: (provider: Row) => string): { words: string[]; none: boolean; looking: boolean } {
  const n = ways.reduce((sum, a) => sum + api.on(harness, a), 0);
  const one = ways.length === 1 && ways[0]!.mode === "api" ? ways[0]!.provider : null;
  const looking = n === 0 && ways.some((a) => a.mode === "api" && !!a.provider && !((a.provider.catalog as Row | undefined)?.discovery));
  return { words: [one ? nameOf(one) : `${ways.length} sources`, looking ? "Looking for models" : n === 1 ? "1 model" : `${n} models`].filter((w) => !!str(w)), none: n === 0, looking };
}
