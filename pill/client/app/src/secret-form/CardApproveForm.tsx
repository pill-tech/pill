// The `secrets.pill.link` form for a card's share (PC-2 N3d; wiki `architecture/pill-link-cards/e2ee-channel-approval-n3d`):
// an agent wants a card out as a public pill.link, and the member answers from any browser. The link's terms are the hub's
// own, read as the page opens; the answers are those its ask takes now, *Always* only where it is offered; a password may
// go with a yes, end to end to the hub, never through a chat. A link that is out already says so, and what each no leaves
// of it.
//
// The password lives in its field alone: never in a signal, a store or a log. It is taken once, emptied as the press is
// taken, and emptied when the page goes.

import { For, Show, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { SecretIntakeError } from "@pill/sync/secretIntake";
import type { CardShareAnswer } from "@pill/sync/secretIntake";
import type { CardApprovalSpec, CardShareChoice, SecretIntakeKept, SecretIntakeSpec } from "@pill/sync/frames";
import { assistantNameOf } from "./assistant";
import { Ic } from "./bits";
import { CoveredLine, Why, wipeOf } from "./VaultPassword";
import { CARD_PASSWORD_LEAST, isYes, optionNote, optionWord, passwordRefused, passwordTrouble, shareAnswered, shareDoneRows, shareDoneWord, shareHandled, shareOptions, shareRefusal, shareRows } from "./cardShareWords";
import { say } from "./say";
import { vaultRefusal } from "./vaultWords";
import { expiresWords } from "./words";
import type { LinkEnd } from "./words";

/** The card's title as one line of what is seen: nothing hidden in it turns the page's words around it. Who asked is said
 *  so too: a thread's title, which its agent may word. */
const titleOf = (card: Pick<CardApprovalSpec, "title">): string => assistantNameOf(card.title) ?? say("share.untitled");

export function CardApproveForm(props: {
  spec: SecretIntakeSpec;
  card: CardApprovalSpec;
  now: number;
  send: (answer: CardShareAnswer) => Promise<SecretIntakeKept>;
  /** What was kept, and the terms it was answered on: as the hub last said them. */
  onDone: (kept: SecretIntakeKept, card: CardApprovalSpec) => void;
  /** The link is good no more: why. */
  onOver: (end: LinkEnd) => void;
}): JSX.Element {
  let field: HTMLInputElement | undefined;
  let gone = false;
  onCleanup(() => {
    gone = true;
    wipeOf(field);
  });
  // The terms as the hub last said them: a refusal brings them again.
  const [card, setCard] = createSignal(props.card);
  const [busy, setBusy] = createSignal<CardShareChoice | "">("");
  const [typed, setTyped] = createSignal(false, { ownedWrite: true });
  const [why, setWhy] = createSignal("");
  /** What went wrong with an answer, not with its password: on the same line, which is kept for it over the answers. */
  const [failed, setFailed] = createSignal("");
  /** Said on the line kept over the answers, which stays in view as they scroll under it (card-share.css): the page never
   *  moves for it, so an answer pressed again is the one pressed before. Under the view it is scrolled to, as no answer is
   *  in view then: Enter in the field, in a window too short for both. */
  const fail = (words: string) => {
    setFailed(words);
    requestAnimationFrame(() => {
      const line = document.getElementById("cs-password-h");
      if (line && line.getBoundingClientRect().bottom > innerHeight) line.scrollIntoView({ block: "nearest" });
    });
  };
  // A password left its field with an answer that was not taken, a no's too: the next yes would go without one. Asked for
  // again first.
  let lost = false;
  const options = () => shareOptions(card());
  /** The link's terms, with a password typed or without. Drawn as both, one unseen (card-share.css). */
  const Terms = (p: { typed: boolean; unseen?: boolean }): JSX.Element => (
    <dl class="cs-kv" aria-label={p.unseen ? undefined : say("share.theLink")} aria-hidden={p.unseen ? "true" : undefined}>
      <For each={shareRows(card(), p.typed)} keyed={(r) => r[0]}>
        {(r) => (
          <div>
            <dt>{r()[0]}</dt>
            <dd>{r()[1]}</dd>
          </div>
        )}
      </For>
      <Show when={assistantNameOf(props.spec.requester)}>
        <div>
          <dt>{say("row.askedBy")}</dt>
          <dd>{assistantNameOf(props.spec.requester)}</dd>
        </div>
      </Show>
      <div>
        <dt>{say("share.thisPage")}</dt>
        <dd class="vf-num">{expiresWords(props.spec.expires_at, props.now)}</dd>
      </div>
    </dl>
  );
  const first = () => options().find((o) => o.id === "allow_once");
  const rest = () => options().filter((o) => o.id !== "allow_once");

  const answer = async (choice: CardShareChoice) => {
    if (busy()) return;
    setFailed("");
    const yes = isYes(choice);
    let password = yes ? (field?.value ?? "") : "";
    const trouble = passwordTrouble(password);
    if (trouble) {
      setWhy(trouble);
      return void field?.focus();
    }
    if (yes && !password && lost) {
      lost = false;
      setWhy(say("share.typeAgain"));
      return void field?.focus();
    }
    // Out of the field as the press is taken, a no's too: a refusal asks for it again, never keeps it.
    const emptied = !!field?.value;
    wipeOf(field);
    setWhy("");
    setBusy(choice);
    const guarded = !!password;
    try {
      const sent = props.send({ choice, ...(guarded ? { password } : {}) });
      password = "";
      const kept = await sent;
      if (!gone) props.onDone(kept, card());
    } catch (e) {
      if (gone) return;
      setBusy("");
      lost ||= emptied;
      if (!(e instanceof SecretIntakeError) || !e.refused) {
        // It may have gone, its answer alone lost: said as neither.
        return void fail(say("noAnswer"));
      }
      const no = vaultRefusal(e.message);
      if (no.why === "wait") return void fail(no.words);
      if (no.why === "unread") {
        // Its link is as good as it was. Said of the answer pressed, by the name it was pressed under, as a no not taken
        // never reads as one that was; and nothing of the card's link, which may be out already.
        const pressed = optionWord(options().find((o) => o.id === choice)?.label ?? "");
        // The terms may have come with it.
        if (e.spec?.card) setCard(e.spec.card);
        if (!guarded) return void fail(say("share.refusal.answerNotSent", { answer: pressed }));
        // The password went with it: said under its emptied field, to be typed again.
        setWhy(say("notSentAgain"));
        return void field?.focus();
      }
      if (!e.spec?.card) {
        // Good no more with time left on it: the share was answered or withdrawn elsewhere, which spends its link.
        const spent = /expired/i.test(e.message);
        return props.onOver(shareHandled(e.message) || (spent && Date.now() < props.spec.expires_at) ? { over: "handled" } : spent ? { over: "expired" } : { word: say("fault.refused") });
      }
      setCard(e.spec.card);
      const said = shareRefusal(e.message);
      if (guarded && passwordRefused(e.message)) {
        setWhy(said);
        field?.focus();
      } else fail(said);
    }
  };

  return (
    <section class="vf-card cs u-on-panel" data-state="form" data-mode="card_approve" aria-labelledby="vf-h">
      <h1 class="vf-t" id="vf-h">
        <span>{say(card().already_public ? "share.changeTitle" : "share.title", { title: titleOf(card()) })}</span>
      </h1>
      <div class="cs-terms">
        <Terms typed={!typed()} unseen />
        <Terms typed={typed()} />
      </div>
      <form
        class="vf-form cs-form"
        novalidate
        autocomplete="off"
        onSubmit={(e) => {
          e.preventDefault();
          void answer("allow_once");
        }}
      >
        <div class="vpf cs-pw">
          <label class="vpf-l" for="cs-password">
            {say(card().password ? "share.replacePassword" : "share.passwordNew")}
          </label>
          <span class="cs-opt">{say("share.passwordRule", { n: String(CARD_PASSWORD_LEAST) })}</span>
          <CoveredLine
            id="cs-password"
            name={say("share.password.named")}
            busy={!!busy()}
            fault={!!why()}
            describedBy="cs-password-h"
            ref={(x) => (field = x)}
            onFilled={(on) => {
              // Said in the terms once it is one the link can have: never while it is too short to be.
              setTyped(on && !passwordTrouble(field?.value ?? ""));
              if (on) setWhy("");
            }}
            onLeave={() => field?.value && setWhy(passwordTrouble(field.value))}
            onEnter={() => field?.value && void answer("allow_once")}
          />
        </div>
        <Why id="cs-password-h" why={why() || failed()} />
        <div class="vf-acts vf-send cs-acts">
          <Show when={first()}>
            {(o) => (
              <button type="submit" class="u-btn pri wide vpf-pri" data-choice="allow_once" aria-disabled={busy() ? "true" : undefined} aria-busy={busy() === "allow_once" ? "true" : undefined}>
                <span>{busy() === "allow_once" ? say("share.allowing") : optionWord(o().label)}</span>
              </button>
            )}
          </Show>
          <For each={rest()} keyed={(o) => o.id}>
            {(o) => (
              <button type="button" class="u-btn wide cs-act" data-choice={o().id} aria-disabled={busy() ? "true" : undefined} aria-busy={busy() === o().id ? "true" : undefined} onClick={() => void answer(o().id)}>
                <span>{busy() === o().id ? say("sending") : optionWord(o().label)}</span>
                <span class="cs-act-n">{optionNote(o().id, card().already_public)}</span>
              </button>
            )}
          </For>
        </div>
      </form>
    </section>
  );
}

/** What came of it: the answer, and what it left of the link. */
export function CardApproveDone(props: { kept: SecretIntakeKept; alreadyPublic?: boolean; always?: string }): JSX.Element {
  const got = () => shareAnswered(props.kept);
  const no = () => got().choice === "decline";
  return (
    <section class="vf-card cs u-on-panel" data-state="done" data-mode="card_approve" data-choice={got().choice} aria-labelledby="vf-h" tabindex="-1" ref={(el) => requestAnimationFrame(() => el.isConnected && el.focus({ preventScroll: true }))}>
      <div class="vf-done-mk" data-tone={no() ? "quiet" : undefined} aria-hidden="true">
        <Ic i={no() ? "i-x" : "i-check"} class="u-ic" />
      </div>
      <h1 class="vf-t" id="vf-h">
        {shareDoneWord(got().choice, props.always)}
      </h1>
      <dl class="cs-kv">
        <div>
          <dt>{say("share.card")}</dt>
          <dd>{titleOf({ title: props.kept.label ?? "" })}</dd>
        </div>
        <For each={shareDoneRows(got().choice, got().password, !!props.alreadyPublic)} keyed={(r) => r[0]}>
          {(r) => (
            <div>
              <dt>{r()[0]}</dt>
              <dd>{r()[1]}</dd>
            </div>
          )}
        </For>
      </dl>
    </section>
  );
}
