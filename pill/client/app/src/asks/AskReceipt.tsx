// A decided ask where it was asked: in its thread, the card settles into one receipt (what was asked, what was answered, by
// whom and when, and the comment given with it), so the thread keeps its decisions in the order they were made. Pressed, it
// opens the ask. Read from the hub's record, as the copy lets an answered ask go: what is kept of it at once, the rest once
// it comes near the screen (`askReceipts.ts`). Nothing is drawn until it is read, for one that ended another way, or for
// one that was never the member's.

import { For, Show, createEffect, createMemo, createSignal, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { link, status, useRowsOf } from "../sync";
import { asksMember } from "../model";
import { useNearViewport } from "../deliverables/viewport";
import { readDictationSignature } from "../dictation/signature";
import { Ic, str } from "../ui";
import { fieldId } from "../kit/Field";
import { receiptRow } from "./askReceipts";
import { keptAsk, onAnswerTaken } from "./askRow";
import { currencyCode, minorWords } from "./currency";
import { openAsk } from "./openAsk";
import { sameContent } from "./sameContent";
import { titleOf } from "./gist";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";
import { joinFacts } from "../i18n/join";

/** How far ahead of the screen a receipt is read, so it is there as it is scrolled to. */
const NEAR = "600px";
/**
 * An answer on its way: the copy let the ask go ahead of the hub, whose record still says open. The hub taking it is told
 * (`onAnswerTaken`); these few looks, less and less often, are for one given where nothing here is told.
 */
const AGAIN_MS = [500, 1000, 2000, 4000];

/** `no`: said no to, or a yes that came too late to do anything. Neither has a tick. */
type Said = { n: number; line: string; no: boolean; failed: boolean };
/** An ask the member decided: never one withdrawn, still open, or somebody else's. */
const decidedOf = (r: Row | null | undefined): Row | null => (r && str(r.state) === "answered" && asksMember(r) ? r : null);

export function AskReceipt(props: {
  id: string;
  /** An answer as one line, and whether what it let go did not go; `action`: its outward action, once the copy has it. */
  decided: (part: Row, action?: Row) => string;
  failed: (part: Row, action?: Row) => boolean;
  at: (ms: unknown) => string;
}): JSX.Element {
  const id = createMemo(() => props.id);
  const [row, setRow] = createSignal<Row | null>(null, { ownedWrite: true });
  const [place, setPlace] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  const near = useNearViewport(place, NEAR);
  /** Read, or given up on for now: until then its place is held, as tall as a receipt, so nothing above it moves. */
  const [settled, setSettled] = createSignal(false, { ownedWrite: true });
  let unread = false;
  let look: (after: boolean) => void = () => {};
  createEffect(id, (ask) => {
    setRow(() => decidedOf(keptAsk(ask)));
    setSettled(false);
  });
  createEffect(
    () => (near() ? id() : ""),
    (ask) => {
      if (!ask) return;
      let gone = false;
      let timer: ReturnType<typeof setTimeout> | undefined;
      let looks = 0;
      // Its reads still waiting their turn are let go with it (`askReceipts.ts`).
      const here = new AbortController();
      const again = () => {
        if (looks < AGAIN_MS.length) timer = setTimeout(() => look(true), AGAIN_MS[looks++]);
        else setSettled(true);
      };
      look = (after) => {
        clearTimeout(timer);
        receiptRow(ask, after, here.signal).then(
          (r) => {
            if (gone) return;
            unread = false;
            if (r && str(r.state) === "open") return again();
            setRow(() => decidedOf(r));
            setSettled(true);
          },
          () => {
            if (gone) return;
            unread = true;
            again();
          },
        );
      };
      const untold = onAnswerTaken(ask, () => look(true));
      look(false);
      return () => {
        gone = true;
        here.abort();
        clearTimeout(timer);
        untold();
        look = () => {};
      };
    },
  );
  // The hub's line back: one that could not be read is read again.
  createEffect(
    () => link(),
    () => {
      if (unread && !untrack(row)) look(false);
    },
  );
  const parts = createMemo(() => ((row()?.parts as Row[] | undefined) ?? []).filter((p) => !!p.answer));
  // A draft said yes to goes after its answer: its outward action, kept current, says how that went (`draftDone`).
  const actionOf = (p: Row) => ((s) => (s?.kind === "outward_draft" ? str(s.outward_action_id) : ""))(p.spec as Row | undefined);
  const actionIds = createMemo(() => parts().map(actionOf).filter(Boolean), { equals: sameContent });
  const actions = useRowsOf("outward_action", actionIds);
  const sentBy = (p: Row) => ((id) => (id ? actions().find((a) => a.id === id) : undefined))(actionOf(p));
  // The action counts only once the yes reads used, and a record read right after the answer still reads unused. So the
  // record is read again when the action moves: once a move, as on a hub that sends nothing itself it never reads used.
  const behind = createMemo(() =>
    near()
      ? parts()
          .filter((p) => !(p.answer as Row).used && !!sentBy(p))
          .map((p) => `${actionOf(p)} ${str(sentBy(p)!.status)}`)
          .join()
      : "",
  );
  createEffect(behind, (moved) => {
    if (moved) look(true);
  });
  const said = createMemo((): Said[] =>
    parts().map((p, i) => {
      const s = (p.spec ?? {}) as Row;
      const a = p.answer as Row;
      const sum = s.kind === "spend" && typeof s.amount === "number" ? minorWords(s.amount, currencyCode(s.currency)) : "";
      return { n: i + 1, line: joinFacts([props.decided(p, sentBy(p)), sum].filter(Boolean)), no: str((a.value as Row | undefined)?.kind) === "no" || !!a.lapsed, failed: !!sentBy(p) && props.failed(p, sentBy(p)) };
    }),
  );
  const failed = () => said().some((s) => s.failed);
  /** What was decided, told after the button's name: a name of its own hides the words in it from a screen reader. */
  const aid = fieldId("arc-");
  const shown = () => !!row() && said().length > 0;
  const last = () => parts().at(-1)?.answer as Row | undefined;
  const by = () => ((a) => joinFacts([a?.by && a.by === status()?.member ? t("asks.w.you") : a?.hive ? t("asks.who.hive") : "", props.at(a?.at)].filter(Boolean)))(last());
  const note = () => parts().map((p) => readDictationSignature(str((p.answer as Row).note)).text.trim()).find(Boolean) ?? "";
  return (
    <>
      {/* Its place in the thread, unseen (ask-stage.css), until it is near enough to read and has been. */}
      <Show when={!shown() && !(near() && settled())}>
        <span class="arc-at" aria-hidden="true" ref={(el: HTMLElement) => setPlace(el)} />
      </Show>
      <Show when={shown()}>
        <button type="button" class="arc" data-failed={failed() ? "" : undefined} ref={(el: HTMLElement) => setPlace(el)} aria-label={t("asks.openTheAsk", { title: titleOf(row()!) })} aria-describedby={aid} onClick={() => openAsk(props.id)}>
          <Ic i={failed() ? "i-fault" : said().every((s) => s.no) ? "i-minus" : "i-check"} class="ic s arc-i" />
          <span class="arc-t">{titleOf(row()!)}</span>
          <span class="arc-w num">{by()}</span>
          <span class="arc-a" id={aid}>
            <For each={said()}>
              {(s) => (
                <span class="arc-s">
                  <Show when={said().length > 1}>
                    <span class="arc-n num">{s.n}</span>
                  </Show>
                  {s.line}
                </span>
              )}
            </For>
          </span>
          <Show when={note()}>
            <span class="arc-q">{note()}</span>
          </Show>
        </button>
      </Show>
    </>
  );
}
