// One vault item unlocked for one use, with the Vault password (`PartSpec::VaultUnlock`, VP-2; wiki
// `security/vault-password-unlock/ui-ux-and-subpages`): what the item is, what it is used for and where, why; then the
// password (or the recovery key) with Unlock & Allow, or Deny. The yes is the password: `vault.unlock_for_ask` unlocks
// the one item for the asking thread and answers the part in one step, and the vault stays locked.
//
// `VaultAnswer` is that step alone, shared with a purchase on a vault card (`SpendApprovalPart.tsx`, `VaultSpendPart`)
// and a card saved on file (`CardSavePart.tsx`), which it approves and unlocks the card for at once: nobody is asked twice.
//
// With the password turned off since it was asked, there is nothing to type: the yes is a plain one (Allow).
//
// What is typed lives in its field alone, emptied at the press whatever comes of it, and with the part. Unlocking is the
// workspace owner's (the hub refuses anyone else); any member can deny. No sentence for a state, no status dot, no
// mid-dot.

import { Show, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { status, useRows } from "../sync";
import { Btn, Chip } from "../kit";
import { str } from "../ui";
import { ProofField } from "../secret-form/VaultPassword";
import type { ProofHandle } from "../secret-form/VaultPassword";
import { actionWords } from "../secret-form/vaultWords";
import { lineUp, noLine, vaultLabel } from "../settings/vaultParts";
import { AskItem } from "../settings/vaultItem";
import { unlockForAsk, vaultLockOn } from "../settings/vaultLock";
import type { BeforeSend, EnsureActive, OwnSent } from "./AskCard";
import { onPark, useParked } from "../thread/parked";
import { answering } from "./askRow";
import { expectRev } from "./expect";
import { release } from "./held";
import { Facts, answerOnce } from "./PreflightApprovalPart";
import type { Fact } from "./preflightApproval";
import { readVaultUnlock, unlockDone, unlockHeading } from "./vaultUnlock";
import "../design/ni-p3-asks.css";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";

let drawn = 0;

export interface VaultAnswerProps {
  ask: Row;
  part: Row;
  /** The primary's words: Unlock & Allow, Unlock & Approve. */
  yes: string;
  /** Its words where no password is on, and as it is sent; left out, Allow and Allowing. Given, no lock stands on it. */
  plain?: { yes: string; busy: string };
  /** What stands in the primary's place for anyone but the owner; left out, Owner unlocks. */
  ownerWord?: string;
  live: boolean;
  trail?: JSX.Element;
  beforeSend?: BeforeSend;
  ensureActive?: EnsureActive;
  /** Told as its answer goes (`OwnSent`). */
  onSent?: OwnSent;
}

/** The password, and the two answers. */
export function VaultAnswer(props: VaultAnswerProps): JSX.Element {
  const id = `vua-${++drawn}`;
  let proof: ProofHandle | undefined;
  let gone = false;
  onCleanup(() => {
    gone = true;
    proof?.wipe();
  });
  // Its thread kept out of sight, the card is kept with it: what is typed never is. Emptied, the field covers itself again.
  onPark(useParked(), () => proof?.wipe());
  const [busy, setBusy] = createSignal<"" | "yes" | "no">("");
  const [filled, setFilled] = createSignal(false, { ownedWrite: true });
  const [why, setWhy] = createSignal("");
  // What was refused: the password (said under its field), or the answer (under the answers).
  const [at, setAt] = createSignal<"proof" | "acts">("acts");
  const members = useRows("member", () => ({ kind: "member" }));
  const owner = () => {
    const me = status()?.member;
    return !!me && members().some((m) => m.id === me && m.role === "owner");
  };
  const say = (words: string, where: "proof" | "acts") => {
    setAt(where);
    setWhy(words);
  };
  const go = async (yes: boolean, e: Event) => {
    if (busy()) return;
    const locked = vaultLockOn();
    const typed = yes && locked ? (proof?.read() ?? null) : null;
    if (yes && locked && !typed) return void proof?.focus();
    // Never held to be sent later: what was typed stays, and nothing goes out.
    if (yes && locked && !lineUp()) return say(noLine(), "proof");
    if (props.beforeSend && !props.beforeSend(e, { kind: yes ? "yes" : "no" })) return;
    proof?.wipe();
    setWhy("");
    setBusy(yes ? "yes" : "no");
    const [ask, part] = [str(props.ask.id), str(props.part.id)];
    const first = (await props.ensureActive?.({ kind: yes ? "yes" : "no" })) || "";
    if (first) {
      if (gone) return;
      setBusy("");
      return say(first, "acts");
    }
    // Its own command is the owner's, while the vault is locked; any other answer is one like any part's.
    if (!locked || !owner()) {
      const going = answerOnce(ask, part, { kind: yes ? "yes" : "no" });
      props.onSent?.({ kind: yes ? "yes" : "no" }, going);
      const no = await going;
      if (gone) return;
      setBusy("");
      if (no) say(no, "acts");
      return;
    }
    // As `ask.answer` goes: a screen showing the hub's record, the copy never having held the ask, reads it again.
    const unlocking = answering([ask], { answer: unlockForAsk(ask, part, typed ?? { deny: true }, expectRev(ask, part)) }).answer;
    props.onSent?.({ kind: yes ? "yes" : "no" }, unlocking.then((d) => (d.ok ? null : d.why || t("asks.notSent"))));
    const did = await unlocking;
    if (did.ok) release(ask, part);
    if (gone) return;
    setBusy("");
    if (did.ok) return;
    say(did.why, yes ? "proof" : "acts");
    if (did.wrong) proof?.focus();
  };
  return (
    <>
      <Show when={props.live && owner() && vaultLockOn()}>
        <div class="vua" data-vault="unlock">
          <ProofField id={id} busy={!!busy()} why={at() === "proof" ? why() : ""} onFilled={setFilled} onEdit={() => at() === "proof" && setWhy("")} onEnter={() => void go(true, new Event("submit"))} handleRef={(h) => (proof = h)} />
        </div>
      </Show>
      <Show when={props.live || props.trail}>
        <div class="nip-acts">
          <Show when={props.live}>
            <Show when={owner()} fallback={<Chip icon={props.ownerWord ? undefined : "i-lock"}>{props.ownerWord ?? t("asks.unl.owner")}</Chip>}>
              <Btn kind="pri" class="vpf-pri" icon={props.plain && !vaultLockOn() ? undefined : "i-lock"} aria-busy={busy() === "yes" ? "true" : undefined} aria-disabled={busy() || (vaultLockOn() && !filled()) ? "true" : undefined} onClick={(e) => void go(true, e)}>
                {vaultLockOn() ? (busy() === "yes" ? t("asks.lease.unlocking") : props.yes) : busy() === "yes" ? (props.plain?.busy ?? t("asks.unl.allowing")) : (props.plain?.yes ?? t("asks.w.allow"))}
              </Btn>
            </Show>
            <Btn kind="quiet" aria-busy={busy() === "no" ? "true" : undefined} aria-disabled={busy() ? "true" : undefined} onClick={(e) => void go(false, e)}>
              {busy() === "no" ? t("asks.lease.denying") : t("asks.w.deny")}
            </Btn>
          </Show>
          {props.trail}
        </div>
      </Show>
      <Show when={at() === "acts" && why()}>
        <p class="nip-why" role="alert">
          {why()}
        </p>
      </Show>
    </>
  );
}

export interface VaultUnlockPartProps extends Omit<VaultAnswerProps, "yes" | "plain" | "ownerWord"> {
  /** Inside a card (a thread's, the Inbox's): its own row's way out (Discuss, Dismiss) beside the actions. */
  inline?: boolean;
}

export function VaultUnlockPart(props: VaultUnlockPartProps): JSX.Element {
  const x = createMemo(() => readVaultUnlock(props.part.spec));
  const answered = () => !!props.part.answer;
  const done = () => unlockDone(props.part.answer);
  // Its own label, where this screen has the vault unlocked and read or the hub says it; else its name as a title.
  const label = () => vaultLabel(x().secret) || x().label;
  const facts = createMemo((): Fact[] => {
    const f = (label: string, value: string): Fact | null => (value ? { label, value, tone: "normal" } : null);
    return [f(t("asks.unl.usedFor"), actionWords(x().action)), f(t("asks.unl.usedOn"), x().target), f(t("asks.reason"), x().reason)].filter((v): v is Fact => !!v);
  });
  return (
    <section class={{ nip: true, "nip-sl": true, "nip-inl": !!props.inline, "u-on-panel": !!props.inline }} data-part={str(props.part.id)} data-kind="vault_unlock" data-state={answered() ? done().state : "open"} aria-label={unlockHeading({ secret: x().secret, label: label() })}>
      <div class="nip-who">
        {/* The item says what it is itself, its kind and the name it is asked for by with it: its use is the first of the facts. */}
        <AskItem name={x().secret} kind={x().secretKind} label={x().label} />
      </div>
      <Facts facts={facts()} />
      <Show
        when={!answered()}
        fallback={
          <>
            <p class="nip-done">
              <Chip icon={done().state === "allowed" ? "i-check" : undefined}>{done().word}</Chip>
              <Show when={done().state === "allowed" && vaultLockOn()}>
                <Chip icon="i-lock">{t("asks.lease.locked")}</Chip>
              </Show>
            </p>
            <Show when={props.trail}>
              <div class="nip-acts">{props.trail}</div>
            </Show>
          </>
        }
      >
        <VaultAnswer ask={props.ask} part={props.part} yes={t("asks.unl.unlockAllow")} live={props.live} trail={props.trail} beforeSend={props.beforeSend} ensureActive={props.ensureActive} onSent={props.onSent} />
      </Show>
    </section>
  );
}
