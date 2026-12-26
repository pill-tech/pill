// The models a role turns to while its own is down or refuses, in the order it tries them: each a line with its place
// in that order, taken off by its own press, and one more added at the end from the one model picker. With none, the
// role waits for its own model. Only the member adds one: nothing here offers or picks a model by itself.

import { For, Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { HarnessMark } from "../kit/ModelPicker";
import { effortWord, speedWord } from "../kit/modelPick";
import { pickFallback, unsent } from "../settings/effortPick";
import type { FallbackPick, FallbackSession, Picked } from "../settings/effortPick";
import { Picker } from "../thread/Picker";
import { Ic } from "../ui";

/** A change to a role's fallbacks, made to the list as it stands when the change goes: one just taken off never comes back with it. */
export type FallbackEdit = (from: readonly FallbackPick[]) => FallbackPick[];

/** `put`: makes a change to the list, and answers whether it was taken. */
export function FallbackList(props: { label: string; list: readonly FallbackPick[]; put: (edit: FallbackEdit) => Promise<boolean> }): JSX.Element {
  // What the open picker has picked so far: a later model there takes the place of one it added. Gone when it closes.
  let session: FallbackSession | null = null;
  const [shown, setShown] = createSignal<Picked | null>(null);
  const take = ({ model, harness }: FallbackPick) => void props.put((from) => from.filter((x) => x.model !== model || x.harness !== harness));
  return (
    <span class="rp-fb">
      <Show when={props.list.length > 0}>
        <ol aria-label={`Fallbacks for ${props.label}, in order`}>
          <For each={props.list} keyed={(f) => `${f.harness ?? ""}/${f.model}`}>
            {(f, i) => (
              <li>
                <span class="rp-fb-i num" aria-hidden="true">
                  {i() + 1}
                </span>
                <HarnessMark harness={f().harness} />
                <span class="rp-fb-m">{f().model}</span>
                <Show when={[effortWord(f().effort), speedWord(f().speed)].filter(Boolean).join(" ")}>{(w) => <span class="rp-fb-e">{w()}</span>}</Show>
                <button type="button" class="u-ib" aria-label={`Remove fallback ${f().model}`} onClick={() => take(f())}>
                  <Ic i="i-x" class="u-ic" />
                </button>
              </li>
            )}
          </For>
        </ol>
      </Show>
      <span class="rxm">
        <span class="cr mc">
          <Picker
            placeless
            none="Add fallback"
            label={`Add a fallback for ${props.label}`}
            value={{ model: shown()?.model ?? null, harness: shown()?.harness ?? null, effort: shown()?.effort ?? null, speed: shown()?.speed ?? null, place: null }}
            onChange={(c) => {
              const before = session;
              const picked = pickFallback(props.list, before, c);
              session = picked.session;
              setShown(picked.shown);
              if (!picked.next) return;
              const sent = picked.session?.sent ?? null;
              // Refused or lost: picking it again sends it again, rather than counting as no change.
              void props.put((from) => pickFallback(from, before && { ...before, sent: null }, c).next ?? [...from]).then((ok) => {
                if (!ok) session = unsent(session, sent);
              });
            }}
            onClose={() => {
              session = null;
              setShown(null);
            }}
          />
        </span>
      </span>
    </span>
  );
}
