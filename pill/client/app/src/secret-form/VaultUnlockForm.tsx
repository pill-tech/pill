// The `secrets.pill.link` form for one unlock (VP-2; wiki `security/vault-password-unlock`): what is asked for (the item,
// what it is used for and where, a purchase's amount, a card saved on file and what that risks), who asks, then the Vault password (or the recovery key) with
// Unlock & Allow, or Deny. A wrong one leaves the link good for its other tries, each on a line of its own with the same
// token: the form then says how many are left, where the hub tells it, and the item as it is by then. Nothing typed is
// kept: the field is emptied as the press is taken.

import { For, Show, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { kindOf } from "@pill/sync/vault";
import { SecretIntakeError } from "@pill/sync/secretIntake";
import type { VaultUnlockWith } from "@pill/sync/secretIntake";
import type { SecretIntakeKept, SecretIntakeSpec } from "@pill/sync/frames";
import { assistantNameOf, seenOf } from "./assistant";
import { Ic } from "./bits";
import { CardSaveRisk } from "./CardSaveRisk";
import { ProofField } from "./VaultPassword";
import type { ProofHandle } from "./VaultPassword";
import { say } from "./say";
import { expiresWords, kindWord } from "./words";
import type { LinkEnd } from "./words";
import { actionWords, itemTitle, moneyWords, triesLeft, triesWords, vaultRefusal } from "./vaultWords";

/** Whether an unlock is of a purchase: it has an amount, and its yes approves it. */
export const isSpendUnlock = (spec: Pick<SecretIntakeSpec, "action" | "amount">): boolean => spec.action === "card_fill" && typeof spec.amount === "number";

/** Whether an unlock saves a card on file with a merchant (`card_save`): its yes approves that, and no charge. */
export const isCardSaveUnlock = (spec: Pick<SecretIntakeSpec, "card_save">): boolean => !!spec.card_save && typeof spec.card_save === "object";

const said = (v: unknown): string => (typeof v === "string" ? v : "");

/** The item's own name: its label, else the card it is, else its name as a title. */
export const unlockItem = (spec: Pick<SecretIntakeSpec, "label" | "card_label" | "name">): string => spec.label || spec.card_label || itemTitle(spec.name);

/** What an unlock is of, as rows: only what the hub said. Who asks may be a thread's title, which its agent words: one line
 *  of what is seen, as on a card's share (`CardApproveForm.tsx`), and no row where nothing of it is. */
export function unlockFacts(spec: SecretIntakeSpec): Array<[string, string]> {
  const spend = isSpendUnlock(spec);
  // A card saved on file by its own terms: `what` and `target` are there for a form from before it, and say them again.
  const save = isCardSaveUnlock(spec) ? spec.card_save : null;
  const of: Array<[string, string]> = save
    ? [
        [say("row.merchant"), seenOf(said(save.vendor))],
        [say("row.reason"), seenOf(said(save.purpose))],
        [say("row.billing"), seenOf(said(save.billing_terms))],
      ]
    : [
        [say(spend ? "row.merchant" : "row.usedOn"), spec.target ?? ""],
        [say(spend ? "row.for" : "row.reason"), spec.what],
      ];
  return (
    [
      ...of,
      [say("row.askedBy"), assistantNameOf(spec.requester) ?? ""],
    ] as Array<[string, string]>
  ).filter(([, v]) => !!v.trim());
}

export function VaultUnlockForm(props: {
  spec: SecretIntakeSpec;
  now: number;
  send: (how: VaultUnlockWith) => Promise<SecretIntakeKept>;
  onDone: (kept: SecretIntakeKept) => void;
  /** The link is good no more: why. */
  onOver: (end: LinkEnd) => void;
}): JSX.Element {
  let proof: ProofHandle | undefined;
  let gone = false;
  onCleanup(() => {
    gone = true;
    proof?.wipe();
  });
  const [busy, setBusy] = createSignal<"" | "unlock" | "deny">("");
  const [filled, setFilled] = createSignal(false, { ownedWrite: true });
  const [why, setWhy] = createSignal("");
  /** The last press was a no: what is said is of it. A no is no try, so none are said beside it; the count is kept. */
  const [denied, setDenied] = createSignal(false);
  /** What is asked for as the hub last said it: a refusal that leaves the link good brings it again, whole, as the item is
   *  by then. Never a part of it alone: its kind, its names and what a yes is for go together. */
  const [told, setTold] = createSignal<SecretIntakeSpec | null>(null);
  const spec = () => told() ?? props.spec;
  /** The tries left as the hub's last answer told them: undefined before any, null where it told none or was lost. */
  const [left, setLeft] = createSignal<number | null | undefined>(undefined);
  const tries = () => triesLeft(left(), props.spec.attempts_remaining);
  const save = () => isCardSaveUnlock(spec());
  const spend = () => !save() && isSpendUnlock(spec());
  /** A yes that is more than one use of an item: the heading says what, so no chip says the use. */
  const approves = () => save() || spend();
  const kind = () => kindOf(spec().secret_kind);

  const go = async (deny: boolean) => {
    if (busy()) return;
    const typed = deny ? null : (proof?.read() ?? null);
    if (!deny && !typed) return void proof?.focus();
    // Out of the field as the press is taken: a refusal asks for it again, never keeps it.
    proof?.wipe();
    setWhy("");
    setDenied(deny);
    setBusy(deny ? "deny" : "unlock");
    try {
      const kept = await props.send(typed ?? { deny: true });
      if (!gone) props.onDone(kept);
    } catch (e) {
      if (gone) return;
      setBusy("");
      if (!(e instanceof SecretIntakeError) || !e.refused) {
        // It may have gone, its answer alone lost: said as neither. The hub may have counted it, so no number is right.
        setLeft(null);
        return void setWhy(say("noAnswer"));
      }
      const no = vaultRefusal(e.message);
      const again = e.spec;
      // Good no more, or never here: said in the form's place. Told to wait, or not read, the link is as good as it was.
      if (no.why !== "wait" && no.why !== "unread" && (!again || no.why === "changed" || no.why === "app")) return props.onOver(no.words ? { word: no.words } : /expired/i.test(e.message) ? { over: "expired" } : { word: say("fault.refused") });
      if (again) setTold(again);
      if (again) setLeft(again.attempts_remaining ?? null);
      // A no that was not taken is still to be said: never as an unlock's, nor with the password asked for.
      if (deny) return void setWhy(no.words || say("share.refusal.notSent"));
      setWhy(no.words || say(no.why === "unread" ? "unlock.notRead" : "unlock.not"));
      proof?.focus();
    }
  };

  return (
    <section class="vf-card u-on-panel" data-state="form" data-mode="vault_unlock" aria-labelledby="vf-h">
      <h1 class="vf-t" id="vf-h">
        {say(save() ? "unlock.cardSave" : spend() ? "unlock.purchase" : "unlock.title")}
      </h1>
      <Show when={spend()}>
        <p class="vf-amount vf-num">{moneyWords(spec().amount, spec().currency)}</p>
      </Show>
      <dl class="vf-kv">
        <div class="vf-r">
          <dt>{say(kind() === "card" ? "row.card" : "row.item")}</dt>
          <dd class="vf-item">
            <span class="vf-item-n">{unlockItem(spec())}</span>
            {/* One group: beside the name where both fit, else under it whole. A card's row says its kind already. */}
            <Show when={kind() !== "card" || (!approves() && actionWords(spec().action))}>
              <span class="vf-item-c">
                <Show when={kind() !== "card"}>
                  <span class="u-chip">{kindWord(kind())}</span>
                </Show>
                <Show when={!approves() && actionWords(spec().action)}>{(w) => <span class="u-chip">{w()}</span>}</Show>
              </span>
            </Show>
          </dd>
        </div>
        <For each={unlockFacts(spec())}>
          {([k, v]) => (
            <div class="vf-r">
              <dt>{k}</dt>
              <dd>{v}</dd>
            </div>
          )}
        </For>
        <Show when={spec().expires_at}>
          <div class="vf-r">
            <dt>{say("row.link")}</dt>
            <dd class="vf-num">{expiresWords(spec().expires_at, props.now)}</dd>
          </div>
        </Show>
      </dl>
      <Show when={save()}>
        <CardSaveRisk />
      </Show>
      <form
        class="vf-form"
        novalidate
        autocomplete="off"
        onSubmit={(e) => {
          e.preventDefault();
          void go(false);
        }}
      >
        <ProofField
          id="vf-proof"
          busy={!!busy()}
          why={why()}
          whyEnd={!denied() && tries() !== null && tries()! < 3 ? triesWords(tries()!) : undefined}
          onFilled={setFilled}
          onEdit={() => setWhy("")}
          onEnter={() => void go(false)}
          handleRef={(h) => (proof = h)}
        />
        <div class="vf-acts vf-send">
          <button type="submit" class="u-btn pri wide vpf-pri" aria-disabled={busy() || !filled() ? "true" : undefined} aria-busy={busy() === "unlock" ? "true" : undefined}>
            <Ic i="i-lock" class="u-ic" />
            <span>{say(busy() === "unlock" ? "unlock.unlocking" : save() ? "unlock.allowSaving" : spend() ? "unlock.approve" : "unlock.allow")}</span>
          </button>
          <button type="button" class="u-btn quiet wide" aria-disabled={busy() ? "true" : undefined} aria-busy={busy() === "deny" ? "true" : undefined} onClick={() => void go(true)}>
            <span>{say(busy() === "deny" ? "unlock.denying" : "unlock.deny")}</span>
          </button>
        </div>
      </form>
    </section>
  );
}

/** What came of it: unlocked for this one request, or denied. */
export function VaultUnlockDone(props: { kept: SecretIntakeKept }): JSX.Element {
  return (
    <section class="vf-card u-on-panel" data-state="done" data-mode="vault_unlock" aria-labelledby="vf-h" tabindex="-1" ref={(el) => requestAnimationFrame(() => el.isConnected && el.focus({ preventScroll: true }))}>
      <div class="vf-done-mk" data-tone={props.kept.denied ? "quiet" : undefined} aria-hidden="true">
        <Ic i={props.kept.denied ? "i-x" : "i-check"} class="u-ic" />
      </div>
      <h1 class="vf-t" id="vf-h">
        {say(props.kept.denied ? "unlock.denied" : "unlock.done")}
      </h1>
      <Show when={!props.kept.denied}>
        <p class="vf-what">{say("unlock.relocks")}</p>
      </Show>
    </section>
  );
}
