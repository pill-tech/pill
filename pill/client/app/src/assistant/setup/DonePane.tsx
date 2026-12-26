// Done (7.7): a check mark, "{channel} is connected", one line on how to write to it, "New senders" as one segmented
// control on both frames with one line under it for what the chosen rule does (the three shipped choices and words,
// ruling 12; sent as `assistant.line.update`), the plan, then "Done" and, quiet, "Add another channel". A channel that
// reaches only its owner says "Who can write: Only you." in place of "New senders". On the phone the bar already says
// it is connected, so the body does not say it again. Done leaves for the channel's own row, which reads "Connected".

import { For, Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Btn } from "../../kit/Button";
import { Seg } from "../../kit/Field";
import { phone } from "../../kit/frame";
import { Ic } from "../../ui";
import type { UnknownMode } from "../logic";
import { Seal } from "../../kit/Seal";
import { plays } from "../../kit/pieces";
import { Pic } from "./ChooseStep";
import { Tips } from "./HowTo";
import { Acts } from "./Step";
import { NEW_SENDER_RULES, WORDS, doneHeading, doneLine, planLines } from "./setupWords";
import type { Checked, Entry } from "./setupWords";

export function DonePane(props: {
  entry: Entry;
  channel: string;
  own: string | null;
  account: string | null;
  checked: Checked | null;
  rule: UnknownMode;
  onRule: (mode: UnknownMode) => void;
  onDone: () => void;
  onAnother: () => void;
}): JSX.Element {
  let wordsEl: HTMLDivElement | undefined;
  const self = () => props.entry.audience === "self_only";
  const plan = () => planLines(props.checked ?? { ok: true });
  const sub = () => NEW_SENDER_RULES.find((r) => r.mode === props.rule)?.sub ?? "";
  // With a plan shown, the plan says what is limited; without one, the catalog's tips do.
  const tips = () => (plan() ? [] : props.entry.tips.filter((t) => !(self() && /only you/i.test(t.title))));
  return (
    <section class="uw-done" aria-label={doneHeading(props.channel)}>
      <div class="uw-done-h">
        <Show
          when={plays("seal")}
          fallback={
            <span class="uw-mark" aria-hidden="true">
              <Ic i="i-check" class="u-ic" />
            </span>
          }
        >
          <Seal words={() => [...(wordsEl?.children ?? [])]}>
            <Pic entry={props.entry} />
          </Seal>
        </Show>
        <div class="uw-done-w" ref={(el: HTMLDivElement) => (wordsEl = el)}>
          <Show when={!phone()}>
            <h2 tabindex={-1} data-uw-focus="done">
              {doneHeading(props.channel)}
            </h2>
          </Show>
          <p class="uw-lead">{doneLine(props.entry, { own: props.own, account: props.account })}</p>
        </div>
      </div>
      <Show
        when={!self()}
        fallback={
          <dl class="u-facts uw-tips">
            <div>
              <dt>{WORDS.whoCanWrite}</dt>
              <dd>{WORDS.onlyYou}</dd>
            </div>
          </dl>
        }
      >
        <section class="uw-done-s" aria-labelledby="uw-ns-h">
          <h3 class="uw-h3" id="uw-ns-h">
            {WORDS.newSenders}
          </h3>
          <Seg label={WORDS.newSenders} class="uw-rule" value={props.rule} options={NEW_SENDER_RULES.map((r) => ({ value: r.mode, name: r.name }))} onChange={(v) => props.onRule(v)} />
          <p class="uw-rule-s">{sub()}</p>
        </section>
      </Show>
      <Show when={plan()}>
        {(p) => (
          <section class="uw-done-s">
            <dl class="u-facts uw-tips">
              <div>
                <dt>{WORDS.plan}</dt>
                <dd>{p().label}</dd>
              </div>
              <For each={p().missing}>
                {(m) => (
                  <div class="long">
                    <dt>{m.label}</dt>
                    <dd>{m.reason}</dd>
                  </div>
                )}
              </For>
            </dl>
          </section>
        )}
      </Show>
      <Show when={tips().length}>
        <section class="uw-done-s">
          <Tips tips={tips()} />
        </section>
      </Show>
      <Acts>
        <Btn kind="pri" onClick={() => props.onDone()}>
          {WORDS.done}
        </Btn>
        <Btn kind={phone() ? "quiet" : ""} onClick={() => props.onAnother()}>
          {WORDS.addAnother}
        </Btn>
      </Acts>
    </section>
  );
}
