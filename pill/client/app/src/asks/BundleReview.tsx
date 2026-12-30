// A bundle of proposed settings reviewed as one (`bundleScope.ts`): over its changes, a line of what it holds, which opens
// their index; one set of actions for all of them, where the filled button sends and a quiet one only picks; each place's
// changes under its own name; and, in a thread, a card that says which places it reaches and what changes there, and
// leaves the reading to the ask's own page. Offered by the hub (`cross_project_settings_propose`), and
// drawn all the same for an ask whose changes are in several places: those are never shown without saying where each is.

import { For, Show, createMemo, createSignal, flush } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { hasFeature } from "../features";
import { useModel } from "../model";
import { useRowsOf } from "../sync";
import { Ic, ProjectIcon, str } from "../ui";
import { QuestionIndex } from "./Ledger";
import type { Indexed } from "./Ledger";
import type { QState } from "./answerWords";
import { bundleFacts, bundleOf, endedWords, isBundledSettingsAsk, morePlaces, partIndexLabel, pickedAny, picksOf, scopeShown } from "./bundleScope";
import type { Bundle, ChangeLabel, Look, Picks, Scope, ScopeGroup } from "./bundleScope";
import { HOLD, clickStart } from "./focusQueue";
import { hold } from "./held";
import { commandOf } from "./native";
import { sameContent } from "./sameContent";
import "./ask-bundle.css";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";
import "../i18n/catalogs/en/inbox";

export interface BundleView {
  /** The ask's changes in their places, where they are reviewed so; null for every other ask, drawn as it ever was. */
  bundle: Accessor<Bundle | null>;
  /** Its changes are in several places: the page groups them, and each says where it is. */
  grouped: () => boolean;
  /** A change by name, and where it is; null outside a bundle reviewed so. */
  labelOf: (part: Row) => ChangeLabel | null;
}

/** An ask's bundle as this page can read it: its parts as shown, by the roles, rules and projects synced here. */
export function useBundle(ask: Accessor<Row | null | undefined>, parts: Accessor<readonly Row[]>, own: () => string | null): BundleView {
  const m = useModel();
  const bundled = createMemo(() => isBundledSettingsAsk(ask()));
  const named = (command: string, key: string) =>
    createMemo((): string[] => (bundled() ? [...new Set(parts().flatMap((p) => ((c) => (c?.name === command && str(c.args[key]) ? [str(c.args[key])] : []))(commandOf(p))))] : []), { equals: sameContent });
  const roles = useRowsOf("role", named("role.update", "role"));
  const rules = useRowsOf("rule", named("rule.edit", "rule"));
  const look: Look = {
    role: (id) => roles().find((r) => str(r.id) === id),
    rule: (id) => rules().find((r) => str(r.id) === id),
    get projects() {
      return m.projects();
    },
  };
  const bundle = createMemo((): Bundle | null => {
    if (!bundled()) return null;
    const b = bundleOf(parts(), look, own());
    return b.crossScope || hasFeature("cross_project_settings_propose") ? b : null;
  });
  return {
    bundle,
    grouped: () => !!bundle()?.crossScope,
    labelOf: (part) => {
      const b = bundle();
      const scope = b?.scopes.get(str(part.id));
      return b && scope ? partIndexLabel(part, look, scope, b.crossScope) : null;
    },
  };
}

/** Picks one answer for every change given, each still the member's to change before it is sent. */
export function stageAll(ask: string, parts: readonly Row[], pick: "yes" | "no" | null): void {
  for (const p of parts) hold(ask, str(p.id), { picked: pick ? [pick] : undefined, open: false, why: "" });
}

// ---- Every change at once ----

export interface Bulk {
  /** What is picked, and how much is left. */
  picks: Accessor<Picks>;
  total: Accessor<number>;
  /** The last pick for many still stands on every change it filled: it can be taken back. */
  undoable: Accessor<boolean>;
  /** Picks for every change nothing is picked for, one whose Answer in words is open among those left alone. */
  pick: (pick: "yes" | "no") => void;
  undo: () => void;
  /** Whether a press is its own, not the second of a double tap that just moved the buttons under it (`HOLD`). */
  counts: (e: MouseEvent) => boolean;
}

