// A share's approval (`cardApproval.ts`): an agent wants a card out as a public pill.link. Its link's terms as rows, the
// password the member may set for it right here, and the answers. One component for the ask's page in Inbox, its card in
// a thread, and the In-app chat (`chat/ChatApproval.tsx`), while it is open; answered, it reads as any choice does.
//
// The password lives in this component alone while it is typed: never held (`held.ts`), never kept on the device, never
// in an `ask.answer`. With one, Allow goes by `cards.approve`; without, every button is a plain answer.

import { For, Show, createEffect, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { approveShare, shareTerms } from "../chat/cardsData";
import { passwordTrouble } from "../chat/cards";
import { lineDown, status } from "../sync";
import { Btn, Field, toast } from "../kit";
import { str } from "../ui";
import { plainWords } from "../shell/refusals";
import type { BeforeSend } from "./AskCard";
import { Facts, answerOnce } from "./PreflightApprovalPart";
import { TERMS_AGAIN, alwaysLabel, answerNotes, guarded, maybeYet, noTerms, offersAlways, shareDone, shareHeading, termRows, waitingRows } from "./cardApproval";
import type { ShareChoice, ShareTerms } from "./cardApproval";
import { expectRev } from "./expect";
import { refusedAsRewritten } from "./held";
import { REWRITTEN, isRewrittenRefusal } from "./refusal";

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
  const [busy, setBusy] = createSignal<ShareChoice | "">("", { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const [tries, setTries] = createSignal(0);
  let read = "";
  createEffect(
    // One key of primitives: the line's status said again reads nothing.
    () => `${askId()} ${status()?.line === "open" ? 1 : 0} ${tries()}`,
    (key) => {
      const ask = key.split(" ")[0]!;
      if (ask !== read) {
        // Another ask in this place: nothing of the one before it, its password above all.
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
            setState("ready");
          },
          (e: unknown) => {
            if (left) return;
            if (lineDown(e)) return void setAway(true);
            const reason = String((e as Error)?.message ?? e);
            // Raised a moment ago, its terms not kept yet: asked again before it is taken to have none.
            const wait = maybeYet(reason) ? TERMS_AGAIN[nth] : undefined;
            if (wait !== undefined) again = setTimeout(() => look(nth + 1), wait);
            else setState(noTerms(reason) ? "none" : "failed");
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
    () => !!terms() || (state() === "loading" && !away()),
    (told) => {
      props.onTerms?.(told);
    },
  );
  createEffect(state, (now) => {
    if (now !== "loading") props.onLoad?.();
  });
  const trouble = () => passwordTrouble(password());
  /** Whether a yes can go now: the terms read (or none to read), and no password too short. */
  const canAllow = () => busy() === "" && (state() === "ready" || state() === "none") && !trouble();
  // An answer is drawn before the hub takes it, which takes this off the screen: a refusal is then said in a toast.
  let gone = false;
  onCleanup(() => (gone = true));

  const act = async (choice: ShareChoice, e: Event) => {
    if (busy()) return;
    if (props.beforeSend && !props.beforeSend(e)) return;
    const yes = choice === "allow_once" || choice === "always" ? choice : null;
    if (yes && !canAllow()) return;
    const given = yes && state() === "ready" ? password() : "";
    const told = props.onAnswer;
    told?.(shareDone(choice, !!given, terms()?.alreadyPublic));
    setBusy(choice);
    setWhy("");
    let refused = "";
    if (yes && given) {
      try {
        await approveShare({ ask: askId(), choice: yes, password: given, ...expectRev(askId(), pid()) });
        setPassword("");
      } catch (err) {
        const reason = String((err as Error)?.message || "");
        // Rewritten since it was read: said so, and the next press goes with the part as it is now (as `answerOnce`).
        if (isRewrittenRefusal(reason)) refusedAsRewritten(askId(), pid(), REWRITTEN);
        refused = isRewrittenRefusal(reason) ? REWRITTEN : lineDown(err) ? "Offline: try again" : plainWords(reason, "Not sent") || "Not sent";
      }
    } else refused = await answerOnce(askId(), pid(), { kind: "chosen", options: [choice] });
    setBusy("");
    setWhy(refused);
    if (!refused) return;
    told?.("");
    if (gone) toast(refused);
  };
  const inProject = () => !!str(props.ask.project);
  /** What an answer does past its button's words. None for an ask that is only shaped as a share's: its own words say. */
  const notes = () => (state() === "none" ? [] : answerNotes(terms(), offersAlways(props.part), inProject()));
  const Act = (p: { choice: ShareChoice; pri?: boolean; children: JSX.Element }) => (
    <Btn
      kind={p.pri ? "pri" : undefined}
      aria-busy={busy() === p.choice ? "true" : undefined}
      aria-describedby={notes().some((n) => n.choice === p.choice) ? `${id}-${p.choice}` : undefined}
      disabled={p.choice === "allow_once" || p.choice === "always" ? !canAllow() : busy() !== ""}
      onClick={(e) => void act(p.choice, e)}
    >
      {p.children}
    </Btn>
  );

  // The hub's own title over it; until it is read, a question true of a new link and of one out already, never the ask's
  // title, which its asker can rewrite.
  const heading = () => {
    const t = terms();
    if (t?.title) return shareHeading(t);
    return state() === "loading" || state() === "failed" ? "Approve a public link?" : str(props.ask.title);
  };
  const rows = () => {
    const t = terms();
    return t ? termRows(t, password(), props.headed) : state() === "loading" && !away() ? waitingRows(props.headed) : [];
  };
  const form = () => (
    <div
      class={{ nip: true, capr: true, "nip-inl": !!props.inline, "u-on-panel": !!props.inline }}
      data-part={pid()}
      data-kind="card_approval"
      data-terms={state()}
      role="group"
      aria-labelledby={props.headed ? `${id}-h` : undefined}
      // In the chat's live log: its terms change as a password is typed, and are not read out each time.
      aria-live="off"
      onKeyDown={(e) => {
        // Enter in the password's field allows it once, with that password: never with none.
        if (e.key !== "Enter" || e.isComposing || e.repeat || !(e.target instanceof HTMLInputElement) || !password() || !canAllow()) return;
        e.preventDefault();
        void act("allow_once", e);
      }}
    >
      <Facts facts={rows().map((f) => ({ ...f, tone: "normal" as const }))} label="The link" />
      <Show when={state() === "failed"}>
        <p class="nip-why" role="alert">
          Couldn't load the link's terms{" "}
          <button type="button" class="lk" onClick={() => setTries((n) => n + 1)}>
            Try again
          </button>
        </p>
      </Show>
      <Show when={state() === "loading" || state() === "ready"}>
        <Field
          label={terms()?.by ? "Replace password" : "Set a password"}
          type="password"
          reveal={{ on: shown(), set: setShown }}
          value={password()}
          onInput={setPassword}
          hint="Optional · 6 characters or more"
          error={trouble()}
          disabled={busy() !== "" || state() !== "ready"}
        />
      </Show>
      <Show when={state() === "loading" || (state() === "ready" && (!!terms() || props.headed))}>
        <p class="iac-share-note capr-who">
          <span>Anyone with the link{guarded(terms(), password()) ? " and password" : ""} can open it</span>
          <span class="capr-e2e">
            <span class="capr-dot">{" · "}</span>not end-to-end encrypted
          </span>
        </p>
      </Show>
      <Show when={notes().length}>
        <dl class="capr-does" aria-label="What each answer does">
          <For each={notes()} keyed={(n) => n.choice}>
            {(n) => (
              <div>
                <dt>{n().label}</dt>
                <dd id={`${id}-${n().choice}`}>{n().value}</dd>
              </div>
            )}
          </For>
        </dl>
      </Show>
      <div class="nip-acts" data-n={offersAlways(props.part) ? 4 : 3}>
        <Act choice="allow_once" pri>
          Allow once
        </Act>
        <Show when={offersAlways(props.part)}>
          <Act choice="always">{alwaysLabel(inProject())}</Act>
        </Show>
        <Act choice="in_app_only">Keep in-app</Act>
        <Act choice="decline">Decline</Act>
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
