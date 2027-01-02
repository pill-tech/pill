// Integrations in a thread (INTEGRATIONS_UNIFIED_SPEC 8.1; preview int-5-thread.js): the card an agent's suggestion
// becomes. An agent names one or more integrations that are not connected, and why; the thread shows one card where
// it asked. Each "Connect" opens that integration's own sign-in sheet over the thread (`openSetup`), for the thread's
// project. The thread is not held: the member can answer, type on, or leave the card alone.
//
//   open        the question, the agent's reason, a button for each integration (the first the primary), "Not now"
//   connected   one line: the names and "Connected". Open, a row to each connection's page in Settings, and a plain
//               button for each integration not connected yet
//   dismissed   one line: the question and "Not now". Open, each integration is still offered, none primary
//
// The card is a record (ruling 13): it says what was connected from it, never how that connection is doing now. It has
// no connecting state of its own: the sheet is over it until the sign-in ends, and a sheet closed before it connected
// leaves the card as it was, with the focus back on the button that opened it. Read from the suggestion's tool call
// (what it was given and returned) or from an entry the hub wrote; what the member did on it (Not now, a connection
// made, whether it is folded) is kept on this device by the card's key, with nothing secret in it. "Not now" is also
// kept on the thread (`suggestions_dismissed`), silently: no message in the member's name and no turn of the agent's. So
// the card is put away on every device, and the hub offers that integration in the thread no more.

import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { hasFeature } from "../../features";
import type { Row } from "@pill/sync";
import { Btn } from "../../kit";
import { Ic } from "../../ui";
import { hashOf, phone, settingsAt } from "../../route";
import { the, useRow } from "../../sync";
import { useModel } from "../../model";
import type { Block } from "../../thread/blocks";
import { connectionOf, declineSuggestion, integrationRows, profilesOf, useCatalog, useMachines } from "./api";
import { AUTH_STATE_WORD, accessOf, connectedAs, eligible, entryOf, health, levelWord, policyFor, profilesNow, readyHealth, said } from "./catalog";
import { openIntegrations, openSetup } from "./launch";
import { IntegrationIcon } from "./parts";
import type { Entry, Place, ProfileRow } from "./types";
import "../../design/integrations.css";
import "../../i18n/catalogs/en/settingsInline";
import { t } from "../../i18n/t";
import { nameGap } from "../../i18n/join";
import { nameComma } from "../commas";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));
const obj = (v: unknown): Record<string, unknown> => (v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : {});
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : v === null || v === undefined || v === "" ? [] : [v]);

/**
 * The card's integrations, in three: `on`, connected and ready (signed in and checked) or connected from this card;
 * `pending`, connected but not ready yet (Unchecked, Signed out, Not installed: said in its own word, never "Connected",
 * a row to its page where Test connection or its sign-in is); `off`, not connected, each offered.
 */
export function splitCard<T extends { id: string }>(all: readonly T[], connected: ReadonlySet<string>, madeHere: ReadonlySet<string>, ready: (x: T) => boolean): { on: T[]; pending: T[]; off: T[] } {
  const on = all.filter((x) => connected.has(x.id) && (madeHere.has(x.id) || ready(x)));
  const pending = all.filter((x) => connected.has(x.id) && !on.includes(x));
  return { on, pending, off: all.filter((x) => !connected.has(x.id)) };
}

/** What the card says: the integrations it offers, those already connected, the agent's reason, and its state. */
export interface Suggestion {
  integrations: string[];
  connected: string[];
  reason: string;
  state: "open" | "dismissed";
}

/** A catalog id, written as itself or as `{ id }` (a suggestion's own shape). */
const idOf = (v: unknown): string => (typeof v === "string" ? v : str(obj(v).id ?? obj(v).integration ?? obj(v).catalog_id)).trim();
const ids = (v: unknown): string[] => [...new Set(arr(v).map(idOf).filter(Boolean))];

/** An id as the catalog has it: a built-in named by either of its ids, in any case (the hub's `id_as_kept`). */
const asKept = (id: string): string => id.trim().toLowerCase().replace(/^dev\.pill\./, "");

