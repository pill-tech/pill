// Handed to an agent the member already runs: one prompt of real `pill-hub` commands, and what it has done so far, read
// from the workspace's own rows as each lands. What only the member can do opens in place. The cap comes down as it goes.

import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { copyText } from "../../clipboard";
import { announce } from "../../shell/Announcer";
import { onHubsComputer } from "../../shell/link";
import { harnessName, str } from "../../ui";
import { agentPrompt, shippedHarness } from "../data";
import { checklist, namedByCopy } from "../state";
import { setProgress } from "../live";
import type { Setup } from "../live";
import { HarnessAuth } from "../HarnessesStep";
import { PairRequests } from "../DevicesStep";
import { Go, I, narrow, openOnboarding } from "../parts";
import { Pane } from "./parts";

const COPIED_MS = 1800;

/** The agent's lines, from the workspace's rows. */
export const agentRows = (s: Setup) =>
  checklist({
    wantName: s.name(),
    name: s.name(),
    ready: s.ready().map((h) => harnessName(str(h.name))),
    signInWaiting: s.signInHarnesses().length > 0,
    unready: s.unready().map(harnessName),
    named: s.named(),
    relayOn: s.conn().relayOn,
    relayReady: s.conn().relayReady,
    paired: s.others().map((d) => str(d.name) || "A device"),
    pairWaiting: s.waiting().length > 0,
  });

export function Agent(props: { s: Setup }): JSX.Element {
  const s = props.s;
  const prompt = createMemo(() => agentPrompt(s.name(), s.cli(), { memory: s.memory.offered() }));
  const remote = () => narrow() || !onHubsComputer();
  const [copied, setCopied] = createSignal<"" | "yes" | "no">("", { ownedWrite: true });
  let timer: ReturnType<typeof setTimeout> | undefined;
  let pre: HTMLPreElement | undefined;
  const copy = async () => {
    const ok = await copyText(prompt());
    clearTimeout(timer);
    // Handed over with the name the workspace already carries: named.
    if (namedByCopy(s.name(), s.name())) setProgress((p) => (p.nameDone ? p : { ...p, nameDone: true }));
    setCopied(ok ? "yes" : "no");
    if (!ok && pre) getSelection()?.selectAllChildren(pre);
    timer = setTimeout(() => setCopied(""), ok ? COPIED_MS : COPIED_MS * 4);
  };
  onCleanup(() => clearTimeout(timer));
  const rows = createMemo(() => agentRows(s));
  const all = () => rows().every((r) => r.done);
  let said = false;
  createEffect(all, (done) => {
    if (done && !said) announce("Your agent is done");
    said = done;
  });
  const waits = () => s.signInHarnesses()[0] ?? s.unready()[0] ?? "";
  return (
    <Pane
      h="Hand it to your agent"
      lede={`Paste this into Claude Code, Codex or Cursor${remote() ? ` on ${s.machine() || "the computer Pill runs on"}` : ""}.`}
      acts={
        <>
          <button type="button" class={{ "onb-btn onb-copy": true, pri: !all() }} onClick={() => void copy()}>
            <I i={copied() === "yes" ? "i-check" : "i-copy"} s />
            {copied() === "yes" ? "Copied" : "Copy prompt"}
          </button>
          <button type="button" class={{ "onb-btn": true, pri: all(), q: !all() }} onClick={() => openOnboarding("ready")}>
            Continue
          </button>
          <span class="onb-why" role="status">
            {copied() === "no" ? "Copying is not allowed here. The prompt is selected." : ""}
          </span>
        </>
      }
    >
      <div class="onb-prompt ofl-prompt">
        <pre ref={(el: HTMLPreElement) => (pre = el)} tabindex="0" aria-label="The prompt to paste">
          {prompt()}
        </pre>
      </div>
      <ul class="onb-ck ofl-ck" aria-label="What your agent has done">
        <For each={rows()} keyed={(r) => r.id}>
          {(r) => (
            <li class={r().done ? "on" : undefined} data-check={r().id} data-done={r().done ? "" : undefined}>
              <span class="ofl-tick">
                <Show when={r().done}>
                  <I i="i-check" s />
                </Show>
              </span>
              <b>{r().title}</b>
              <Show when={r().done || r().need} fallback={<Go step={r().id === "name" ? "assistant" : r().id === "harness" ? "harnesses" : "devices"} class="onb-lk">Do it here</Go>}>
                <small>{r().state}</small>
              </Show>
              <Show when={r().need === "sign-in" && waits()}>
                <div class="sub onb-hx">
                  <HarnessAuth harness={waits()} label={shippedHarness(waits())?.label ?? harnessName(waits())} s={s} direct />
                </div>
              </Show>
              <Show when={r().need === "approve"}>
                <div class="sub">
                  <PairRequests s={s} />
                </div>
              </Show>
            </li>
          )}
        </For>
      </ul>
    </Pane>
  );
}
