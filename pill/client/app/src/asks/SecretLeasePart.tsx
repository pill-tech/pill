// A secret lease (`PartSpec::SecretLease`, NI-P3; single-item leases, NI-W4): one vault item lent to one destination
// for a bounded time. The vault is unlocked for this one lease alone: locked, the part holds one field for the vault's
// own credential (a Bitwarden master password, an OpenBao unlock token) with Show and Unlock inside it, and its
// `Auto-locks after approval` chip. Unlocked, its countdown runs with Approve lease, Deny and Lock; approved, the hub
// fetches the one item and locks the vault again at once, so an active lease reads `Vault locked` with the lease's
// countdown and Revoke. Settled, it reads Used, Expired, Revoked, Denied or Answered in words. Every one of these is
// said once, at the head, in the same place from locked to settled, its countdown right beside it: on a phone it is
// never under the fold. There is no long-lived unlock, and nothing of the vault on the session chrome.
//
// The credential lives in this component's memory alone: emptied from the field at the press (whatever comes of it)
// and when the part goes, sent once in `integration.secret_lease_unlock` and nowhere else (never storage, the address,
// a draft or a log). The command is sent from memory, never kept in the outbox (`KEPT_OFF`).
//
// How this device proves its owner fails closed (`secretLease.ts`: `verifierFor`, `unlockPlan`, `afterPrompt`): Unlock
// waits while the device is still read; a native shell unlocks only behind its biometric or its passcode as well as the
// credential (never without), and one with neither never unlocks; a check refused or cancelled stays refused. A
// browser has no check of its own here (Pill keeps no passkey), so the credential and the hub's owner check are the
// gate there. Unlock, Approve, Lock and Revoke are the workspace owner's alone, as the hub has them; Deny is any
// member's, and anyone but the owner reads who approves (`Approver`) as the last of the facts, over Deny.
//
// No value is ever drawn, logged or held here: the part carries names, places and times alone. One component for an
// ask's page in Inbox and for its card, as `SpendApprovalPart.tsx` is. No sentence for a state, no status dot, no
// mid-dot, no raw id.

import { Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { isImeComposing } from "../kit/ime";
import { hasFeature, hasFeatureIn } from "../features";
import { status, useRow, useRows } from "../sync";
import { Btn, Chip, Spin } from "../kit";
import type { BtnKind } from "../kit";
import { Ic, str } from "../ui";
import { getPlatform } from "../platform";
import { biometricName, promptOwner } from "../platform/bridgeRuntime";
import { plainWords } from "../shell/refusals";
import { secretLeaseLock, secretLeaseRevoke, secretLeaseUnlock } from "../settings/integrations/api";
import { EntryMark } from "../settings/vaultMarks";
import { countdown } from "./spendApproval";
import { AUTO_LOCK, CREDENTIAL_MAX, NOT_OFFERED, afterPrompt, canApprove, credentialReady, credentialWord, isNativeShell, leaseHeading, leasePhase, phaseIcon, phaseWord, readSecretLease, runningUntil, settledPhase, ttlWords, unlockLabel, unlockPlan, vaultName, vaultProfileName, vaultShut, verifierChip, verifierFor } from "./secretLease";
import type { LeaseStatus, Verifier, VaultState } from "./secretLease";
import type { Fact } from "./preflightApproval";
import { Facts, answerOnce } from "./PreflightApprovalPart";
import type { BeforeSend, EnsureActive, OwnSent } from "./AskCard";
import { onPark, useParked } from "../thread/parked";
import "../design/ni-p3-asks.css";
import { midSentence } from "./saidWith";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";
import "../i18n/catalogs/en/inbox";
import { joinList } from "../i18n/join";

export { isSecretLeasePart } from "./secretLease";

/** What this device can prove of its owner, read once: a browser, its biometric's name, and whether it has a passcode. */
async function verifierHere(): Promise<Verifier> {
  const p = getPlatform();
  // A browser and the desktop app: no prompt of the device's own here.
  if (!isNativeShell(p.kind)) return verifierFor({ platform: p.kind, biometric: null, deviceSecure: false });
  let biometric: string | null = null;
  try {
    biometric = biometricName(await p.biometrics.available(), p.kind);
  } catch {
    biometric = null;
  }
  let secure = true;
  try {
    // Left out by an older shell: read as yes. Its own prompt is the gate then, and it refuses without a passcode.
    secure = p.biometrics.deviceSecure ? await p.biometrics.deviceSecure() : true;
  } catch {
    secure = true;
  }
  return verifierFor({ platform: p.kind, biometric, deviceSecure: secure });
}

let drawn = 0;

export interface SecretLeasePartProps {
  ask: Row;
  part: Row;
  /** Inside a card (a thread's, the Inbox's): its own row's way out (Open thread, Dismiss) beside the actions. */
  inline?: boolean;
  /** The part's heading level; false when the page draws it already. */
  heading?: "h3" | "h4" | false;
  /** Answerable here now: the member's, open, nothing settling. Not: its facts alone. */
  live: boolean;
  /** Its vault and its lease may be locked or revoked here once answered (the owner's alone); left out, as `live`. */
  manage?: boolean;
  /** What ends the card's row (Open thread, Dismiss). */
  trail?: JSX.Element;
  /** The ask's hold: false keeps a press from sending. */
  beforeSend?: BeforeSend;
  /** The parts this one waits on, answered first where they are not yet (`EnsureActive`): why not, or null. */
  ensureActive?: EnsureActive;
  /** Told as its answer goes (`OwnSent`). */
  onSent?: OwnSent;
}

/**
 * One of the part's buttons. While its own press is out it keeps its size: its words stay in place unseen, a spinner in
 * their middle in the button's own ink, never dimmed (it works, it is not refused).
 */
function Act(props: { kind?: BtnKind; icon?: string; class?: string; label?: string; going: boolean; says: string; busy?: boolean; disabled: boolean; onClick: (e: MouseEvent) => void; children: string }): JSX.Element {
  return (
    <Btn kind={props.kind} icon={props.icon} class={[props.class, props.going && "nip-going"].filter(Boolean).join(" ") || undefined} aria-label={props.label} aria-busy={props.going || props.busy ? "true" : undefined} disabled={props.disabled} onClick={props.onClick}>
      {props.children}
      <Show when={props.going}>
        <Spin label={props.says} />
      </Show>
    </Btn>
  );
}

export function SecretLeasePart(props: SecretLeasePartProps): JSX.Element {
  const id = `slp-${++drawn}`;
  const askId = () => str(props.ask.id);
  const pid = () => str(props.part.id);
  const answer = () => props.part.answer as Row | undefined;
  const spec = createMemo(() => readSecretLease(props.part.spec));

  // What the hub said back to an unlock, a lock or a revoke, until the part itself says something new.
  type Local = { state?: VaultState; until?: number | null; lease?: LeaseStatus; over: string };
  const [local, setLocal] = createSignal<Local | null>(null);
  const said = () => `${spec().vaultState}\u0001${spec().vaultUnlockedUntil ?? ""}\u0001${spec().leaseStatus}`;
  const x = createMemo(() => {
    const l = local();
    const s = spec();
    if (!l || l.over !== said()) return s;
    return { ...s, ...(l.state ? { vaultState: l.state, vaultUnlockedUntil: l.until ?? null } : {}), ...(l.lease ? { leaseStatus: l.lease } : {}) };
  });

  // The clock: once a second while an unlock or a lease is still running, and not a second after it ran out (the
  // phase then moves on by itself, and the timer stops). Written as it starts, so its first second is never stale.
  const [now, setNow] = createSignal(Date.now(), { ownedWrite: true });
  const phase = createMemo(() => leasePhase(x(), answer(), now()));
  const parked = useParked();
  const ticking = createMemo(() => {
    if (parked()) return false;
    const until = runningUntil(x(), phase());
    return until !== null && until > now();
  });
  createEffect(ticking, (on) => {
    if (!on) return;
    setNow(Date.now());
    const tick = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(tick);
  });
  /** The phase as it is drawn: an unlock pressed here reads Unlocking at once, before the hub says so. */
  const shown = () => (busy() === "unlock" && unlockable() ? "unlocking" : phase());
  const word = () => phaseWord(shown());
  const left = () => {
    const until = runningUntil(x(), phase());
    return until === null ? "" : countdown(until, now());
  };

  // The workspace owner: Unlock, Approve, Lock and Revoke are theirs alone (the hub refuses anyone else).
  const mine = useRow("member", () => status()?.member ?? null);
  const owner = () => mine()?.role === "owner";
  /** Known not to be the owner: never said while this member's own row is still being read. */
  const other = () => !!mine() && !owner();
  // Who approves, by name, for anyone else.
  const members = useRows("member", () => ({ kind: "member" }));
  const approver = () =>
    joinList(
      members()
        .filter((m) => m.role === "owner" && !m.revoked)
        .map((m) => str(m.name).trim())
        .filter(Boolean),
    );
  // The vault's profiles as Settings has them: the one drawn on is said by its own name there.
  const profiles = useRows("integration_profile", () => ({ kind: "integration_profile" }));
  const manage = () => (props.manage ?? props.live) && owner();

  // How this device proves its owner: read once the part is answerable here (never for facts read alone, so no shell
  // is asked about its biometric for nothing); Unlock waits until it is.
  const [verifier, setVerifier] = createSignal<Verifier>({ via: "checking" }, { ownedWrite: true });
  let asked = false;
  createEffect(
    () => props.live,
    (live) => {
      if (!live || asked) return;
      asked = true;
      void verifierHere().then(setVerifier, () => setVerifier(verifierFor({ platform: getPlatform().kind, biometric: null, deviceSecure: false })));
    },
  );

  // The vault's credential, as typed: in this component's memory alone. Emptied at the press, whatever comes of it,
  // when the field goes and when the part does (`forget`); never stored, never put in the address, a draft or a log.
  const [cred, setCred] = createSignal("", { ownedWrite: true });
  const [reveal, setReveal] = createSignal(false, { ownedWrite: true });
  let credEl: HTMLInputElement | undefined;
  const forget = () => {
    setCred("");
    setReveal(false);
    if (credEl) credEl.value = "";
  };
  onCleanup(forget);
  // Its thread kept out of sight, the card is kept with it: what is typed never is, nor its Show.
  onPark(parked, forget);

  const [busy, setBusy] = createSignal<"" | "unlock" | "lock" | "yes" | "no" | "revoke">("");
  const [why, setWhy] = createSignal("");
  // What was refused: the credential (said in its own container) or an answer (said under the answers).
  const [whyAt, setWhyAt] = createSignal<"cred" | "acts">("acts");
  const fail = (reason: string, fallback: string) => setWhy(plainWords(reason, fallback) || fallback);

  const unlock = async () => {
    if (busy() || phase() === "unlocking") return;
    const credential = cred();
    if (!credentialReady(credential)) return;
    setWhyAt("cred");
    // Sent only to a hub that says, now, that it offers this: never to one that does not, nor before one has said.
    if (!hasFeatureIn(untrack(status), "vault_lease")) {
      forget();
      return void setWhy(NOT_OFFERED());
    }
    // Out of the field at once: from here the one copy is this call's, and it goes with it.
    forget();
    const plan = unlockPlan(verifier());
    if ("refuse" in plan) return void setWhy(plan.refuse);
    setBusy("unlock");
    setWhy("");
    const verified = plan.prompt ? await promptOwner((r) => getPlatform().biometrics.authenticate(r), t("asks.lease.unlock")) : true;
    const go = afterPrompt(plan, verified);
    if (!go.send) {
      setBusy("");
      return void setWhy(go.why);
    }
    const over = said();
    const r = await secretLeaseUnlock({ ask: askId(), part: pid(), credential, ...(go.via ? { verified_via: go.via } : {}) });
    setBusy("");
    if (!r.ok) return fail(r.reason, t("asks.lease.notUnlocked"));
    const st = str(r.output.vault_state) as VaultState;
    const until = typeof r.output.vault_unlocked_until === "number" ? r.output.vault_unlocked_until : null;
    if (st) setLocal({ state: st, until, over });
  };

  const lock = async () => {
    if (busy()) return;
    setBusy("lock");
    setWhyAt("acts");
    setWhy("");
    const over = said();
    const r = await secretLeaseLock({ ask: askId(), part: pid() });
    setBusy("");
    if (!r.ok) return fail(r.reason, t("asks.lease.notLocked"));
    // Locked at once here: an active lease goes with the vault.
    setLocal({ state: "locked", until: null, ...(x().leaseStatus === "active" ? { lease: "revoked" as const } : {}), over });
  };

  const revoke = async () => {
    if (busy() || !x().leaseId) return;
    setBusy("revoke");
    setWhyAt("acts");
    setWhy("");
    const over = said();
    const r = await secretLeaseRevoke({ ask: askId(), part: pid(), lease_id: x().leaseId });
    setBusy("");
    if (!r.ok) return fail(r.reason, t("asks.lease.notRevoked"));
    setLocal({ ...(local()?.over === over ? local()! : {}), lease: "revoked", over });
  };

  const act = async (kind: "yes" | "no", e: Event) => {
    if (busy()) return;
    if (kind === "yes" && !(owner() && canApprove(phase()))) return;
    if (props.beforeSend && !props.beforeSend(e, { kind })) return;
    setBusy(kind);
    setWhyAt("acts");
    setWhy("");
    const [ask, part] = [askId(), pid()];
    const first = await props.ensureActive?.({ kind });
    const going = first ? null : answerOnce(ask, part, { kind });
    if (going) props.onSent?.({ kind }, going);
    setWhy(first || (await going) || "");
    setBusy("");
  };

  const unlockable = () => phase() === "locked" || phase() === "unlocking" || phase() === "error";
  /**
   * On an ask answered already, its vault locked, no unlock is offered here. The hub takes one for a lease still asked
   * (#59866, said as `answered_ask_parts`), which no screen offers yet; until one does, this card says it is too late.
   */
  const tooLate = () => str(props.ask.state) === "answered" && unlockable();
  const facts = createMemo((): Fact[] => {
    const s = x();
    const f = (label: string, value: string, tone: Fact["tone"] = "normal"): Fact | null => (value ? { label, value, tone } : null);
    return [
      f(t("asks.w.vault"), [vaultName(s.vaultIntegration), vaultProfileName(s, profiles())].filter(Boolean).join(" ")),
      f(t("asks.lease.entry"), s.itemRef),
      f(t("asks.lease.destination"), s.targetHost),
      f(t("asks.lease.usedBy"), s.targetIntegration),
      f(t("asks.lease.variable"), s.env, "code"),
      f(t("asks.lease.length"), ttlWords(s.ttlSecs)),
      f(t("asks.reason"), s.why),
      f(t("asks.lease.approver"), other() && !answer() && !tooLate() ? approver() : ""),
    ].filter((v): v is Fact => !!v);
  });
  /** The hub offers a vault's unlock for one lease (`FeatureStage`): the credential is asked for nowhere else. */
  const offered = () => hasFeature("vault_lease");
  /** A hub has answered, and does not offer it: said in the unlock's place, never before its welcome. */
  const withheld = () => !!status()?.features && !offered();
  /** The credential's field is drawn: on screen, answerable here, by the owner, while the vault is still to be unlocked. */
  const asking = () => !parked() && props.live && unlockable() && !tooLate() && owner() && verifier().via !== "none" && offered();
  // The field gone, whatever took it (the ask answered elsewhere, the hub's word taken back): what was typed goes too.
  createEffect(asking, (on) => {
    if (!on) forget();
  });
  /**
   * Approve has its place in the row: the owner's; and, while the vault stands open and this member's own row is not read
   * yet, held there disabled, so it is never put in where Deny stood, under a press meant for Deny.
   */
  const lends = () => owner() || (!mine() && canApprove(phase()));
  const unlocking = () => busy() === "unlock" || phase() === "unlocking";
  /** The vault stands locked again after the yes (the hub locks it as soon as the one item is fetched). */
  const relocked = () => (phase() === "pending" || phase() === "active") && vaultShut(x(), now());
  /**
   * Whether the item is named here: on a card, and where the asker gave a question of their own. Elsewhere the heading
   * over the part (`Lease <item>?`) says it already.
   */
  const named = () => !!x().itemName && (!!props.inline || !!str(props.part.question).trim());
  const settled = () => settledPhase(phase());
  const credWhy = () => (whyAt() === "cred" ? why() : "");
  const clockWords = () => (phase() === "unlocked" ? t("asks.lease.locksIn", { time: left() }) : t("asks.lease.endsIn", { time: left() }));

  const H = (p: { children: JSX.Element }) =>
    props.heading === "h3" ? (
      <h3 class="nip-h" id={`${id}-h`}>
        {p.children}
      </h3>
    ) : (
      <h4 class="nip-h" id={`${id}-h`}>
        {p.children}
      </h4>
    );

  return (
    <section
      class={{ nip: true, "nip-sl": true, "nip-inl": !!props.inline, "u-on-panel": !!props.inline }}
      id={id}
      data-part={pid()}
      data-kind="secret_lease"
      data-phase={phase()}
      data-verifier={props.live ? verifier().via : undefined}
      aria-labelledby={props.heading ? `${id}-h` : undefined}
      aria-label={props.heading ? undefined : leaseHeading(x())}
    >
      <Show when={props.heading}>
        <H>{leaseHeading(x())}</H>
      </Show>
      <div class="nip-who">
        <Show when={named()}>
          <span class="nip-item">
            {/* Another vault's item, never one of ours: told by the service its name says. */}
            <EntryMark entry={{ name: x().itemName, kind: "generic" }} size={32} />
            <strong class="nip-name">{x().itemName}</strong>
          </span>
        </Show>
        {/* Its state, said once and first, then the countdown it runs on. The lease's id is the hub's, read on hover
            alone. */}
        <span class={`nip-states${settled() ? " nip-done" : ""}`}>
          <span class={`u-chip${word().tone === "quiet" ? "" : ` nip-${word().tone}`}`} title={x().leaseId || undefined}>
            <Show when={phaseIcon(shown())}>{(i) => <Ic i={i()} class="u-ic" />}</Show>
            {word().word}
          </span>
          <Show when={left()}>
            <span class={`u-chip nip-clock${left() === t("inbox.expired") ? " nip-fault" : ""}`} title={left() === t("inbox.expired") ? undefined : clockWords()}>
              <Ic i="i-clock" class="u-ic" />
              <span class="num">{left()}</span>
            </span>
          </Show>
          <Show when={relocked()}>
            <Chip class="nip-relocked" icon="i-lock">
              {t("asks.lease.locked")}
            </Chip>
          </Show>
          <Show when={!answer() && !tooLate()}>
            <Show when={!withheld()} fallback={<Chip class="nip-before">{NOT_OFFERED()}</Chip>}>
              {/* What the owner's yes does to their vault: said to no one who cannot give it. */}
              <Show when={!other()}>
                <Chip class="nip-auto">{AUTO_LOCK()}</Chip>
              </Show>
            </Show>
          </Show>
        </span>
      </div>
      <Facts facts={facts()} />
      <Show
        when={!answer()}
        fallback={
          <>
            <Show when={!settled() && (manage() || props.trail)}>
              <div class="nip-acts">
                <Show when={manage()}>
                  <Show when={phase() === "active"}>
                    <Act kind="danger" icon="i-stop" going={busy() === "revoke"} says={t("asks.lease.revoking")} disabled={busy() !== ""} onClick={() => void revoke()}>
                      {t("asks.lease.revoke")}
                    </Act>
                  </Show>
                  {/* Locked already once the item is fetched: Lock is offered only while a vault still stands open. */}
                  <Show when={!vaultShut(x(), now())}>
                    <Act icon="i-lock" going={busy() === "lock"} says={t("asks.lease.locking")} disabled={busy() !== ""} onClick={() => void lock()}>
                      {t("asks.lease.lock")}
                    </Act>
                  </Show>
                </Show>
                {props.trail}
              </div>
            </Show>
            <Show when={why()}>
              <p class="nip-why" role="alert">
                {why()}
              </p>
            </Show>
          </>
        }
      >
        {/* Why there is no Approve, before what there is. */}
        <Show when={props.live && tooLate()}>
          <p class="nip-why nip-quiet" role="status">
            {t("asks.lease.tooLate")}
          </p>
        </Show>
        {/* The vault's credential, for this one lease: one field with Show and Unlock inside it. Unlocking is the
            workspace owner's alone, as Lock and Revoke are (the hub refuses anyone else). */}
        <Show when={asking()}>
          <div class="nip-cred" role="group" aria-labelledby={`${id}-ck`} data-busy={unlocking() ? "" : undefined}>
            <div class="nip-cred-hd">
              <label class="nip-cred-k" id={`${id}-ck`} for={`${id}-cred`}>
                {credentialWord(x().vaultIntegration)}
              </label>
              <Show when={verifierChip(verifier())}>
                {(v) => (
                  <Chip class="nip-cred-via" icon="i-shield">
                    {v()}
                  </Chip>
                )}
              </Show>
            </div>
            <div class="nip-cred-r">
              <input
                id={`${id}-cred`}
                ref={(el) => (credEl = el)}
                class="nip-cred-in"
                type={reveal() ? "text" : "password"}
                autocomplete="off"
                autocapitalize="off"
                autocorrect="off"
                spellcheck="false"
                enterkeyhint="go"
                maxlength={CREDENTIAL_MAX}
                aria-invalid={credWhy() ? "true" : undefined}
                aria-describedby={credWhy() ? `${id}-cw` : undefined}
                disabled={unlocking() || busy() !== ""}
                value={cred()}
                onInput={(e) => {
                  setCred(e.currentTarget.value);
                  // Typed again: what was wrong with the last one goes.
                  if (credWhy()) setWhy("");
                }}
                onKeyDown={(e) => {
                  if (e.key !== "Enter" || isImeComposing(e)) return;
                  e.preventDefault();
                  void unlock();
                }}
              />
              <button
                type="button"
                class="u-btn quiet nip-cred-eye"
                aria-pressed={reveal() ? "true" : "false"}
                aria-controls={`${id}-cred`}
                aria-label={reveal() ? t("asks.lease.hide", { what: midSentence(credentialWord(x().vaultIntegration)) }) : t("asks.lease.show", { what: midSentence(credentialWord(x().vaultIntegration)) })}
                disabled={unlocking() || !cred()}
                onClick={() => setReveal(!reveal())}
              >
                <Ic i="i-eye" class="u-ic" />
                <span>{reveal() ? t("asks.lease.hideWord") : t("asks.lease.showWord")}</span>
              </button>
              <Act
                kind="pri"
                class="nip-cred-go"
                icon={verifier().via === "biometric" || verifier().via === "passcode" ? "i-shield" : "i-lock"}
                label={unlockLabel(verifier())}
                going={unlocking()}
                says={t("asks.lease.unlocking")}
                busy={verifier().via === "checking"}
                disabled={busy() !== "" || phase() === "unlocking" || verifier().via === "checking" || !credentialReady(cred())}
                onClick={() => void unlock()}
              >
                {t("asks.lease.unlockDo")}
              </Act>
            </div>
            {/* An unlock that failed is said with the field it is about, never under the other answers. */}
            <Show when={credWhy()}>
              <p class="nip-why" id={`${id}-cw`} role="alert">
                {credWhy()}
              </p>
            </Show>
          </div>
        </Show>
        <Show when={props.live || props.trail}>
          <div class="nip-acts">
            <Show when={props.live}>
              {/* Lending is the workspace owner's alone too, once their vault is unlocked. Until it is, the credential's
                  field stands instead; where there is none (the hub offers no unlock, this device has no passcode),
                  Approve waits, disabled. Never where it is too late to unlock. Any member may deny. */}
              <Show when={lends() && !asking() && !tooLate()}>
                <Act kind={canApprove(phase()) ? "pri" : undefined} icon="i-key" going={busy() === "yes"} says={t("asks.lease.approving")} disabled={busy() !== "" || !owner() || !canApprove(phase())} onClick={(e) => void act("yes", e)}>
                  {t("asks.lease.approve")}
                </Act>
              </Show>
              <Act going={busy() === "no"} says={t("asks.lease.denying")} disabled={busy() !== ""} onClick={(e) => void act("no", e)}>
                {t("asks.w.deny")}
              </Act>
              <Show when={phase() === "unlocked" && owner()}>
                <Act icon="i-lock" going={busy() === "lock"} says={t("asks.lease.locking")} disabled={busy() !== ""} onClick={() => void lock()}>
                  {t("asks.lease.lock")}
                </Act>
              </Show>
            </Show>
            {props.trail}
          </div>
        </Show>
        <Show when={verifier().via === "none" && props.live && unlockable() && owner() && !tooLate()}>
          <p class="nip-why">{t("asks.lease.setPasscode")}</p>
        </Show>
        <Show when={(!asking() || whyAt() === "acts") && why()}>
          <p class="nip-why" role="alert">
            {why()}
          </p>
        </Show>
      </Show>
    </section>
  );
}