/** The picks made for many changes of one ask at once: one for the page, so wherever they are offered they agree. */
export function useBulk(ask: () => string, qs: Accessor<QState[]>): Bulk {
  const [filled, setFilled] = createSignal<{ ask: string; pick: "yes" | "no"; parts: string[] } | null>(null, { ownedWrite: true });
  let swapped = -Infinity;
  const undoable = createMemo(() => {
    const f = filled();
    return !!f && f.ask === ask() && f.parts.every((id) => qs().some((q) => str(q.part.id) === id && !q.words && q.value?.kind === f.pick));
  });
  return {
    picks: createMemo(() => picksOf(qs()), { equals: sameContent }),
    total: () => qs().length,
    undoable,
    pick: (pick) => {
      swapped = performance.now();
      const left = qs().filter((q) => !pickedAny(q)).map((q) => q.part);
      stageAll(ask(), left, pick);
      setFilled({ ask: ask(), pick, parts: left.map((p) => str(p.id)) });
    },
    undo: () => {
      if (!undoable()) return;
      swapped = performance.now();
      const parts = new Set(filled()!.parts);
      stageAll(
        ask(),
        qs().flatMap((q) => (parts.has(str(q.part.id)) ? [q.part] : [])),
        null,
      );
      setFilled(null);
    },
    counts: (e) => !(e.detail > 0 && clickStart(e) < swapped + HOLD),
  };
}

/**
 * A bundle's changes answered together, as what is picked stands. The filled button sends: every change approved while
 * none is picked or all are approved, else each as it is picked. With some left there is none, so nothing is sent before
 * every change has an answer; the quiet ones pick, for what is left alone, and take that back.
 */
export function BundleActs(props: { bulk: Bulk; held: boolean; onApproveAll: (e: MouseEvent) => void; onSend: (e: MouseEvent) => void; class: string; children?: JSX.Element }): JSX.Element {
  let root: HTMLDivElement | undefined;
  const state = () => props.bulk.picks().state;
  const send = (e: MouseEvent) => {
    if (!props.bulk.counts(e)) return;
    if (state() === "none") props.onApproveAll(e);
    else props.onSend(e);
  };
  /** Pressed by a key, the focus goes to what takes the pressed button's place. */
  const then = (e: MouseEvent, act: () => void, sel: string) => {
    if (!props.bulk.counts(e)) return;
    act();
    if (e.detail > 0) return;
    flush();
    root?.querySelector<HTMLButtonElement>(sel)?.focus({ preventScroll: true });
  };
  const pick = (e: MouseEvent, value: "yes" | "no") => then(e, () => props.bulk.pick(value), "[data-undo]");
  return (
    <div class={props.class} ref={(el: HTMLDivElement) => (root = el)}>
      <Show when={state() !== "some"}>
        <button type="button" class="btn pri" data-hold="" data-answers="send" disabled={props.held} onClick={send}>
          {state() === "mix" ? t("asks.bundle.send", { n: props.bulk.total() }) : t("inbox.queue.approveAll", { n: props.bulk.total() })}
        </button>
      </Show>
      <Show when={state() === "some"}>
        <button type="button" class="btn" disabled={props.held} onClick={(e) => pick(e, "yes")}>
          {t("asks.bundle.rest")}
        </button>
      </Show>
      <Show when={props.bulk.picks().left > 0}>
        <button type="button" class="btn" disabled={props.held} onClick={(e) => pick(e, "no")}>
          {state() === "none" ? t("asks.bundle.notNowAll") : t("asks.bundle.notNowRest")}
        </button>
      </Show>
      <Show when={props.bulk.undoable()}>
        <button type="button" class="btn" data-undo="" disabled={props.held} onClick={(e) => then(e, () => props.bulk.undo(), ".btn:not(.pri)")}>
          {t("asks.w.undo")}
        </button>
      </Show>
      <Show when={state() === "some" || state() === "mix"}>
        <span class="abn-tl num">
          <Show when={state() === "mix"} fallback={<span>{t("asks.bundle.left", { n: props.bulk.picks().left })}</span>}>
            <For each={(["yes", "no", "words"] as const).filter((k) => props.bulk.picks()[k] > 0)}>{(k) => <span>{t(({ yes: "asks.bundle.yes", no: "asks.bundle.no", words: "asks.bundle.words" } as const)[k], { n: props.bulk.picks()[k] })}</span>}</For>
          </Show>
        </span>
      </Show>
      {props.children}
    </div>
  );
}

// ---- What it holds ----

/** A place's own mark: a project's icon, the workspace's layers. */
function ScopeMark(props: { scope: Scope }): JSX.Element {
  const m = useModel();
  const project = createMemo(() => (props.scope.kind === "project" ? m.projects().find((p) => str(p.id) === props.scope.id) : undefined));
  return (
    <Show when={props.scope.kind === "project"} fallback={<Ic i={props.scope.kind === "workspace" ? "i-layers" : "i-list"} class="ic s abn-i" />}>
      <ProjectIcon name={props.scope.name} icon={project()?.icon} class="abn-i" />
    </Show>
  );
}

/** How the ask stands, for its facts: open, answered, or taken back. */
export type Standing = { state: string; together: boolean };

