// A share's approval (`cardApproval.ts`): an agent wants a card out as a public pill.link. Its link's terms as rows, the
// password the member may set for it right here, and the answers. One component for the ask's page in Inbox, its card in
// a thread, and the In-app chat (`chat/ChatApproval.tsx`), while it is open; answered, it reads as any choice does.
//
// The password lives in this component alone while it is typed: never held (`held.ts`), never kept on the device, never
// in an `ask.answer`. With one, Allow goes by `cards.approve`; without, every button is a plain answer.

import { For, Show, createEffect, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { isImeComposing } from "../kit/ime";
import { approveShare, shareTerms } from "../chat/cardsData";
import { passwordTrouble } from "../chat/cards";
import { lineDown, status } from "../sync";
import { Btn, Field, toast } from "../kit";
import { str } from "../ui";
import { plainWords } from "../shell/refusals";
import { onPark, useParked } from "../thread/parked";
import type { BeforeSend, OwnSent } from "./AskCard";
import { Facts, answerOnce } from "./PreflightApprovalPart";
import { SETTLED, TERMS_AGAIN, alwaysLabel, answerNotes, answeredRows, guarded, maybeYet, noTerms, offersAlways, readsLive, shareChoiceOf, shareDone, shareHeading, termRows, waitingNotes, waitingRows } from "./cardApproval";
import type { LinkOut, ShareChoice, ShareTerms } from "./cardApproval";
import { expectRev } from "./expect";
import { clickStart, forgetPlace, moved, onceCounts, pressCounts, standsAt } from "./focusQueue";
import { refusedAsRewritten } from "./held";
import { REWRITTEN, isRewrittenRefusal } from "./refusal";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";

let drawn = 0;

export function CardApprovalPart(props: {
  ask: Row;
  part: Row;
  /** Inside a card (a thread's, the chat's), on its panel. */
  inline?: boolean;
  /** The card named over its terms: where neither the ask's page nor its card is drawn round it. */
  headed?: boolean;
  /** The ask's hold: false keeps a press from sending. */
  beforeSend?: BeforeSend;
  /** Told as its answer goes (`OwnSent`). */
  onSent?: OwnSent;
  /** What ends the card's row (Open thread, Dismiss). */
  trail?: JSX.Element;
  /** Answered here, as it reads in a few words: told as it is sent, and "" if it was refused. */
  onAnswer?: (word: string) => void;
  /** Whether the link's terms are said here, from the hub, or on their way: the ask's own words for them can be left out. */
  onTerms?: (told: boolean) => void;
  /** The link's terms were read, or not: its height may have changed (a link already public has more to say). */
  onLoad?: () => void;
}): JSX.Element {
  const askId = () => str(props.ask.id);
  const pid = () => str(props.part.id);
  const id = `capr-${++drawn}`;
  // The link's terms are the hub's own, asked as this is drawn: an agent can rewrite its ask's words, never these. A yes
  // waits for them (`loading`, and again once the line is back); a no never does. An ask that has none (`none`: only
  // shaped as a share's, or a hub that takes no password with an approval) has plain buttons, as it always did.
  const [state, setState] = createSignal<"loading" | "ready" | "none" | "failed">("loading", { ownedWrite: true });
  const [terms, setTerms] = createSignal<ShareTerms | null>(null, { ownedWrite: true });
  const [password, setPassword] = createSignal("", { ownedWrite: true });
  const [shown, setShown] = createSignal(false, { ownedWrite: true });
  /** Asked for and not answered, the line being down: its terms are not on their way. */
  const [away, setAway] = createSignal(false, { ownedWrite: true });
  /** Its terms are on their way: the room they take is kept. */
  const waiting = () => state() === "loading" && !away();
  const [busy, setBusy] = createSignal<ShareChoice | "">("", { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const [tries, setTries] = createSignal(0);
  let gone = false;
  // Where the answers stand (`focusQueue.ts`). The room kept while the terms are read is a guess: a title or a password's
  // line that wraps, a field's fault, the ask's words back over it, each moves them. A press begun on where another stood
  // is not taken; nor is a yes begun before its terms could be read. While either is so, what is held is drawn so.
  const place = `share:${id}`;
  const yesPlace = `${place}:yes`;
  let formEl: HTMLDivElement | undefined;
  let actsEl: HTMLDivElement | undefined;
  let stood: number | null = null;
  const [shifted, setShifted] = createSignal(false, { ownedWrite: true });
  /** A yes may be pressed: its terms have been there a moment. */
  const [ripe, setRipe] = createSignal(false, { ownedWrite: true });
  const shift = () => {
    moved([place]);
    setShifted(true);
    onceCounts(place, () => setShifted(false), () => gone);
  };
  /** Its terms are here (or it has none): a yes counts from a moment later. */
  const landed = () => {
    setRipe(false);
    moved([yesPlace]);
    onceCounts(yesPlace, () => setRipe(true), () => gone);
  };
  /** The bubble, the card or the page the answers stand in. */
  const within = () => formEl?.closest<HTMLElement>(".iac-appr, article.ask, .akv") ?? null;
  const settle = () => {
    const box = within();
    if (!box || !actsEl) return;
    const now = standsAt(actsEl, box);
    const was = stood;
    // Kept as it was over a pixel's rounding: a move made of many small steps is still one.
    if (was !== null && Math.abs(now - was) <= 1) return;
    stood = now;
    if (was !== null) shift();
  };
  onSettled(() => {
    const box = within();
    if (!box || !formEl) return;
    // Whatever comes in over the answers makes one of the boxes round them taller, its padding (a toast that stays) too.
    const watch = new ResizeObserver(settle);
    for (let p: Element | null = formEl; p; p = p.parentElement) {
      watch.observe(p, { box: "border-box" });
      if (p === box) break;
    }
    return () => watch.disconnect();
  });
  // Its thread kept out of sight, the card is kept with it: a password typed here never is, nor its Show.
  onPark(useParked(), () => {
    setPassword("");
    setShown(false);
  });
  let read = "";
  createEffect(
    // One key of primitives: the line's status said again reads nothing.
    () => `${askId()} ${status()?.line === "open" ? 1 : 0} ${tries()}`,
    (key) => {
      const ask = key.split(" ")[0]!;
      if (ask !== read) {
        // Another ask in this place: nothing of the one before it, its password above all.
        if (read) shift();
        read = ask;
        setTerms(null);
        setPassword("");
        setShown(false);
        setBusy("");
        setWhy("");
      } else if (untrack(state) === "ready" || untrack(state) === "none") return;
      setState("loading");
      setAway(false);
      let left = false;
      let again: ReturnType<typeof setTimeout> | undefined;
      const look = (nth: number) =>
        void shareTerms(ask).then(
          (t) => {
            if (left) return;
            setTerms(t);
            landed();
            setState("ready");
          },
          (e: unknown) => {
            if (left) return;
            if (lineDown(e)) return void setAway(true);
            const reason = String((e as Error)?.message ?? e);
            // Raised a moment ago, its terms not kept yet: asked again before it is taken to have none.
            const wait = maybeYet(reason) ? TERMS_AGAIN[nth] : undefined;
            if (wait !== undefined) again = setTimeout(() => look(nth + 1), wait);
            else {
              landed();
              setState(noTerms(reason) ? "none" : "failed");
            }
          },
        );
      look(0);
      return () => {
        left = true;
        clearTimeout(again);
      };
    },
  );
  createEffect(
    () => !!terms() || waiting(),
    (told) => {
      props.onTerms?.(told);
    },
  );
  createEffect(state, (now) => {
    if (now !== "loading") props.onLoad?.();
  });
  const trouble = () => passwordTrouble(password());
  /** Whether a yes can go now: the terms read (or none to read) a moment ago, and no password too short. */
  const canAllow = () => busy() === "" && (state() === "ready" || state() === "none") && ripe() && !trouble();
  // An answer is drawn before the hub takes it, which takes this off the screen: a refusal is then said in a toast.
  onCleanup(() => {
    gone = true;
    forgetPlace(place);
    forgetPlace(yesPlace);
  });

  /** Whether the link is out now. Not known until its terms are read; an ask that has none is a plain choice. */
  const out = (): LinkOut => (state() === "loading" || state() === "failed" ? "unknown" : !!terms()?.alreadyPublic);

  const act = async (choice: ShareChoice, e: Event) => {
    if (busy()) return;
    if (props.beforeSend && !props.beforeSend(e, { kind: "chosen", options: [choice] })) return;
    const yes = choice === "allow_once" || choice === "always" ? choice : null;
    if (yes && !canAllow()) return;
    const given = yes && state() === "ready" ? password() : "";
    const told = props.onAnswer;
    told?.(shareDone(choice, !!given, out()));
    setBusy(choice);
    setWhy("");
    let refused = "";
    if (yes && given) {
      try {
        await approveShare({ ask: askId(), choice: yes, password: given, ...expectRev(askId(), pid()) });
        setPassword("");
        props.onSent?.({ kind: "chosen", options: [yes] }, Promise.resolve(null));
      } catch (err) {
        const reason = String((err as Error)?.message || "");
        // Rewritten since it was read: said so, and the next press goes with the part as it is now (as `answerOnce`).
        if (isRewrittenRefusal(reason)) refusedAsRewritten(askId(), pid(), REWRITTEN());
        refused = isRewrittenRefusal(reason) ? REWRITTEN() : lineDown(err) ? t("asks.offlineRetry") : plainWords(reason, t("asks.notSent")) || t("asks.notSent");
      }
    } else {
      const going = answerOnce(askId(), pid(), { kind: "chosen", options: [choice] });
      props.onSent?.({ kind: "chosen", options: [choice] }, going);
      refused = await going;
    }
    setBusy("");
    setWhy(refused);
    if (!refused) return;
    told?.("");
    if (gone) toast(refused);
  };
  const inProject = () => !!str(props.ask.project);
  /** What an answer does past its button's words. None for an ask that is only shaped as a share's: its own words say. */
  const notes = () => {
    const always = offersAlways(props.part);
    if (state() === "none") return [];
    if (waiting()) return readsLive(props.part) ? waitingNotes(always, inProject()) : answerNotes(false, always, inProject());
    return answerNotes(out(), always, inProject());
  };
  const isYes = (choice: ShareChoice) => choice === "allow_once" || choice === "always";
  const Act = (p: { choice: ShareChoice; pri?: boolean; children: JSX.Element }) => (
    <Btn
      kind={p.pri ? "pri" : undefined}
      aria-busy={busy() === p.choice ? "true" : undefined}
      aria-describedby={notes().some((n) => n.choice === p.choice) ? `${id}-${p.choice}` : undefined}
      disabled={isYes(p.choice) ? !canAllow() : busy() !== ""}
      // One that only moved keeps the keyboard, which `disabled` would take from it.
      aria-disabled={shifted() ? "true" : undefined}
      onClick={(e) => {
        // Moved since it was last drawn: the press was meant for what stood there.
        settle();
        const from = clickStart(e);
        if (pressCounts(place, from) && (!isYes(p.choice) || pressCounts(yesPlace, from))) void act(p.choice, e);
      }}
    >
      {p.children}
    </Btn>
  );

  // The hub's own title over it; until it is read, a question true of a new link and of one out already, never the ask's
  // title, which its asker can rewrite.
  const heading = () => {
    const x = terms();
    if (x?.title) return shareHeading(x);
    return state() === "loading" || state() === "failed" ? t("asks.share.heading") : str(props.ask.title);
  };
  const rows = () => {
    const t = terms();
    return t ? termRows(t, password(), props.headed) : waiting() ? waitingRows(props.headed, readsLive(props.part)) : [];
  };
  const form = () => (
    <div
      ref={(el: HTMLDivElement) => (formEl = el)}
      class={{ nip: true, capr: true, "nip-inl": !!props.inline, "u-on-panel": !!props.inline }}
      data-part={pid()}
      data-kind="card_approval"
      data-terms={state()}
      data-waiting={waiting() ? "" : undefined}
      role="group"
      aria-labelledby={props.headed ? `${id}-h` : undefined}
      // In the chat's live log: its terms change as a password is typed, and are not read out each time.
      aria-live="off"
      onKeyDown={(e) => {
        // Enter in the password's field allows it once, with that password: never with none.
        if (e.key !== "Enter" || isImeComposing(e) || e.repeat || !(e.target instanceof HTMLInputElement) || !password() || !canAllow()) return;
        e.preventDefault();
        void act("allow_once", e);
      }}
    >
      <Facts facts={rows().map((f) => ({ ...f, tone: "normal" as const }))} label={t("asks.share.theLink")} />
      <Show when={state() === "failed"}>
        <p class="nip-why" role="alert">
          <span>{t("asks.share.couldnt")}</span>
          <button type="button" class="lk" onClick={() => setTries((n) => n + 1)}>
            {t("asks.w.tryAgain")}
          </button>
        </p>
      </Show>
      <Show when={state() === "loading" || state() === "ready"}>
        <Field
          label={terms()?.by ? t("asks.share.replacePassword") : t("asks.share.setPassword")}
          type="password"
          reveal={{ on: shown(), set: setShown }}
          value={password()}
          onInput={setPassword}
          hint={t("asks.share.passwordHow")}
          error={trouble()}
          disabled={busy() !== "" || state() !== "ready"}
        />
      </Show>
      <Show when={state() === "loading" || (state() === "ready" && (!!terms() || props.headed))}>
        <p class="iac-share-note capr-who">
          <span>{t(guarded(terms(), password()) ? "asks.share.anyoneLocked" : "asks.share.anyone")}</span>
          <span class="capr-e2e">
            <span class="capr-dot">{" · "}</span>{t("asks.share.notE2e")}
          </span>
        </p>
      </Show>
      <Show when={notes().length}>
        <dl class="capr-does" aria-label={t("asks.share.whatEach")}>
          <For each={notes()} keyed={(n) => n.choice}>
            {(n) => (
              <div>
                <dt>{n().label}</dt>
                <dd id={`${id}-${n().choice}`} class={n().value.trim() ? undefined : "capr-w"}>{n().value}</dd>
              </div>
            )}
          </For>
        </dl>
      </Show>
      <div ref={(el: HTMLDivElement) => (actsEl = el)} class="nip-acts" data-n={offersAlways(props.part) ? 4 : 3}>
        <Act choice="allow_once" pri>
          {t("asks.share.once")}
        </Act>
        <Show when={offersAlways(props.part)}>
          <Act choice="always">{alwaysLabel(inProject())}</Act>
        </Show>
        <Act choice="in_app_only">{t("asks.share.keep")}</Act>
        <Act choice="decline">{t("asks.w.decline")}</Act>
        {props.trail}
      </div>
      <Show when={why()}>
        <p class="nip-why" role="alert">
          {why()}
        </p>
      </Show>
    </div>
  );
  return (
    <>
      <Show when={props.headed}>
        <div class="iac-card-hd">
          <span class="iac-card-t" id={`${id}-h`}>
            {heading()}
          </span>
        </div>
      </Show>
      {form()}
    </>
  );
}

/**
 * A share once answered, on the ask's own page: the answer, then the card and its link by the hub's own words, never its
 * four options and a paragraph of terms again. `words`: the ask's own, drawn while the hub's are not to be had (it has
 * none, they were not read, the line is down): asked again once the line is back. `onTerms`: which of the two is drawn.
 */
export function CardAnsweredPart(props: { ask: Row; part: Row; id: string; heading: string; decided: JSX.Element; words: JSX.Element; onTerms: (told: boolean) => void }): JSX.Element {
  const [state, setState] = createSignal<"loading" | "ready" | "none">("loading", { ownedWrite: true });
  const [terms, setTerms] = createSignal<ShareTerms | null>(null, { ownedWrite: true });
  const [settled, setSettled] = createSignal(false, { ownedWrite: true });
  let read = "";
  createEffect(
    // Read again on another answer, and once the line is back.
    () => `${str(props.ask.id)} ${shareChoiceOf(props.part) ?? ""} ${status()?.line === "open" ? 1 : 0}`,
    (key) => {
      const ask = key.split(" ")[0]!;
      if (ask !== read) {
        // Another ask in this place: nothing of the one before it.
        read = ask;
        setTerms(null);
        setState("loading");
      }
      setSettled(false);
      let left = false;
      let again: ReturnType<typeof setTimeout> | undefined;
      const look = (last: boolean) =>
        void shareTerms(ask).then(
          (t) => {
            if (left) return;
            setTerms(t);
            setSettled(last);
            setState(t ? "ready" : "none");
            if (t && !last) again = setTimeout(() => look(true), SETTLED);
          },
          () => {
            if (!left && !untrack(terms)) setState("none");
          },
        );
      look(Date.now() - Number((untrack(() => props.part.answer) as Row | undefined)?.at ?? 0) >= SETTLED);
      return () => {
        left = true;
        clearTimeout(again);
      };
    },
  );
  createEffect(
    () => state() !== "none",
    (told) => {
      props.onTerms(told);
    },
  );
  return (
    <Show when={state() !== "none"} fallback={props.words}>
      <section class="akv-pt akq akq-capr" data-part={str(props.part.id)} aria-labelledby={`${props.id}-h`}>
        <h2 class="akq-h" id={`${props.id}-h`} tabindex="-1">
          <span class="akv-q u-sr">{props.heading}</span>
        </h2>
        <div class="akq-b">
          <div class="nip capr capr-done" data-part={str(props.part.id)} data-kind="card_answered" data-terms={state()} data-waiting={terms() ? undefined : ""}>
            <div class="akv-dec">{props.decided}</div>
            <Facts facts={answeredRows(terms(), shareChoiceOf(props.part) ?? "decline", settled()).map((f) => ({ ...f, tone: "normal" as const }))} label={t("asks.share.theLink")} />
          </div>
        </div>
      </section>
    </Show>
  );
}
