// What `channel.check` last said of the channel on an open page, kept in step with the hub. Its Health row says that a
// channel is at fault and why, never which field: the check names that. So the check is asked for each fault the hub
// reports, one it knew of as the page opened and one that arrives while the page is open alike. A check starts the plugin
// afresh and cannot see all that the running one has met (a line its provider restricts, another program on its keys):
// one nobody asked for may name the field, never say that the hub's fault is over.

import { createEffect, createSignal } from "solid-js";
import type { Accessor } from "solid-js";

export interface LiveCheck<T> {
  /** The last answer the hub's word since has not overtaken. One that passed while the hub keeps a fault: the member's. */
  checked: Accessor<T | null>;
  checking: Accessor<boolean>;
  /** Asks again. With one out, the member's is asked after it, whose answer is dropped. `quiet`: nobody asked, so a failure is not told. */
  check: (quiet: boolean) => Promise<void>;
}

/**
 * `fault` names the fault the hub reports now ("" for none, `faultOf`), `foundAt` when it last found it (`faultFoundAt`).
 * `ask` sends the check, of the channel as it is then: null when it could not be made. `failed` tells of a check the
 * member asked for that failed.
 */
export function liveCheck<T extends { ok: boolean }>(p: { fault: Accessor<string>; foundAt: Accessor<string>; can: () => boolean; ask: () => Promise<T | null>; failed: () => void }): LiveCheck<T> {
  const [checked, setChecked] = createSignal<T | null>(null, { ownedWrite: true });
  const [checking, setChecking] = createSignal(false, { ownedWrite: true });
  // Beside the signal, which reads as it was until the next flush.
  let out = false;
  // The member asked while one was out: that one may have been sent what a save has changed since.
  let again = false;
  // The fault as the member last asked; null: the page asks by itself.
  let asked: string | null = null;
  const check = async (quiet: boolean) => {
    if (!p.can()) return;
    if (!quiet) {
      asked = p.fault();
      again = out;
    }
    if (out) return;
    out = true;
    setChecking(true);
    let of: string;
    let got: T | null;
    // It passed for the member, and the hub found the fault they asked about again since it was asked.
    let overtaken: boolean;
    let tries = 0;
    // A fault that arrived while a check was out may not be the one it looked at: asked once more, as for the member. One
    // overtaken is asked again too, but once: a plugin that runs may say its fault every few seconds, faster than a check.
    do {
      again = false;
      of = p.fault();
      const found = p.foundAt();
      got = await p.ask();
      overtaken = !!got?.ok && !!p.foundAt() && p.foundAt() !== found && asked === p.fault();
    } while (p.can() && (again || (p.fault() && p.fault() !== of) || (overtaken && ++tries === 1)));
    const by = asked;
    const now = p.fault();
    asked = null;
    out = false;
    setChecking(false);
    // Passed: over the fault the member asked about, never one they did not. Failed: not once the hub says it is well.
    if (got && (got.ok ? now && now !== by : !now)) return;
    // Overtaken both times: the hub's fault stands, with no field, as an earlier answer named one that has passed since.
    if (overtaken) return void setChecked(null);
    if (got) setChecked(() => got);
    if (!got?.ok && by !== null) p.failed();
  };
  createEffect(p.fault, (now) => {
    // A new fault overtakes any answer, a passed one too; a recovery only one that failed.
    setChecked((was) => (now || !was?.ok ? null : was));
    if (now) void check(true);
  });
  createEffect(p.foundAt, (at) => {
    // The same fault, found again after a check passed: it is not over, and is asked about as a new one is.
    if (!at || !checked()?.ok) return;
    setChecked(null);
    void check(true);
  });
  return { checked, checking, check };
}
