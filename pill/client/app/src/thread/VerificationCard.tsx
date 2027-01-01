// Antigravity's account must be verified before Google serves it (`turnFailure`'s `verification`), said over the composer
// with the way out beside it, as a thread with no model is (`NoModel`): verify the account at Google, sign Antigravity in
// again, then send the message that failed once more. One step at a time, its one action first (`verifyStep`). The turn's
// own notice says why in Google's words, so the card does not say it again.
//
// The sign-in is the one Settings runs (`startSignIn`), its return caught where the app catches one; where it can't be, or
// no account of the hub's is there to sign in, Settings goes on with it.

import { Match, Show, Switch, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { go, settingsAt } from "../route";
import { send, useRows } from "../sync";
import { plainWords } from "../shell/refusals";
import { Ic, str } from "../ui";
import { links, startSignIn } from "../settings/Auth";
import { accountCapture, captureOffered, openCaught, opensHere, pageOpened } from "../settings/accountCapture";
import { openPage } from "../settings/oauthCapture";
import { antigravityPooled, signInOf } from "../settings/harnessAuth";
import { routingRead } from "../settings/sourcesOn";
import { buildResendCommand, messageThatOpened, sendResume } from "./moveResume";
import { useParked } from "./parked";
import { droppedHere } from "./pending";
import { useSharedRows } from "./sharedRows";
import { holdSignIn } from "./signInHold";
import type { Turn } from "./blocks";
import { cardDone, heldVerification, markCard, reconnectedSince, verificationOverAt, verifyStep } from "./verification";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/thread";
import "../i18n/catalogs/en/threadBoot";
import "../design/thread-tools.css";

/** Google's own page for Antigravity: where the account is looked at with no address of its own to open. */
const ANTIGRAVITY_SITE = "https://antigravity.google.com";
const PROVIDER = "google-antigravity";

/**
 * `turn`: the failed turn. `turns`: the thread's, for the message that opened it. `waits`: the hub holds that message and
 * runs it again itself once the account is signed in (`heldFailed`). `onSent`: the message sent again is on its way.
 */
export default function VerificationCard(props: {
  thread: string;
  turn: Extract<Turn, { kind: "ag" }>;
  turns: readonly Turn[];
  waits: boolean;
  project: string | null;
  onSent: () => void;
  onGone: () => void;
}): JSX.Element {
  const accounts = useSharedRows("account").rows;
  const signIns = useRows("sign_in", () => ({ kind: "sign_in" }));
  const workspace = useRows("workspace", () => ({ kind: "workspace" }));
  const roles = useSharedRows("role").rows;
  const card = () => `${props.thread}:${props.turn.ended ?? props.turn.key}`;
  const done = () => cardDone(card());
  // On an account of a pool's (pill-router's), none of this is the member's to do: the hub moves on to another. Nor is
  // anything drawn before the workspace says how its turns run.
  const pooled = createMemo(() => !workspace().length || antigravityPooled(accounts(), routingRead(workspace()[0]?.routing)));
  const account = () => str(signInOf("antigravity", accounts())?.name);
  const held = () => heldVerification(props.thread);
  const [starting, setStarting] = createSignal(false, { ownedWrite: true });
  const [signingIn, setSigningIn] = createSignal(false, { ownedWrite: true });
  const [sending, setSending] = createSignal(false, { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const reconnected = createMemo(() => reconnectedSince(props.turn.end, account(), signIns(), done().reconnectAt, verificationOverAt(props.thread)));
  const step = createMemo(() => verifyStep({ href: !!held(), opened: !!done().opened, signingIn: signingIn(), reconnected: reconnected() }));

  const link = () => (account() ? links()[account()]?.link : undefined);
  const capture = createMemo(() => accountCapture(account(), link()));
  const ended = () => !starting() && capture().phase === "ended";
  holdSignIn({ account, signingIn, starting, stop: () => setSigningIn(false), step, dismissed: () => !!done().dismissed, pooled, ended, parked: useParked() });
  const finishInSettings = () => go(settingsAt("models", "provider", account()));
  const reconnect = async () => {
    const name = account();
    markCard(card(), { reconnectAt: Date.now() });
    if (!name) return go(settingsAt("models", "antigravity"));
    if (!captureOffered()) {
      finishInSettings();
      const said = await startSignIn(name, undefined, PROVIDER);
      return void (said && setWhy(said));
    }
    setWhy("");
    setStarting(true);
    setSigningIn(true);
    const said = await startSignIn(name, undefined, PROVIDER);
    setStarting(false);
    if (!said) return;
    setSigningIn(false);
    setWhy(said);
  };
  const openSignIn = (e: MouseEvent, page: string) => {
    if (!opensHere(page)) return pageOpened(account());
    // A phone's app opens it over itself, listening; one that can't after all opens it as the link does.
    e.preventDefault();
    void openCaught(account(), page).then((ok) => ok || openPage(page));
  };
  const dismiss = () => {
    markCard(card(), { dismissed: true });
    props.onGone();
  };
  // What Retry sends: the member's message the turn failed on, and none while the hub is to run it again itself.
  const failedOn = createMemo(() => (props.waits ? null : messageThatOpened(props.turns, props.turn)));
  const retry = async () => {
    const last = failedOn();
    if (sending() || !last) return;
    // Sent, its turn takes this card's place before the answer is read: what is needed then is held now.
    const [failed, onSent] = [card(), props.onSent];
    setWhy("");
    setSending(true);
    const cmd = buildResendCommand(props.thread, last, props.project, (id) => roles().find((r: Row) => r.id === id));
    const { ok, reason } = await sendResume(cmd, { send, droppedHere });
    setSending(false);
    if (!ok) return void setWhy(plainWords(reason, t("threadBoot.attach.notSent")));
    markCard(failed, { dismissed: true });
    onSent();
  };

  /** Nothing here can catch the sign-in's return: its page in Settings takes the address it lands on. */
  const byHand = () => !starting() && (capture().phase === "paste" || capture().phase === "off");
  const title = () => {
    switch (step()) {
      case "verify":
        return t("thread.verify.step.verify");
      case "lapsed":
        return t("thread.verify.step.lapsed");
      case "return":
        return t("thread.verify.step.back");
      case "signin":
        return ended() ? t("thread.verify.step.ended") : t("thread.verify.step.signIn");
      default:
        return t("thread.verify.step.done");
    }
  };
  /** What went wrong, if anything did: said in the fault's colour. */
  const fault = () => why() || (step() === "signin" ? capture().why : "");
  const line = () => fault() || (step() !== "signin" ? "" : byHand() ? t("thread.verify.byHand") : capture().word);
  const reconnectButton = (primary: boolean) => (
    <button type="button" class={primary ? "u-btn pri" : "u-btn"} aria-label={t("thread.verify.reconnectName")} disabled={starting()} onClick={() => void reconnect()}>
      {t("thread.verify.reconnect")}
    </button>
  );
  const verifyLink = (href: string, words: string, primary: boolean) => (
    <a class={primary ? "u-btn pri" : "u-btn"} href={href} target="_blank" rel="noopener noreferrer" onClick={() => markCard(card(), { opened: true })}>
      {words}
    </a>
  );
  return (
    <Show when={!pooled() && !done().dismissed}>
      <section class="th-verify u-kit u-on-panel" role="region" aria-label={t("thread.verify.region")} data-step={step()}>
        {/* How it stands is told as it changes, title and line; the controls are beside it, never in the live region. */}
        <div class="th-verify-w" role="status">
          <b>{title()}</b>
          <p data-bad={fault() ? "" : undefined}>{line()}</p>
        </div>
        <div class="th-verify-a">
          <Switch>
            <Match when={step() === "verify"}>
              {verifyLink(held()?.href ?? "", t("thread.verify.complete"), true)}
              {reconnectButton(false)}
            </Match>
            <Match when={step() === "lapsed"}>
              {reconnectButton(true)}
              <a class="u-btn" href={ANTIGRAVITY_SITE} target="_blank" rel="noopener noreferrer">
                {t("thread.verify.openSite")}
              </a>
            </Match>
            <Match when={step() === "return"}>
              {reconnectButton(true)}
              <Show when={held()}>{(v) => verifyLink(v().href, t("thread.verify.again"), false)}</Show>
            </Match>
            <Match when={step() === "signin"}>
              <Switch
                fallback={
                  <Show
                    when={!starting() && link()}
                    fallback={
                      <button type="button" class="u-btn pri" disabled>
                        {t("thread.verify.openGoogle")}
                      </button>
                    }
                  >
                    {(page) => (
                      <a class="u-btn pri" href={page()} target="_blank" rel="noopener noreferrer" onClick={(e) => openSignIn(e, page())}>
                        {t("thread.verify.openGoogle")}
                      </a>
                    )}
                  </Show>
                }
              >
                <Match when={ended()}>
                  <button type="button" class="u-btn pri" onClick={() => void reconnect()}>
                    {t("thread.verify.tryAgain")}
                  </button>
                </Match>
                <Match when={capture().phase === "finishing"}>{null}</Match>
              </Switch>
              {/* Nothing here can catch its return: its page in Settings takes the address it lands on. */}
              <Show when={byHand() || (!starting() && capture().help)}>
                <button type="button" class="u-btn" onClick={finishInSettings}>
                  {t("thread.verify.finish")}
                </button>
              </Show>
            </Match>
            {/* Nothing of the member's own to send again (a channel's message, a routine's), or the hub does: no Retry. */}
            <Match when={step() === "retry" && failedOn()}>
              <button type="button" class="u-btn pri" disabled={sending()} onClick={() => void retry()}>
                {t("thread.verify.retry")}
              </button>
            </Match>
          </Switch>
        </div>
        <button type="button" class="ib th-verify-x" aria-label={t("thread.verify.dismiss")} title={t("thread.verify.dismiss")} onClick={dismiss}>
          <Ic i="i-x" class="ic s" />
        </button>
      </section>
    </Show>
  );
}