/**
 * A tool's answer as the node kept it: JSON, or words with JSON inside. One its harness cut short (its start alone is
 * kept: OpenCode, 4 KB) is no JSON: of it, only the integrations never to offer are told, those the hub could not read
 * and those the member said Not now to, then whether its best fit is one it could not read, which the hub says before all
 * else (`not_offered_first`). A cut answer that does not begin with them had none.
 */
export function answerOf(output: unknown): Record<string, unknown> {
  if (output && typeof output === "object") return obj(output);
  const text = str(output).trim();
  if (!text) return {};
  for (const at of [text, text.slice(text.indexOf("{"), text.lastIndexOf("}") + 1)]) {
    try {
      const o = JSON.parse(at) as unknown;
      if (o && typeof o === "object") return obj(o);
    } catch {
      // Not this one.
    }
  }
  const begins = /^\{\s*(?:"unreadable"\s*:\s*(\[[^\]]*\]))?\s*,?\s*(?:"dismissed"\s*:\s*(\[[^\]]*\]))?\s*,?\s*(?:"best_unreadable"\s*:\s*(true)\b)?/.exec(text.slice(text.indexOf("{")));
  try {
    const [unreadable, dismissed] = [begins?.[1], begins?.[2]].map((list) => (list ? (JSON.parse(list) as unknown) : null));
    return { ...(unreadable ? { unreadable } : {}), ...(dismissed ? { dismissed } : {}), ...(begins?.[3] ? { best_unreadable: true } : {}) };
  } catch {
    return {};
  }
}

/**
 * Reads a suggestion: from the entry the hub wrote (`integrations` or `integration`, `reason`, `state`, `connected`),
 * else from the tool call (`integration_suggest`): its `task` (or `reason`) is the agent's own words, and the card offers
 * the integrations it named, else the best fit of what it returned (`suggestions`, each with `connected`, best first),
 * where that one is not connected. One the hub could not read from its record (`unreadable`) may be connected already, and
 * one in `dismissed` the member said Not now to in this thread: neither is ever offered. One not read is not listed
 * either, so `best_unreadable` says the best fit was such a one: no weaker one is offered in its place. Null where there
 * is nothing to offer. The hub writes an entry by the same rule (`suggestion_entry`, `suggest.rs`): the two must agree in
 * every case.
 */
export function readSuggestion(entry: Row | null | undefined, detail: Row | null | undefined): Suggestion | null {
  if (entry) {
    const integrations = ids(entry.integrations ?? entry.integration);
    if (!integrations.length) return null;
    return {
      integrations,
      connected: ids(entry.connected).filter((id) => integrations.includes(id)),
      reason: str(entry.reason ?? entry.summary ?? entry.task).trim(),
      state: str(entry.state) === "dismissed" ? "dismissed" : "open",
    };
  }
  if (!detail) return null;
  const input = obj(detail.input);
  const out = answerOf(detail.output);
  const listed = arr(out.suggestions ?? out.integrations).map(obj);
  const leftOut = new Set([...ids(out.unreadable), ...ids(out.dismissed)].map(asKept));
  const offers = (id: string): boolean => !!id && !leftOut.has(asKept(id));
  const asked = ids(input.integrations ?? input.integration);
  // The hub ranks what may do the job, best first. Unless the agent named its own (alternatives it means: "Sentry or
  // Better Stack"), the card offers the best one alone: a ranked list is the catalog's guess, not the agent's ask. Where
  // that one is connected the task has what it needs, and a weaker one further down is never offered in its place.
  // Nor where the best could not be read: the first listed is then a weaker one.
  const best = out.best_unreadable !== true && listed[0] && listed[0].connected !== true ? idOf(listed[0]) : "";
  // Only ones left out: no card, never another in their place.
  const integrations = (asked.length ? asked : [best]).filter(offers);
  if (!integrations.length) return null;
  const already = listed.filter((s) => s.connected === true).map(idOf);
  return {
    integrations,
    connected: already.filter((id) => integrations.includes(id)),
    reason: str(input.reason ?? input.task ?? input.summary).trim(),
    state: "open",
  };
}

