// What every model picker reads, kept once for all of them: the accounts, the harnesses (with their pictures), how
// each harness runs now and the threads running. Settings draws a dozen pickers at once (the default model, the
// Assistant's, each job's and each role's); each used to watch every account and harness row, ask the hub for
// `accounts.list` and work out each harness's sign-in on its own. Now the first picker drawn starts one watch, the
// rest share it, and the last one gone stops it.
//
// The catalogue too (`baseRows`): every model under every harness that runs it, faced and in the kit picker's shape,
// worked out once per change of the models, the accounts or the harnesses, for every picker on the screen, with its
// lookups (`index`). A picker that offers every model (most do) shows these very rows; one that offers fewer (a reach,
// Dictation's `only`) filters them by model and never works a row out again. Shut, a picker's chip reads its own row
// through the lookups: a map read.

import { createMemo, createRoot, createSignal, onCleanup, runWithOwner } from "solid-js";
import type { Accessor } from "solid-js";
import type { Row } from "@pill/sync";
import type { Model } from "../model";
import { useRows } from "../sync";
import { useAuthOf } from "../settings/Auth";
import type { Auth } from "../settings/harnessAuth";
import { routingRead } from "../settings/sourcesOn";
import { useMemberFavs } from "../kit/ModelPicker";
import type { Favs } from "../kit/ModelPicker";
import type { PickRow as KitRow, RowIndex } from "../kit/modelPick";
import { makeCatalogue } from "./pickRows";

const str = (v: unknown) => (typeof v === "string" ? v : "");

export interface PickerData {
  accounts: Accessor<Row[]>;
  /** The harnesses added (not those only on offer), by name. */
  added: Accessor<string[]>;
  /** A harness's own picture (`harness.set_icon`), where it has one. */
  iconOf: (harness: string | null | undefined) => string | null;
  /** How a harness runs now, worked out once per change of the accounts, not once per row. */
  authOf: (harness: string) => Auth;
  /** The workspace's pill-router (`workspace.pill_router`), null where none is connected. */
  pillRouter: () => Row | null;
  /** The threads running now: watched only once a picker that places work has asked (`placing`). */
  running: Accessor<Row[]>;
  /** A picker that shows places: the running threads are watched from now on. */
  placing: () => void;
  /** Every model under every harness that runs it, in the kit picker's shape: worked out once for every picker. */
  baseRows: Accessor<readonly KitRow[]>;
  /** The lookups over `baseRows`, made with them. */
  index: Accessor<RowIndex>;
  /** How many times `baseRows` has been worked out: for the tests and the bench. */
  builds: () => number;
  /** The member's stars, one watch for every picker on the screen. */
  favs: Favs;
}

interface Kept {
  data: PickerData;
  users: number;
  dispose: () => void;
}

const shared = new WeakMap<Model, Kept>();

function make(m: Model): PickerData {
  const accounts = useRows("account", () => ({ kind: "account" }));
  const harnesses = useRows("harness", () => ({ kind: "harness", order: [{ field: "name" }] }));
  const added = createMemo(() => harnesses().filter((h) => h.state !== "available").map((h) => str(h.name)));
  const icons = createMemo(() => new Map(harnesses().map((h) => [str(h.name), str(h.icon) || null] as const)));
  // By what the catalogue reads of it (on or off, where it answers, and the models it routes): the workspace row changes for many
  // reasons (a default model picked; pill-router's sync every few minutes writes a new `status.checked_at`), and the
  // catalogue is worked out again only when one of those two does.
  const routedBy = (r: Row | null) => (r ? JSON.stringify([r.enabled ?? null, r.url ?? null, r.models ?? null]) : "");
  const pillRouter = createMemo(() => (m.workspace()?.pill_router as Row | undefined) ?? null, { equals: (a, b) => a === b || routedBy(a) === routedBy(b) });
  const { authOf: auth } = useAuthOf(accounts, () => m.workspace()?.routing ?? null, pillRouter);
  const auths = createMemo(() => new Map(added().map((h) => [h, auth(h)] as const)));
  const [placed, setPlaced] = createSignal(false, { ownedWrite: true });
  const running = useRows("thread", () => (placed() ? { kind: "thread", where: { state: "running" } } : null));
  const authOf = (harness: string) => auths().get(harness) ?? auth(harness);
  // Each harness's own choice of models (`routing.harness_models`) and its several sources (`harness_sources`): the
  // catalogue is worked out again only when one of those changes, not on every other change of the workspace's routing.
  const harnessModelsOf = (r: unknown) => JSON.stringify([(r as Row | null | undefined)?.harness_models ?? null, (r as Row | null | undefined)?.harness_sources ?? null]);
  const routing = createMemo(() => routingRead(m.workspace()?.routing) as unknown, { equals: (a, b) => a === b || harnessModelsOf(a) === harnessModelsOf(b) });
  // The catalogue, once for every picker (`pickRows.ts`).
  const cat = makeCatalogue({ models: m.models, added, accounts, authOf, pillRouter, routing });
  return {
    accounts,
    added,
    iconOf: (harness) => (harness ? (icons().get(harness) ?? null) : null),
    authOf,
    pillRouter,
    running,
    placing: () => setPlaced(true),
    baseRows: cat.rows,
    index: cat.index,
    builds: cat.builds,
    favs: useMemberFavs(),
  };
}

/** The pickers' shared reads for this model, kept while any picker is drawn. */
export function usePickerData(m: Model): PickerData {
  let kept = shared.get(m);
  if (!kept) {
    // Detached: a root made inside a component is that component's by default, and would go when the first picker
    // does while the others still read it. This one goes when the last picker does.
    const made = runWithOwner(null, () => createRoot((dispose) => ({ data: make(m), dispose })))!;
    kept = { ...made, users: 0 };
    shared.set(m, kept);
  }
  const k = kept;
  k.users++;
  onCleanup(() => {
    k.users--;
    // A screen that swaps one picker for another (a tab changed) keeps the watch: it stops only if none comes back.
    setTimeout(() => {
      if (k.users > 0 || shared.get(m) !== k) return;
      shared.delete(m);
      k.dispose();
    }, 0);
  });
  return k.data;
}
