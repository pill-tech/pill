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
import { CARD_PASSWORD_LEAST, isYes, optionNote, passwordTrouble, shareAnswered, shareDoneRows, shareDoneWord, shareHandled, shareOptions, shareRefusal, shareRows } from "./cardShareWords";
import { vaultRefusal } from "./vaultWords";
import { expiresWords } from "./words";

/** The card's title as one line of what is seen: nothing hidden in it turns the page's words around it. Who asked is said
 *  so too: a thread's title, which its agent may word. */
const titleOf = (card: Pick<CardApprovalSpec, "title">): string => assistantNameOf(card.title) ?? "Untitled card";

export function CardApproveForm(props: {
  spec: SecretIntakeSpec;
  card: CardApprovalSpec;
  now: number;
  send: (answer: CardShareAnswer) => Promise<SecretIntakeKept>;
  /** What was kept, and the terms it was answered on: as the hub last said them. */
  onDone: (kept: SecretIntakeKept, card: CardApprovalSpec) => void;
  /** The link is good no more: why, in a title's words. */
  onOver: (word: string) => void;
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
  const [typed, setTyped] = createSignal(false);
  const [why, setWhy] = createSignal("");
  /** What went wrong with an answer, not with its password: under the buttons. */
  const [failed, setFailed] = createSignal("");
  let note: HTMLParagraphElement | undefined;
  /** Said under the last answer, which a phone holds under its fold: brought into view, the answers left where they are. */
  const fail = (words: string) => {
    setFailed(words);
    requestAnimationFrame(() => note?.scrollIntoView({ block: "nearest" }));
  };
  // A password was sent and not taken: it left its field, so the next yes would go without one. Asked for again first.
  let lost = false;
  const options = () => shareOptions(card());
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
      setWhy("Type it again, or press again for no password");
      return void field?.focus();
    }
    // Out of the field as the press is taken, a no's too: a refusal asks for it again, never keeps it.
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
      lost = guarded;
      if (!(e instanceof SecretIntakeError) || !e.refused) {
        // It may have gone, its answer alone lost: said as neither.
        return void fail("No answer from your hub. Check Pill, or try again");
      }
      const wait = vaultRefusal(e.message);
      if (wait.why === "wait") return void fail(wait.words);
      if (!e.spec?.card) {
        // Good no more with time left on it: the share was answered or withdrawn elsewhere, which spends its link.
        const spent = /expired/i.test(e.message);
        return props.onOver(shareHandled(e.message) || (spent && Date.now() < props.spec.expires_at) ? "Already handled" : spent ? "Link expired" : "Link refused");
      }
      setCard(e.spec.card);
      const said = shareRefusal(e.message);
      if (guarded && /character|spaces/.test(said)) {
        setWhy(said);
        field?.focus();
      } else fail(said);
    }
  };

  return (
    <section class="vf-card cs u-on-panel" data-state="form" data-mode="card_approve" aria-labelledby="vf-h">
      <h1 class="vf-t" id="vf-h">
        <span>{card().already_public ? `Change the public link of \u201c${titleOf(card())}\u201d?` : `Share \u201c${titleOf(card())}\u201d as a public link?`}</span>
      </h1>
      <dl class="cs-kv" aria-label="The link">
        <For each={shareRows(card(), typed())} keyed={(r) => r[0]}>
          {(r) => (
            <div>
              <dt>{r()[0]}</dt>
              <dd>{r()[1]}</dd>
            </div>
          )}
        </For>
        <Show when={assistantNameOf(props.spec.requester)}>
          <div>
            <dt>Asked by</dt>
            <dd>{assistantNameOf(props.spec.requester)}</dd>
          </div>
        </Show>
        <div>
          <dt>This page</dt>
          <dd class="vf-num">{expiresWords(props.spec.expires_at, props.now)}</dd>
        </div>
      </dl>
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
            {card().password ? "Replace password" : "Set a password"}
          </label>
          <span class="cs-opt">Optional · {CARD_PASSWORD_LEAST}+ characters</span>
          <CoveredLine
            id="cs-password"
            name="password"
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
          <Why id="cs-password-h" why={why()} />
        </div>
        <div class="vf-acts vf-send cs-acts">
          <Show when={first()}>
            {(o) => (
              <button type="submit" class="u-btn pri wide vpf-pri" data-choice="allow_once" aria-disabled={busy() ? "true" : undefined} aria-busy={busy() === "allow_once" ? "true" : undefined}>
                <span>{busy() === "allow_once" ? "Allowing" : o().label}</span>
              </button>
            )}
          </Show>
          <For each={rest()} keyed={(o) => o.id}>
            {(o) => (
              <button type="button" class="u-btn wide cs-act" data-choice={o().id} aria-disabled={busy() ? "true" : undefined} aria-busy={busy() === o().id ? "true" : undefined} onClick={() => void answer(o().id)}>
                <span>{busy() === o().id ? "Sending" : o().label}</span>
                <span class="cs-act-n">{optionNote(o().id, card().already_public)}</span>
              </button>
            )}
          </For>
        </div>
        <p class="u-note fault vf-err" role="alert" hidden={!failed()} ref={(x) => (note = x)}>
          <Ic i="i-fault" class="u-ic" />
          <span>{failed()}</span>
        </p>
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
          <dt>Card</dt>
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