/** Whether a thread keeps a Not now for every one of `integrations` (its row's `suggestions_dismissed`). */
export function declinedIn(thread: Row | null | undefined, integrations: readonly string[]): boolean {
  const said = new Set(ids(thread?.suggestions_dismissed).map(asKept));
  return integrations.every((id) => said.has(asKept(id)));
}

/** "Sentry", "Sentry or Better Stack", "Sentry, Better Stack or Datadog". Never a mid-dot. */
export function either(names: readonly string[]): string {
  return names.length < 2 ? (names[0] ?? "") : t("settingsInline.threadSuggestCard.or", { names: names.slice(0, -1).join(nameComma()), names2: names.at(-1)! });
}

/** What a button does with an entry: sign in to it, or set up one with nothing to sign in to. */
export const verb = (e: Pick<Entry, "auth">): string => (e.auth === "none" ? t("settingsInline.setupSheet.setUp") : t("settingsInline.pillRouter.connect"));

/** The card's question: "Connect Sentry or Better Stack?", or "Set up …?" where none has an account. */
export const askOf = (all: ReadonlyArray<Pick<Entry, "auth" | "name">>): string => t(all.every((x) => x.auth === "none") ? "settingsInline.threadSuggestCard.connect.yes" : "settingsInline.threadSuggestCard.connect.no", { either: either(all.map((x) => x.name)) });

/** What the card is, said once: under its title on a phone, and at the start of its body on a desktop. */
export const WORD = () => t("settingsInline.threadSuggestCard.suggestedIntegration");

/** The card's first line: "Suggested integration, for Atlas"; on a phone (the word is its second line) "For Atlas". */
export function metaOf(project: string, onPhone: boolean): string {
  if (onPhone) return project ? t("settingsInline.threadSuggestCard.for", { project }) : "";
  return project ? t("settingsInline.threadSuggestCard.for2", { word: WORD(), project }) : WORD();
}

/** Where a thread runs: the machine it is on, or a sandbox (an Isolated VM, a cloud sandbox), as its row says. */
export function runsWhere(thread: Row | null | undefined, node: Row | null | undefined): { node: string; sandbox: boolean } {
  const target = str(thread?.target);
  if (node && str(node.sandbox)) return { node: "", sandbox: true };
  if (target.startsWith("sandbox:") || target.startsWith("vm:")) return { node: "", sandbox: true };
  if (node) return { node: str(node.id), sandbox: false };
  if (target.startsWith("node:")) return { node: target.slice(5), sandbox: false };
  return { node: "", sandbox: false };
}

// ------------------------------------------------------------------ what the member did, kept on this device

/** What the member did on one card: Not now, the connections made from it (ids only), and whether it is folded. */
export interface Kept {
  state?: "dismissed";
  /** `via`: the integration the profile is a row of, where it is not the card's own (Dia, made from Your Browser). */
  made?: Array<{ id: string; profile?: string; via?: string }>;
  open?: boolean;
}

/** The key a card's own record is kept under: its thread and its block. Nothing secret is in it or under it. */
export const keptKey = (thread: string, card: string): string => `pill.int-suggest.${thread}.${card}`;

function readKept(key: string): Kept {
  try {
    const o = obj(JSON.parse(globalThis.localStorage?.getItem(key) ?? "{}"));
    return {
      state: o.state === "dismissed" ? "dismissed" : undefined,
      made: arr(o.made)
        .map(obj)
        .filter((m) => str(m.id))
        .map((m) => ({ id: str(m.id), ...(str(m.profile) ? { profile: str(m.profile) } : {}), ...(str(m.via) ? { via: str(m.via) } : {}) })),
      open: typeof o.open === "boolean" ? o.open : undefined,
    };
  } catch {
    return {};
  }
}

function writeKept(key: string, k: Kept): void {
  try {
    globalThis.localStorage?.setItem(key, JSON.stringify(k));
  } catch {
    // Kept for this visit only.
  }
}

