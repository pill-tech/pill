// What the hub says of the accounts (`accounts.list`) and of a model's capabilities, with no page: the composer and the
// pickers read each harness's auth from here, so Settings' accounts and sign-ins (`Auth.tsx`) come only when they are
// opened. Never import one from here.

import { createEffect, createMemo, createSignal } from "solid-js";
import type { Row } from "@pill/sync";
import { the } from "../sync";
import { authKey, authOf, keptAnswers } from "./harnessAuth";
import type { Auth, HubAuth, KeptAnswer } from "./harnessAuth";
import { mediaCapsTaken } from "./mediaCaps";
import { routingRead } from "./sourcesOn";

interface AccountsRead {
  accounts?: Array<Row & { model_source?: string }>;
  /** What the member chose for each harness (`routing.harnesses`). */
  routing?: unknown;
  /** How each harness runs now, as the hub decides it. */
  harness_auth?: Record<string, HubAuth>;
}
const [hubAccounts, setHubAccounts] = createSignal<{ got: AccountsRead; key: string | null } | null>(null, { ownedWrite: true });
export { hubAccounts };
let readsAsked = 0;
let readShown = 0;
let lastKey: string | null = null;
/**
 * The hub's latest answer for each set of rows it was asked for (a few kept, each with its read's number): every
 * reader of the auth (the pickers, the composer's @ list, Settings) asks with its own rows' key, one reader's read
 * never hides another's answer, and a late answer never replaces a newer one (`keptAnswers`).
 */
const [hubByKey, setHubByKey] = createSignal<ReadonlyMap<string | null, KeptAnswer<AccountsRead>>>(new Map(), { ownedWrite: true });
/**
 * Reads `accounts.list` again: catalogs, model sources and each harness's auth. A late answer never replaces a newer
 * one. `key` is what the rows were when it was asked (`authKey`), the last one asked when none is given: the harness
 * auth it gives is shown for those rows only.
 */
export function readAccounts(asked?: string | null): Promise<void> {
  // Asked with no key: a read again after a change the rows may not show, whose answer outdates every other kept.
  const again = asked === undefined;
  const key = again ? lastKey : asked;
  lastKey = key;
  const n = ++readsAsked;
  let p: ReturnType<typeof the>;
  try {
    p = the();
  } catch {
    return Promise.resolve();
  }
  return p.read<AccountsRead>("accounts.list", {})
    .then((got) => {
      if (n > readShown) (readShown = n, setHubAccounts(() => ({ got, key })));
      setHubByKey((was) => keptAnswers(was, key, got, n, again));
    })
    .catch(() => {
      // An older hub: the rows alone stand.
    });
}

/**
 * Each harness's auth, the hub's own answer while it is current for these rows, else worked out from them as the hub
 * would. Rows that change ask the hub again, the workspace's pill-router among them (`pillRouter`); `refresh` asks
 * after a change the rows don't show.
 */
export function useAuthOf(accounts: () => readonly Row[], routing: () => unknown, pillRouter: () => Row | null = () => null): { authOf: (harness: string) => Auth; refresh: () => void } {
  // One key for every reader, whatever routing it was given: several sources are in it only where they are offered.
  const read = () => routingRead(routing());
  const key = createMemo(() => authKey(accounts(), read(), pillRouter()));
  createEffect(key, (k) => {
    void readAccounts(k);
  });
  const hub = () => hubByKey().get(key())?.got ?? null;
  return {
    authOf: (harness) => {
      const h = hub();
      return authOf(harness, accounts(), h?.routing ?? read(), h?.harness_auth ?? null);
    },
    refresh: () => void readAccounts(key()),
  };
}

/** Whether the hub keeps a member's word on PDFs, audio and video (`mediaCapsTaken`), as Settings reads its record. */
const [mediaCaps, setMediaCaps] = createSignal(false, { ownedWrite: true });
export { mediaCaps };
export const readSettingsRecord = (rows: Row[] | null) => void setMediaCaps(mediaCapsTaken(rows));
