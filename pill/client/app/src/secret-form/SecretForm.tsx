// The `pill.link/secret` form (wiki `security/native-vault-cards-and-secret-forms` 1.2 and 3.3, VC-3): opened from a
// secret intake link an agent sent on a channel or in a thread. The page needs no hub of its own and no sign-in: the
// link names the hub (`?relay=&hub=` after the relay's redirect) and carries its key and a one-time token in the
// fragment (`#k=&t=`), which `main.tsx` takes out of the address before this is drawn. A relay other than pill.link is
// shown and confirmed before anything is dialled. The hub says what it asks for (`get_spec`); the member fills the
// typed fields and sends them once (`submit`), end to end; the fields are emptied as the press is taken, and the page
// says where it was sent, with the card's brand and last four alone.
//
// The band at its head says where the secret goes: to the assistant, by the name and picture its hub gives (`./assistant`;
// no picture, no mark), or to the hub by its id where none is named (an older hub, or a hub not asked yet). Anyone can run
// a hub, and the assistant's name, the title, words and requester are all its own, so what the page itself knows, the
// hub's id (checked against its key), stands in the band in every state; its requester is marked as the hub's; the page
// says "sent", never "saved", and pill.dev's own mark keeps to the foot.
//
// The same page takes the Vault password (VP-2), as the hub's spec says (`mode`): to unlock one item for one request
// (`VaultUnlockForm.tsx`), or to set it for the first time (`VaultPasswordSetupForm.tsx`). And it answers a card's share
// (PC-2 N3d, `CardApproveForm.tsx`), where nothing need be typed at all.
//
// Nothing is kept on the device: no storage, no outbox, no log. A reload finds no link (it left the address), and says
// so; the token is good once.