// ------------------------------------------------------------------ the card

/** The profile a row names: the one made from the card, else one the thread's place can use, else the first. */
function profileFor(profiles: readonly ProfileRow[], made: string | undefined, usable: readonly ProfileRow[]): ProfileRow | undefined {
  return profiles.find((p) => p.id === made) ?? usable[0] ?? profiles[0];
}

export function ThreadSuggestCard(props: { block: Extract<Block, { kind: "integration_suggest" }>; thread: string; row: Row | null | undefined }): JSX.Element {
  const m = useModel();
  const catalog = useCatalog();
  const rows = integrationRows();
  const machines = useMachines();
  const node = useRow("node", () => str(props.row?.node) || null);

  // What the call was given and returned, read once it has returned (an entry the hub wrote carries it all).
  const [detail, setDetail] = createSignal<Row | null | undefined>(undefined, { ownedWrite: true });
  createEffect(
    () => (props.block.entry || props.block.seq === null || props.block.state === "running" ? "" : `${props.block.seq}\u0001${props.block.state}`),
    (asked) => {
      if (!asked || props.block.seq === null) return;
      let live = true;
      the()
        .detail(props.thread, props.block.seq)
        .then(
          (d) => live && setDetail(() => d ?? null),
          () => live && setDetail(null),
        );
      return () => void (live = false);
    },
  );
  const said1 = createMemo(() => readSuggestion(props.block.entry, detail()));
  const all = createMemo((): Entry[] => {
    const s = said1();
    if (!s) return [];
    const cat = catalog();
    return s.integrations.map((id) => entryOf(cat, id)).filter((x): x is Entry => !!x);
  });

  // The thread's place: its project, or Personal & Home.
  const projectId = () => str(props.row?.project);
  const projectName = () => (projectId() ? str(m.projects().find((p) => str(p.id) === projectId())?.name) || t("settingsInline.folderAccess.project") : "");
  const place = (): Place => (projectId() ? { kind: "project", project: projectId() } : { kind: "home" });

  // What the member did here, kept by the card's key.
  const key = () => keptKey(props.thread, props.block.key);
  const [kept, setKept] = createSignal<Kept>(readKept(key()), { ownedWrite: true });
  const keep = (k: Kept) => {
    setKept(() => k);
    writeKept(key(), k);
  };

  // Connected when the card was first drawn: it counts as connected from then on, whatever happens to it later.
  let snap: string[] | null = null;
  const atDraw = createMemo((): string[] => {
    if (snap) return snap;
    if (!rows.loaded() || !all().length) return [];
    return (snap = all()
      .filter((x) => connectionOf(rows.connections(), x.id))
      .map((x) => x.id));
  });
  const connected = createMemo(() => new Set([...(said1()?.connected ?? []), ...atDraw(), ...(kept().made ?? []).map((x) => x.id)]));
  /** Its connection's state now (`health`), as Settings says it: ready only when a profile is signed in and checked. */
  const stateOf = (x: Entry) => {
    const k = connectionOf(rows.connections(), x.id);
    return k ? health(x, k, profilesNow(x, k, profilesOf(rows.profiles(), x.id), machines()), machines(), Date.now(), undefined, hasFeature("vault_lease"), machines.loaded()) : undefined;
  };
  // A connection whose profiles are all Unchecked (or signed out, or not installed) is never said Connected: it is listed
  // with its own word (Review: itm_01MACQPEW11Z32P18T5JZ460FE, itm_01MAC5AX2KN3E9VK3SH8X41BVQ). Before the rows come, the
  // hub's and the card's own word stand.
  const split = createMemo(() =>
    splitCard(all(), connected(), new Set((kept().made ?? []).map((x) => x.id)), (x) => {
      if (!rows.loaded()) return true;
      const h = stateOf(x);
      return !!h && readyHealth(h) && !h.fault;
    }),
  );
  const on = () => split().on;
  const pending = () => split().pending;
  const off = () => split().off;
  /** Not now, as the thread keeps it: said to every one still offered, on this device or another. */
  const declined = () => off().length > 0 && declinedIn(props.row, off().map((x) => x.id));
  // `pending`: everything it offers is connected and none is ready. Nothing is left to connect, so it never asks to: it is
  // named, and what holds it is said on its row (folded: at the head's end).
  const state = createMemo((): "open" | "pending" | "connected" | "dismissed" =>
    on().length ? "connected" : pending().length && !off().length ? "pending" : kept().state === "dismissed" || said1()?.state === "dismissed" || declined() ? "dismissed" : "open",
  );
  const title = () => (state() === "connected" ? said(on().map((x) => x.name), "integrations") : state() === "pending" ? said(pending().map((x) => x.name), "integrations") : askOf(off().length ? off() : all()));
  /** The head's own word. Open, a card that waits says it on its row alone; folded, one integration's word stands here. */
  const word = () => (state() === "connected" ? t("settingsInline.devices.connected") : state() === "dismissed" ? t("settingsInline.threadSuggestCard.notNow") : state() === "pending" && !open() && pending().length === 1 ? waiting(pending()[0]!).word : "");
  const open = () => kept().open ?? (state() === "open" || state() === "pending");

  let head: HTMLElement | undefined;
  const toHead = () => requestAnimationFrame(() => head?.focus({ preventScroll: true }));

  // Where the sheet's connection is kept: the thread's machine where it can keep it; from anywhere else (another
  // machine that cannot, a sandbox) the sheet offers "Other machines and sandboxes" (Ruling 36).
  const where = (x: Entry) => {
    const at = runsWhere(props.row, node());
    const fits = !!at.node && !!eligible(x, machines()).find((n) => n.id === at.node && n.ok);
    return { remote: at.sandbox || (!!at.node && !fits), node: fits ? at.node : undefined };
  };
  const connect = (x: Entry, from: HTMLElement | null) => {
    const w = where(x);
    openSetup({
      integration: x.id,
      project: projectId() || undefined,
      thread: props.thread,
      remote: w.remote,
      node: w.node,
      onDone: (made) => {
        const was = kept();
        // Your Browser's sheet may connect Dia: its profile is Dia's, kept with the integration it is a row of (M5).
        const via = made.integration && made.integration !== x.id ? made.integration : "";
        keep({ ...was, made: [...(was.made ?? []).filter((y) => y.id !== x.id), { id: x.id, ...(made.profile ? { profile: made.profile } : {}), ...(via ? { via } : {}) }], open: false });
        toHead();
      },
      onCancel: () => from?.focus({ preventScroll: true }),
    });
  };
  const later = () => {
    keep({ ...kept(), state: "dismissed", open: false });
    toHead();
    void declineSuggestion(props.thread, off().map((x) => x.id));
  };

  /** A connection made from the card, as a row to its page in Settings: the account it signed in as, and its level. */
  const made = (x: Entry) => {
    const mine = kept().made?.find((y) => y.id === x.id);
    // Dia connected from Your Browser's sheet: its own profile, on its own address (which goes back to Your Browser).
    const id = mine?.via || x.id;
    // Its machine by the name it has now, as its page in Settings says it.
    const of = entryOf(catalog(), id) ?? x;
    const profiles = profilesNow(of, connectionOf(rows.connections(), id), profilesOf(rows.profiles(), id), machines());
    const usable = accessOf(policyFor(rows.policies(), place(), id), profiles).map((a) => a.p);
    const p = profileFor(profiles, mine?.profile, usable);
    const name = connectedAs(x.name, of, p) || t("settingsInline.sandboxes.connected", { name: x.name });
    const path = p ? [id, p.slug || p.id] : [x.id];
    return { key: x.id, name, level: levelWord(p?.capability_tier), href: hashOf(settingsAt("integrations", ...path)), go: () => openIntegrations(...path) };
  };

  /** A connection not ready yet, as a row to its page: its name and its state's own word ("Unchecked"). */
  const waiting = (x: Entry) => {
    const h = stateOf(x);
    const path = [x.id];
    return { key: x.id, name: x.name, word: h?.status || h?.word || AUTH_STATE_WORD.unchecked, fault: !!h?.fault, href: hashOf(settingsAt("integrations", ...path)), go: () => openIntegrations(...path) };
  };

  return (
    <Show when={all().length > 0}>
      <details
        class="ue-card u-on-panel um-int-card"
        data-kind="integration_suggest"
        data-state={state()}
        data-key={props.block.key}
        open={open()}
        onToggle={(e) => {
          const now = (e.currentTarget as HTMLDetailsElement).open;
          if (now !== open()) keep({ ...kept(), open: now });
        }}
      >
        <summary class="ue-card-h" ref={(el: HTMLElement) => (head = el)}>
          <Ic i="i-plug" class="ic s ue-card-i" />
          <span class="ue-card-t">
            <span class="u-sr">{WORD()}: </span>
            {title()}
          </span>
          <span class="ue-card-2">
            <span class="ue-card-k">{WORD()}</span>
          </span>
          <Show when={word()}>
            <span class="ue-card-s">{word()}</span>
          </Show>
          <Ic i="i-chev" class="ic s ue-chev" />
        </summary>
        <div class="ue-card-b">
          <Show when={metaOf(projectName(), phone())}>{(meta) => <p class="ue-card-meta">{meta()}</p>}</Show>
          <Show when={said1()?.reason}>
            {(r) => (
              <div class="ue-qa-t">
                <p>{r()}</p>
              </div>
            )}
          </Show>
          <Show when={pending().length > 0}>
            <ul class="ue-kids um-int-made" data-k="pending">
              <For each={pending().map(waiting)} keyed={(r) => r.key}>
                {(r) => (
                  <li>
                    <a
                      class="ue-kid"
                      href={r().href}
                      onClick={(e) => {
                        e.preventDefault();
                        r().go();
                      }}
                    >
                      <IntegrationIcon id={r().key} size={26} />
                      <span class="ue-kid-n">{r().name}</span>
                      {/* A chip, where a ready one's level is plain words: told apart at a glance, by shape and not by hue. */}
                      <span class="u-chip ue-kid-s" data-fault={r().fault ? "" : undefined}>
                        {r().word}
                      </span>
                      <Ic i="i-chev" class="ic s ue-kid-go" />
                    </a>
                  </li>
                )}
              </For>
            </ul>
          </Show>
          <Show when={on().length > 0}>
            <ul class="ue-kids um-int-made">
              <For each={on().map(made)} keyed={(r) => r.key}>
                {(r) => (
                  <li>
                    <a
                      class="ue-kid"
                      href={r().href}
                      onClick={(e) => {
                        e.preventDefault();
                        r().go();
                      }}
                    >
                      <IntegrationIcon id={r().key} size={26} />
                      <span class="ue-kid-n">{r().name}</span>
                      <Show when={r().level}>
                        <span class="ue-kid-s">{r().level}</span>
                      </Show>
                      <Ic i="i-chev" class="ic s ue-kid-go" />
                    </a>
                  </li>
                )}
              </For>
            </ul>
          </Show>
          <Show when={off().length > 0}>
            <div class="ue-acts">
              <For each={off()} keyed={(x) => x.id}>
                {(x) => {
                  let btn: HTMLButtonElement | undefined;
                  return (
                    <Btn kind={state() === "open" && off()[0]?.id === x().id ? "pri" : ""} aria-haspopup="dialog" ref={(el) => (btn = el)} onClick={() => connect(x(), btn ?? null)}>
                      {`${verb(x())}${nameGap(verb(x()), x().name)}${x().name}`}
                    </Btn>
                  );
                }}
              </For>
              <Show when={state() === "open"}>
                <Btn kind="quiet" onClick={later}>
                  {t("settingsInline.threadSuggestCard.notNow")}
                </Btn>
              </Show>
            </div>
          </Show>
        </div>
      </details>
    </Show>
  );
}