/** The facts on one line, plain: the count leads, `mark` after it where the line opens the index. */
function Facts(props: { bundle: Bundle; ask: Standing; mark?: JSX.Element }): JSX.Element {
  const facts = createMemo(() => bundleFacts(props.bundle, props.ask), { equals: sameContent });
  return (
    <>
      <b class="num">
        {facts()[0]}
        {props.mark}
      </b>
      <For each={facts().slice(1)}>{(fact) => <span class="num">{fact}</span>}</For>
    </>
  );
}

/** The most changes with no index over them: more, and the facts open one. */
const UNLISTED_MOST = 3;

/** What the bundle holds, over its changes: a line that opens their index; under it on a phone, their actions (`children`). */
export function BundleStrip(props: { bundle: Bundle; ask: Standing; index: readonly Indexed[]; onJump: (part: string, by: "pointer" | "key") => void; children?: JSX.Element }): JSX.Element {
  return (
    <div class="abn" role="group" aria-label={t("asks.bundle.all")}>
      <Show
        when={props.bundle.changes > UNLISTED_MOST}
        fallback={
          <p class="abn-f">
            <Facts bundle={props.bundle} ask={props.ask} />
          </p>
        }
      >
        <details class="abn-ix">
          <summary>
            <Facts bundle={props.bundle} ask={props.ask} mark={<Ic i="i-down" class="ic s abn-ix-c" />} />
          </summary>
          <QuestionIndex questions={props.index} onJump={props.onJump} />
        </details>
      </Show>
      {props.children}
    </div>
  );
}

/** A place's name over its changes, and how many when it has several. */
export function ScopeHead(props: { group: ScopeGroup; id: string }): JSX.Element {
  return (
    <h2 class="abn-h" id={props.id}>
      <ScopeMark scope={props.group.scope} />
      <span class="abn-n">
        <bdi>{scopeShown(props.group.scope)}</bdi>
      </span>
      <Show when={props.group.parts.length > 1}>
        <span class="abn-hn num" aria-label={t("asks.bundle.changes", { n: props.group.parts.length })}>
          {props.group.parts.length}
        </span>
      </Show>
    </h2>
  );
}

/** The most places a thread's card names before it counts the rest. */
const PLACES_MOST = 6;

/** A thread's card of a bundle too long to read there: each place it reaches, and what it changes in it. */
export function BundlePreview(props: { bundle: Bundle; ask: Standing; labelOf: BundleView["labelOf"] }): JSX.Element {
  type Line = { scope: Scope | null; label: string; words: string; model: string; ended: string };
  // Changes all in one place are named themselves: one row for that place would say nothing of them.
  const rows = createMemo((): Line[] => {
    const about = (part: Row) => ((l) => ({ words: l?.name ?? "", model: l?.model ?? "" }))(props.labelOf(part));
    if (props.bundle.crossScope)
      return props.bundle.groups.map((g) => ({
        scope: g.scope,
        label: scopeShown(g.scope),
        ...(g.parts.length > 1 ? { words: t("asks.bundle.changes", { n: g.parts.length }), model: "" } : about(g.parts[0]!.part)),
        ended: endedWords(g.parts.map((x) => x.part), props.ask.state),
      }));
    return props.bundle.laidOut.map((part) => ((a) => ({ scope: null, label: a.words, words: "", model: a.model, ended: endedWords([part], props.ask.state) }))(about(part)));
  });
  const hidden = () => rows().slice(PLACES_MOST).map((r) => r.scope);
  return (
    <div class="abn-c">
      <p class="abn-f">
        <Facts bundle={props.bundle} ask={props.ask} />
      </p>
      <ul class="abn-l" data-one={props.bundle.crossScope ? undefined : ""} aria-label={props.bundle.crossScope ? t("asks.bundle.where") : t("asks.bundle.name")}>
        <For each={rows().slice(0, PLACES_MOST)}>
          {(r) => (
            <li class="abn-r" data-ended={r.ended ? "" : undefined}>
              <Show when={r.scope}>{(scope) => <ScopeMark scope={scope()} />}</Show>
              <span class="abn-n">
                <bdi>{r.label}</bdi>
                <Show when={!r.scope && r.model}>
                  <b>{r.model}</b>
                </Show>
              </span>
              <Show when={r.ended || r.words}>
                <span class="abn-w">
                  <bdi>{r.ended || r.words}</bdi>
                  <Show when={!r.ended && r.scope && r.model}>
                    <b>{r.model}</b>
                  </Show>
                </span>
              </Show>
            </li>
          )}
        </For>
        <Show when={hidden().length > 0}>
          <li class="abn-m num">{morePlaces(hidden())}</li>
        </Show>
      </ul>
    </div>
  );
}