import { Show, createSignal, onCleanup, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { buildPayload, cardMetaOf, expiryText, fieldSpecsOf, kindOf } from "@pill/sync/vault";
import type { SecretKind, SecretPayload } from "@pill/sync/vault";
import { SecretIntakeError, SecretLinkError, getSecretSpec, secretRelayToConfirm, submitCardShare, submitSecret, submitVaultPasswordSetup, submitVaultUnlock, verifiedSecretLink } from "@pill/sync/secretIntake";
import type { CardShareAnswer, SecretLink, VaultUnlockWith } from "@pill/sync/secretIntake";
import type { SecretIntakeKept, SecretIntakeSpec } from "@pill/sync/frames";
import { Ic, LOCKUP } from "./bits";
import { shortHub } from "../home/relayLink";
import type { SecretLinkParts } from "../home/relayLink";
import { TypedSecretFields } from "./TypedSecretFields";
import type { TypedSecretHandle } from "./TypedSecretFields";
import { assistantNameOf, assistantOf } from "./assistant";
import type { FormAssistant } from "./assistant";
import { CardApproveDone, CardApproveForm } from "./CardApproveForm";
import { shareHandled } from "./cardShareWords";
import { VaultPasswordSetupForm } from "./VaultPasswordSetupForm";
import { VaultUnlockDone, VaultUnlockForm } from "./VaultUnlockForm";
import { say, saySync } from "./say";
import { vaultRefusal } from "./vaultWords";
import { OVER, addWord, cardWords, expiresWords, kindWord, sendWord } from "./words";
import type { LinkEnd, Over } from "./words";

/** How the form reaches the hub: the real line, or a stand-in (the lab). */
export interface Intake {
  spec(link: SecretLink): Promise<SecretIntakeSpec>;
  submit(link: SecretLink, body: { label?: string; payload: SecretPayload }): Promise<SecretIntakeKept>;
  unlock?(link: SecretLink, how: VaultUnlockWith): Promise<SecretIntakeKept>;
  setUp?(link: SecretLink, password: string): Promise<{ recoveryKey: string }>;
  share?(link: SecretLink, answer: CardShareAnswer): Promise<SecretIntakeKept>;
}
const LIVE: Required<Intake> = { spec: (l) => getSecretSpec(l), submit: (l, b) => submitSecret(l, b), unlock: (l, how) => submitVaultUnlock(l, how), setUp: (l, password) => submitVaultPasswordSetup(l, password), share: (l, answer) => submitCardShare(l, answer) };

type State =
  | { at: "confirm"; relay: string }
  | { at: "loading" }
  | { at: "form"; spec: SecretIntakeSpec }
  /** `to`: the assistant it went to, where the form starts as sent (the lab); else the form's own, kept from its spec. */
  | { at: "done"; kept: SecretIntakeKept; mode?: "vault_unlock" | "card_approve"; alreadyPublic?: boolean; always?: string; to?: Pick<SecretIntakeSpec, "assistant_name" | "assistant_picture"> }
  | Fault;
/** What a link came to: over with nothing gone wrong (`OVER`, its words and its quiet mark), or what went wrong, in words. */
type Fault = { at: "fault"; retry: boolean } & LinkEnd;

/** What a failure is said as: short, a title's. */
export function faultOf(e: unknown): Fault {
  const wrong = (word: string, retry = false): Fault => ({ at: "fault", word, retry });
  const over = (end: Over): Fault => ({ at: "fault", over: end, retry: false });
  if (e instanceof SecretLinkError) return wrong(saySync(e.message));
  if (e instanceof SecretIntakeError) {
    if (!e.refused) return wrong(say("fault.unreachable"), true);
    const m = e.message.toLowerCase();
    // A card's share, answered or withdrawn since its link was sent.
    if (shareHandled(m)) return over("handled");
    // Told to unlock in the app alone since the link was sent.
    const no = vaultRefusal(m);
    if (no.why === "app") return wrong(no.words);
    // Too many tries from here, none of them this link's: it is as good as it was.
    if (no.why === "wait") return wrong(no.words, true);
    // Not read just then, too many forms open, or sent too slowly, and nothing tried: it is as good as it was too.
    if (no.why === "unread") return wrong(say("fault.notRead"), true);
    // The hub says one thing of both (`secret_intake.rs`, `EXPIRED`): a link pressed again once answered never reads as late.
    if (/expired or was used/.test(m)) return over("expiredOrUsed");
    if (m.includes("expired")) return over("expired");
    if (m.includes("used") || m.includes("burn")) return over("used");
    if (m.includes("another hub") || m.includes("key")) return wrong(say("fault.otherHub"));
    // The hub's own words are never a title: a refusal is said in the form's.
    return wrong(say("fault.refused"));
  }
  return wrong(say("fault.unreachable"), true);
}

/**
 * Whether the window is a phone's width, now and whenever it crosses it: a page turned, resized or zoomed after it opened is
 * laid out as one opened so. `told` hears it at once and at each turn. For the page's whole life: never let go of.
 */
export function narrowWindow(told?: (narrow: boolean) => void): () => boolean {
  const query = matchMedia("(max-width: 600px)");
  const [narrow, setNarrow] = createSignal(query.matches);
  told?.(query.matches);
  query.addEventListener("change", (e) => {
    setNarrow(e.matches);
    told?.(e.matches);
  });
  return narrow;
}

export interface SecretFormProps {
  /** The link's parts, taken out of the address already; null when the page was opened with none (a reload). */
  parts: SecretLinkParts | null;
  mode: "ink" | "paper";
  phone: boolean;
  intake?: Intake;
  /** Where the form starts (the lab): left out, it dials as the link says. */
  start?: State;
}

export function SecretForm(props: SecretFormProps): JSX.Element {
  const intake = props.intake ?? LIVE;
  let link: SecretLink | null = null;
  const [state, setState] = createSignal<State>({ at: "loading" });
  const [busy, setBusy] = createSignal(false);
  const [err, setErr] = createSignal("");
  const [filled, setFilled] = createSignal(false, { ownedWrite: true });
  const [label, setLabel] = createSignal("");
  // The hub the secret is sealed to, as the link names it (checked against its key first): at the head of every state.
  // Null until the link is read; no id when the page was served by the hub itself.
  const [hub, setHub] = createSignal<{ id: string } | null>(props.start ? { id: "abcdefghijklmnopqrstuvwxyz234567" } : null);
  // The assistant its hub names, from the spec on: kept as the secret is sent, so what it went to is what it was sent to.
  const [assistant, setAssistant] = createSignal<FormAssistant>(assistantOf(undefined));
  // The hub asked for the Vault password: the page is drawn for it until it goes, what ends it (a fault, done) included.
  const [vault, setVault] = createSignal(false);
  const ofVault = (spec: SecretIntakeSpec) => spec.mode === "vault_unlock" || spec.mode === "vault_password_setup";
  // The hub asked whether a card may be shared: the band says who asks, for nothing is sent to be kept.
  const [share, setShare] = createSignal(false);
  const ofShare = (spec: SecretIntakeSpec) => spec.mode === "card_approve";
  // The time, so "14 min left" moves on and turns to Expired; a minute is enough, every 30 s.
  const [now, setNow] = createSignal(Date.now());
  const tick = setInterval(() => setNow(Date.now()), 30_000);
  let fields: TypedSecretHandle | undefined;
  let gone = false;
  onCleanup(() => {
    gone = true;
    clearInterval(tick);
    fields?.wipe();
    link = null;
  });

  const load = async () => {
    if (!link) return;
    setState({ at: "loading" });
    try {
      const spec = await intake.spec(link);
      if (gone) return;
      setLabel(spec.label ?? "");
      setAssistant(assistantOf(spec));
      setVault(ofVault(spec));
      setShare(ofShare(spec));
      setState({ at: "form", spec });
    } catch (e) {
      if (!gone) setState(faultOf(e));
    }
  };

  onSettled(() => {
    if (props.start) {
      const s = props.start;
      if (s.at === "form") {
        setLabel(s.spec.label ?? "");
        setVault(ofVault(s.spec));
        setShare(ofShare(s.spec));
      } else if (s.at === "done" && s.mode) {
        setVault(s.mode === "vault_unlock");
        setShare(s.mode === "card_approve");
      }
      setAssistant(assistantOf(s.at === "form" ? s.spec : s.at === "done" ? s.to : undefined));
      setState(s);
      return;
    }
    if (!props.parts) {
      setState({ at: "fault", word: say("fault.none"), retry: false });
      return;
    }
    const parts = props.parts;
    void (async () => {
      try {
        // Read, then the hub the address names bound to the key the fragment holds: never shown or dialled before.
        link = await verifiedSecretLink(parts);
      } catch (e) {
        if (!gone) setState(faultOf(e));
        return;
      }
      if (gone) return;
      setHub({ id: link.mode === "relay" ? link.hubId : "" });
      const ask = secretRelayToConfirm(link);
      if (ask) {
        setState({ at: "confirm", relay: ask.relay });
        return;
      }
      void load();
    })();
  });

  const kindNow = (): SecretKind => {
    const s = state();
    return s.at === "form" ? kindOf(s.spec.secret_kind) : "generic";
  };
  const customFields = () => {
    const s = state();
    return s.at === "form" ? fieldSpecsOf(s.spec.fields) : [];
  };

  const send = async () => {
    const s = state();
    if (s.at !== "form" || busy()) return;
    const built = buildPayload(kindNow(), fields?.read() ?? {}, customFields());
    // A custom secret whose fields are all optional has none missing to name, and blank it is still nothing to send: the
    // press goes to its first field, and what was said of the last one stays.
    if (built.ok && !filled()) return fields?.focus();
    setErr("");
    if (!built.ok) {
      fields?.show(built.problems);
      return;
    }
    // The values leave the fields as the press is taken: a failure asks for them again, never keeps them.
    fields?.wipe();
    setBusy(true);
    try {
      // The lab's stand-in form has no link: its stand-in intake takes none.
      const kept = await intake.submit(link as SecretLink, { label: label().trim() || undefined, payload: built.payload });
      if (gone) return;
      link = null;
      setState({ at: "done", kept });
    } catch (e) {
      if (gone) return;
      const f = faultOf(e);
      if (f.retry) setErr(say("notSentAgain"));
      else setState(f);
    } finally {
      if (!gone) setBusy(false);
    }
  };

  const Row = (p: { k: string; children: JSX.Element }) => (
    <div class="vf-r">
      <dt>{p.k}</dt>
      <dd>{p.children}</dd>
    </div>
  );

  /** The hub by name: `Hub abcdefgh`, its whole id on hover. */
  const HubName = () => (
    <span class="vf-hub" title={hub()?.id || undefined}>
      {say("hub")}
      <Show when={hub()?.id}>{(id) => <> <code>{shortHub(id())}</code></>}</Show>
    </span>
  );

  /** The assistant by name, where the secret goes to it or went: a link that is no good, or not asked yet, is a hub's. A
   *  share or an unlock that ended while its form was open is still the assistant's: who asks never changes under the
   *  reader. */
  const to = () => (state().at === "form" || state().at === "done" || ((share() || vault()) && state().at === "fault") ? assistant().name : null);

  /**
   * The card's head: where the secret goes, and the hub it is sealed to. The page's own, over whatever card stands under
   * it, so no state or form can leave the hub out: its id is the band's title where no assistant is named, else a chip
   * under the name. As the secret is sent it stays where it is, to the pixel: the picture's place turns to a check, and
   * its two lines to the page's title, `Sent to` it.
   */
  /** Whether a secret was just sent: an unlock's and a share's own done cards hold their titles (`VaultUnlockDone`, `CardApproveDone`). */
  const sent = () => {
    const s = state();
    return s.at === "done" && !s.mode;
  };

  const Band = () => (
    <Show when={hub()}>
      <div class="vf-band" id="vf-dest">
        <Show
          when={sent()}
          fallback={
            // The assistant's picture where it has one, else nothing at all: the words stand at the band's edge.
            <Show when={to() && assistant().picture}>
              {(src) => (
                <span class="vf-band-av" aria-hidden="true">
                  <img src={src()} alt="" width="44" height="44" decoding="async" draggable="false" onError={() => setAssistant((a) => ({ ...a, picture: null }))} />
                </span>
              )}
            </Show>
          }
        >
          <span class="vf-done-mk" aria-hidden="true">
            <Ic i="i-check" class="u-ic" />
          </span>
        </Show>
        <div class="vf-band-b">
          <Show
            when={sent()}
            fallback={
              <>
                {/* A link that is no good sends nothing: whose it was is all there is to say. Nor does an unlock send anything
                    to the assistant: the Vault password goes to the hub, and to nobody else. */}
                <span class="vf-band-k">{say(state().at === "fault" || share() || vault() ? "band.from" : "band.to")}</span>
                <span class="vf-band-t">{to() ?? <HubName />}</span>
              </>
            }
          >
            <h1 class="vf-band-t" id="vf-h">
              <Show
                when={to()}
                fallback={
                  <>
                    {say("band.sentToHub")}
                    <HubName />
                  </>
                }
              >
                {(name) => say("band.sentTo", { name: name() })}
              </Show>
            </h1>
          </Show>
        </div>
        <span class="vf-band-c">
          <span class="u-chip vf-self">
            <Show when={to() && hub()?.id} fallback={say("band.selfHosted")}>
              <HubName />
            </Show>
          </span>
          {/* Through a relay alone: a hub that served the page itself is dialled straight, with no tunnel to it. */}
          <Show when={hub()?.id}>
            <span class="u-chip">
              <Ic i="i-shield" class="u-ic" />
              {/* A share's page says whom it is sealed to: said bare over a public link, it would read as the link's own. */}
              {say(share() ? "band.toThisHub" : "band.endToEnd")}
            </span>
          </Show>
        </span>
      </div>
    </Show>
  );

  const body = (): JSX.Element => {
    const s = state();
    switch (s.at) {
      case "confirm":
        return (
          <section class="vf-card u-on-panel" aria-labelledby="vf-h" data-state="confirm">
            <h1 class="vf-t" id="vf-h">
              {say("confirm.title")}
            </h1>
            <dl class="vf-kv">
              <Row k={say("confirm.relay")}>
                <code class="vf-code">{s.relay}</code>
              </Row>
            </dl>
            <div class="vf-acts">
              <button type="button" class="u-btn pri" onClick={() => void load()}>
                <span>{say("confirm.connect")}</span>
              </button>
              <button type="button" class="u-btn" onClick={() => ((link = null), setState({ at: "fault", over: "cancelled", retry: false }))}>
                <span>{say("cancel")}</span>
              </button>
            </div>
          </section>
        );
      case "loading":
        return (
          <section class="vf-card u-on-panel" aria-busy="true" data-state="loading">
            <h1 class="vf-t">{say("connecting")}</h1>
            <div class="vf-skel" aria-hidden="true">
              <i />
              <i />
              <i />
            </div>
          </section>
        );
      case "fault": {
        const over = "over" in s ? OVER[s.over] : null;
        return (
          <section class="vf-card u-on-panel" data-state="fault" aria-labelledby="vf-h">
            <h1 class="vf-t vf-fault" id="vf-h" data-tone={over ? "quiet" : undefined}>
              <Ic i={over?.icon ?? "i-fault"} class="u-ic" />
              {"over" in s ? say(OVER[s.over].word) : s.word}
            </h1>
            <Show when={s.retry}>
              <div class="vf-acts">
                <button type="button" class="u-btn pri" onClick={() => void load()}>
                  <span>{say("retry")}</span>
                </button>
              </div>
            </Show>
          </section>
        );
      }
      case "done": {
        if (s.mode === "vault_unlock") return <VaultUnlockDone kept={s.kept} />;
        if (s.mode === "card_approve") return <CardApproveDone kept={s.kept} alreadyPublic={s.alreadyPublic} always={s.always} />;
        const card = s.kept.kind === "card" ? cardMetaOf(s.kept.meta) : null;
        return (
          <section class="vf-card vf-facts u-on-panel" data-state="done" aria-labelledby="vf-h" tabindex="-1" ref={(el) => requestAnimationFrame(() => el.isConnected && el.focus({ preventScroll: true }))}>
            <dl class="vf-kv">
              <Row k={say("row.name")}>
                <code class="vf-code">{s.kept.name}</code>
              </Row>
              {/* A card's row says its kind already. */}
              <Show
                when={card}
                fallback={
                  <Row k={say("row.kind")}>
                    <span class="u-chip">{kindWord(kindOf(s.kept.kind))}</span>
                  </Row>
                }
              >
                {(c) => (
                  <>
                    <Row k={say("row.card")}>{cardWords(c())}</Row>
                    <Show when={expiryText(c())}>
                      <Row k={say("row.expires")}>{expiryText(c())}</Row>
                    </Show>
                  </>
                )}
              </Show>
              <Show when={s.kept.label}>
                <Row k={say("row.label")}>{s.kept.label}</Row>
              </Show>
            </dl>
          </section>
        );
      }
      case "form": {
        const spec = s.spec;
        const over = (end: LinkEnd) => {
          link = null;
          setState({ at: "fault", retry: false, ...end });
        };
        if (spec.mode === "vault_unlock")
          return (
            <VaultUnlockForm
              spec={spec}
              now={now()}
              send={(how) => (intake.unlock ?? LIVE.unlock)(link as SecretLink, how)}
              onDone={(kept) => {
                link = null;
                setState({ at: "done", kept, mode: "vault_unlock" });
              }}
              onOver={over}
            />
          );
        if (spec.mode === "vault_password_setup") return <VaultPasswordSetupForm send={(password) => (intake.setUp ?? LIVE.setUp)(link as SecretLink, password)} onOver={over} />;
        if (spec.mode === "card_approve") {
          const card = spec.card;
          // A hub that says the mode and no share: nothing to show, and never the form for a secret in its place.
          if (!card)
            return (
              <section class="vf-card u-on-panel" data-state="fault" aria-labelledby="vf-h">
                <h1 class="vf-t vf-fault" id="vf-h">
                  <Ic i="i-fault" class="u-ic" />
                  {say("fault.refused")}
                </h1>
              </section>
            );
          return (
            <CardApproveForm
              spec={spec}
              card={card}
              now={now()}
              send={(answer) => (intake.share ?? LIVE.share)(link as SecretLink, answer)}
              onDone={(kept, on) => {
                link = null;
                setState({ at: "done", kept, mode: "card_approve", alreadyPublic: on.already_public, always: on.options.find((o) => o.id === "always")?.label });
              }}
              onOver={over}
            />
          );
        }
        const kind = kindOf(spec.secret_kind);
        return (
          <section class="vf-card u-on-panel" data-state="form" aria-labelledby="vf-h">
            <h1 class="vf-t" id="vf-h">
              {spec.title || addWord(kind)}
            </h1>
            <Show when={spec.what}>
              <p class="vf-what">{spec.what}</p>
            </Show>
            <dl class="vf-kv">
              {/* Its own word for who asks: one line of what is seen, marked as the hub's, whoever it says it is. */}
              <Row k={say("row.requestedBy")}>
                <Show when={assistantNameOf(spec.requester)}>{(who) => <span>{who()}</span>}</Show>
                <span class="u-chip">
                  <Ic i="i-server" class="u-ic" />
                  {say("hub")}
                </span>
              </Row>
              <Row k={say("row.name")}>
                <code class="vf-code">{spec.name}</code>
              </Row>
              <Row k={say("row.link")}>
                <Show when={spec.expires_at}>
                  <span class="vf-num">{expiresWords(spec.expires_at, now())}</span>
                </Show>
                <span class="u-chip">{say("singleUse")}</span>
              </Row>
            </dl>
            <form
              class="vf-form"
              novalidate
              aria-describedby="vf-dest"
              autocomplete={kind === "card" ? "on" : "off"}
              onSubmit={(e) => {
                e.preventDefault();
                void send();
              }}
            >
              <div class="u-field vf-f">
                <label for="vf-label">
                  {say("row.label")}
                  <span class="vf-opt">{say("optional")}</span>
                </label>
                <div class="vf-box">
                  <input id="vf-label" class="u-input vf-in" data-u-plain="" value={label()} maxlength={80} autocomplete="off" readonly={busy()} onInput={(e) => setLabel(e.currentTarget.value)} />
                </div>
              </div>
              <TypedSecretFields kind={kind} fields={fieldSpecsOf(spec.fields)} id="vf" busy={busy()} onFilled={setFilled} handleRef={(h) => (fields = h)} onEnter={() => void send()} />
              <p class="u-note fault vf-err" role="alert" hidden={!err()}>
                <Ic i="i-fault" class="u-ic" />
                <span>{err()}</span>
              </p>
              <div class="vf-acts vf-send">
                <button type="submit" class="u-btn pri wide" aria-disabled={busy() || !filled() ? "true" : undefined} aria-busy={busy() ? "true" : undefined}>
                  <Ic i="i-lock" class="u-ic" />
                  <span>{busy() ? say("sending") : sendWord(kind, assistant().name)}</span>
                </button>
              </div>
            </form>
          </section>
        );
      }
    }
  };

  return (
    <div class={{ "vf-page": true, pd: true, phn: props.phone }} data-mode={props.mode} data-vault={vault() || share() ? "" : undefined} data-share={share() ? "" : undefined}>
      <main class="vf-main">
        <Band />
        {body()}
      </main>
      <footer class="vf-foot">
        <span class="wmk vf-wmk" role="img" aria-label="pill.dev" innerHTML={LOCKUP} />
        {/* Said where something is typed, or was: a page that asks for nothing has nothing to keep. Not under a share's
            answer, where "Kept in-app" would stand over it. */}
        <Show when={state().at === "form" || (state().at === "done" && !share())}>
          <span class="u-chip">{say("foot.notKept")}</span>
        </Show>
      </footer>
    </div>
  );
}

export type { State as SecretFormState };
