// A vault card saved on file with a merchant (`PartSpec::CardSave`), nothing charged now: the card, who keeps it and why,
// what a yes risks, then Allow saving or Deny. With a Vault password on, the yes is the password's (Unlock & Allow saving),
// which unlocks the card for the asking thread and answers the part in one step (`VaultAnswer`).
//
// No figure stands anywhere on it: it approves no charge, and a zero would read as one. The risk is a fixed sentence
// (`CardSaveRisk`), there while it is open and after a yes. Locked, the card says its name alone (`namedEntry`).

import { Show, createMemo } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Chip } from "../kit";
import { str } from "../ui";
import { CardSaveRisk } from "../secret-form/CardSaveRisk";
import { AskItem } from "../settings/vaultItem";
import { vaultLockOn } from "../settings/vaultLock";
import { Facts } from "./PreflightApprovalPart";
import { VaultAnswer } from "./VaultUnlockPart";
import type { VaultUnlockPartProps } from "./VaultUnlockPart";
import { cardSaveDone, cardSaveFacts, cardSaveHeading, readCardSave } from "./cardSave";
import "../design/ni-p3-asks.css";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";

export function CardSavePart(props: VaultUnlockPartProps): JSX.Element {
  const x = createMemo(() => readCardSave(props.part.spec));
  const answered = () => !!props.part.answer;
  const done = () => cardSaveDone(props.part.answer);
  const state = () => (answered() ? done().state : "open");
  return (
    <section class={{ nip: true, "nip-sl": true, "nip-inl": !!props.inline, "u-on-panel": !!props.inline }} data-part={str(props.part.id)} data-kind="card_save" data-vault-card="" data-state={state()} aria-label={cardSaveHeading()}>
      {/* The page has its own heading; in a card, the asker's title alone would say what this is. */}
      <Show when={props.inline}>
        <h4 class="nip-h">{cardSaveHeading()}</h4>
      </Show>
      <div class="nip-who">
        <AskItem name={x().card} kind="card" />
      </div>
      <Facts facts={cardSaveFacts(x())} />
      <Show when={state() === "open" || state() === "allowed"}>
        <CardSaveRisk />
      </Show>
      <Show
        when={!answered()}
        fallback={
          <>
            <p class="nip-done">
              <Chip icon={done().state === "allowed" ? "i-check" : undefined} class={done().state === "allowed" ? "nip-ok" : undefined}>{done().word}</Chip>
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
        <VaultAnswer
          ask={props.ask}
          part={props.part}
          yes={t("asks.save.unlockAllow")}
          plain={{ yes: t("asks.save.allow"), busy: t("asks.unl.allowing") }}
          ownerWord={vaultLockOn() ? undefined : t("asks.save.owner")}
          live={props.live}
          trail={props.trail}
          beforeSend={props.beforeSend}
          ensureActive={props.ensureActive}
          onSent={props.onSent}
        />
      </Show>
    </section>
  );
}
