// The Add models sheet for one harness, mounted once over the rows that open it (the setup guide, the area Models): they
// only say which harness, and the source to start on where a provider was just added. What it lists is every source the
// harness runs on, or the one it was just put on while its rows are still on their way.

import { createMemo } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { plainWords } from "../shell/refusals";
import { str } from "../ui";
import { readAccounts } from "./accountsRead";
import { AddModelsModal } from "./AddModelsModal";
import type { Listed } from "./AddModelsModal";
import { useAct } from "./Form";
import { customIdProviders, harnessEntries, namedOn, providerOfSource } from "./addModels";
import { severalAuths, sourceAuths } from "./harnessAuth";
import type { Auth } from "./harnessAuth";
import { picksModels } from "./picksModels";
import { sourceKey, wayWords } from "../thread/modelHarnesses";

export interface Picking {
  harness: string;
  label: string;
  /** The source a provider was just added as (`api:<name>`): the sheet starts on it and closes by Done. */
  added?: string;
  /** Opened in the setup guide: it closes by Done too, and says how the lists stand, whichever way it was opened. */
  setup?: boolean;
}

/** How a provider's own list came the last time it was asked for; null before the first. */
export function listedOf(provider: Row | undefined): Listed | null {
  const d = (provider?.catalog as Row | undefined)?.discovery as Row | null | undefined;
  return d ? { at: Number(d.at ?? 0), ok: d.ok === true, found: Number(d.found ?? 0) } : null;
}

/** How several providers' lists stand as one: not in until each is, and come where any did. */
export function listedOfAll(providers: readonly Row[]): Listed | null {
  const all = providers.map(listedOf);
  if (all.some((l) => !l)) return null;
  return all.reduce<Listed>((sum, l) => ({ at: Math.max(sum.at, l!.at), ok: sum.ok || l!.ok, found: sum.found + l!.found }), { at: 0, ok: !all.length, found: 0 });
}

/** Asks each source for its models again; why the first that could not be asked was, or "". */
async function lookAgain(auths: readonly Auth[], act: ReturnType<typeof useAct>): Promise<string> {
  let fault = "";
  for (const a of auths) {
    const account = a.mode === "account" ? a.account : a.mode === "api" ? a.provider : null;
    // A sign-in not signed in, or a key not pasted, has nothing to ask with.
    if (a.mode !== "pill_router" && !str(account?.credential).trim()) continue;
    const ok = a.mode === "pill_router" ? await act.act("pill_router.sync", {}) : await act.act("account.discover_models", { account: str(account!.name) });
    if (!ok && !fault) fault = `${wayWords(a)}: ${act.why()}`;
  }
  void readAccounts();
  return fault;
}

export function PickModels(props: {
  picking: Picking | null;
  onClose: () => void;
  accounts: readonly Row[];
  /** How the harness runs by its one auth, where it is on no several sources. */
  authOf: (harness: string) => Auth;
  routing: Row | null;
  pillRouter: Row | null;
  models: readonly Row[];
  returnTo?: () => HTMLElement | null;
}): JSX.Element {
  const look = useAct("Couldn't look", (r) => plainWords(r, ""));
  const harness = () => props.picking?.harness ?? "";
  const added = () => props.picking?.added ?? "";
  const provider = () => props.accounts.find((a) => str(a.name) === providerOfSource(added()));
  const auths = createMemo((): Auth[] => {
    if (!props.picking) return [];
    const now = sourceAuths(harness(), props.accounts, props.routing, props.authOf(harness()));
    if (!added() || now.some((a) => sourceKey(harness(), a) === added())) return now;
    const own: Auth[] = provider() ? [{ mode: "api", provider: provider()!, name: str(provider()!.name), explicit: true }] : [];
    return severalAuths(harness(), props.accounts, props.routing) ? [...now, ...own] : own;
  });
  // The one source it is for: the one just added, or the only one there is.
  const source = () => added() || (props.picking?.setup && auths().length === 1 && auths()[0]!.mode === "api" ? (sourceKey(harness(), auths()[0]!) ?? "") : "");
  const setup = () => {
    if (!added() && !props.picking?.setup) return undefined;
    const of = source() ? auths().filter((a) => sourceKey(harness(), a) === source()) : auths();
    const providers = of.flatMap((a) => (a.mode === "api" && a.provider ? [a.provider] : []));
    return { label: props.picking!.label, source: source(), from: of.length === 1 ? wayWords(of[0]!, input()) : providerOfSource(source()), listed: source() && !providers.length ? null : listedOfAll(providers) };
  };
  // Opened from Settings: said only of API providers, whose lists the hub keeps the last answer of.
  const lists = () => {
    const providers = auths().flatMap((a) => (a.mode === "api" && a.provider ? [a.provider] : []));
    return props.picking && providers.length ? { label: props.picking.label, listed: listedOfAll(providers) } : undefined;
  };
  const input = () => ({ harness: harness(), auths: auths(), models: props.models, accounts: props.accounts, pillRouter: props.pillRouter, routing: props.routing });
  const entries = createMemo(() => (props.picking ? harnessEntries(input()) : []));
  return (
    <AddModelsModal
      open={!!props.picking}
      onClose={props.onClose}
      entries={entries()}
      harness={harness()}
      by={auths().length < 2 && (!!added() || picksModels()) ? "ability" : "source"}
      custom={customIdProviders(auths())}
      named={picksModels() ? namedOn(input()) : undefined}
      setup={setup()}
      lists={lists()}
      onRefresh={() => lookAgain(source() ? auths().filter((a) => sourceKey(harness(), a) === source()) : auths(), look)}
      returnTo={props.returnTo}
    />
  );
}
