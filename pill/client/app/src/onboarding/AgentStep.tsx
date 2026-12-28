// Hand it to your agent: one prompt to paste into Claude Code, Codex, Cursor or any agent that runs commands here. Every
// command in it is one `pill-hub` ships. The checklist under it is the workspace's own rows: each line ticks as the
// agent's command lands, and what only the person can do (a sign-in, approving a phone) opens in place.

import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { copyText } from "../clipboard";
import { announce } from "../shell/Announcer";
import { onHubsComputer } from "../shell/link";
import { harnessName, str } from "../ui";
import { agentPrompt, shippedHarness } from "./data";
import { checklist, namedByCopy } from "./state";
import { setProgress } from "./live";
import type { Setup } from "./live";
import { Go, I, Pane, narrow, openOnboarding } from "./parts";
import { ModeBand } from "./ModeBand";
import { HarnessAuth } from "./HarnessesStep";
import { PairRequests } from "./DevicesStep";

const COPIED_MS = 1800;

export function AgentStep(props: { s: Setup }): JSX.Element {
  const s = props.s;
  // The name the prompt asks for: the workspace's, until typed here. Only the agent sets it.
  const [typed, setTyped] = createSignal<string | null>(null, { ownedWrite: true });
  const want = () => typed() ?? s.name();
  // Every command names the hub's own CLI and folder, as the hub says them (`hub.status`'s `cli`).
  const prompt = createMemo(() => agentPrompt(want(), s.cli()));
  // The commands run on the hub's computer, which this screen may not be: a phone, another computer, a tailnet name.
  const remote = () => narrow() || !onHubsComputer();
  const [copied, setCopied] = createSignal<"" | "yes" | "no">("", { ownedWrite: true });
  let timer: ReturnType<typeof setTimeout> | undefined;
  let pre: HTMLPreElement | undefined;
  const copy = async () => {
    const ok = await copyText(prompt());
    clearTimeout(timer);
    // Handed over (copied, or selected to copy by hand) with the name the workspace already carries: named.
    if (namedByCopy(want(), s.name())) setProgress((p) => (p.nameDone ? p : { ...p, nameDone: true }));
    // Said by the status beside the button (its role is status), once: no second announcement.
    if (ok) setCopied("yes");
    else {
      // Not allowed here: the prompt is selected, to copy by hand.
      setCopied("no");
      if (pre) getSelection()?.selectAllChildren(pre);
    }
    timer = setTimeout(() => setCopied(""), ok ? COPIED_MS : COPIED_MS * 4);
  };
  onCleanup(() => clearTimeout(timer));
  const rows = createMemo(() =>
    checklist({
      wantName: want(),
      name: s.name(),
      ready: s.ready().map((h) => harnessName(str(h.name))),
      signInWaiting: s.signInHarnesses().length > 0,
      unready: s.unready().map(harnessName),
      named: s.named(),
      relayOn: s.conn().relayOn,
      relayReady: s.conn().relayReady,
      paired: s.others().map((d) => str(d.name) || "A device"),
      pairWaiting: s.waiting().length > 0,
    }),
  );
  const allDone = () => rows().every((r) => r.done);
  // Every line ticked: said once.
  let said = false;
  createEffect(allDone, (done) => {
    if (done && !said) announce("Your agent is done");
    said = done;
  });
  // The harness the person signs in now: one whose sign-in waits on them, else one added that cannot run yet.
  const waitingHarness = () => s.signInHarnesses()[0] ?? s.unready()[0] ?? "";
  return (
    <Pane
      h="Hand it to your agent"
      lede="Paste this into Claude Code, Codex, Cursor, or any agent that can run commands on the computer Pill runs on."
      band={<ModeBand agent />}
      acts={
        <button type="button" class={allDone() ? "onb-btn pri" : "onb-btn"} onClick={() => openOnboarding("ready")}>
          Continue
        </button>
      }
    >
      <div class="onb-try">
        <div class="onb-field">
          <label class="onb-lab" for="onb-aname">
            Assistant name
          </label>
          <input class="onb-in" id="onb-aname" type="text" value={want()} maxlength={40} autocomplete="off" autocorrect="off" spellcheck="false" autocapitalize="off" onInput={(e) => setTyped(e.currentTarget.value)} />
        </div>
      </div>
      <Show when={remote()}>
        <p class="onb-note onb-where">{s.machine() ? `Run this on ${s.machine()}, where Pill runs.` : "Run this on the computer Pill runs on."}</p>
      </Show>
      <div class="onb-prompt">
        <pre ref={(el: HTMLPreElement) => (pre = el)} tabindex="0" aria-label="The prompt to paste">
          {prompt()}
        </pre>
        <div class="row">
          <button type="button" class="onb-btn sm pri onb-copy" onClick={() => void copy()}>
            <I i={copied() === "yes" ? "i-check" : "i-copy"} s />
            {copied() === "yes" ? "Copied" : "Copy prompt"}
          </button>
          <span class="onb-status" role="status">
            {copied() === "yes" ? "Paste it into your agent." : copied() === "no" ? "Copying is not allowed here. The prompt is selected." : ""}
          </span>
        </div>
      </div>
      <div class="onb-grp">
        <span class="onb-lab" id="onb-l-live">
          What your agent does, live
        </span>
        <ul class="onb-ck" aria-labelledby="onb-l-live">
          <For each={rows()} keyed={(r) => r.id}>
            {(r) => (
              <li class={r().done ? "on" : undefined} data-check={r().id} data-done={r().done ? "" : undefined}>
                <I i={r().done ? "i-check" : r().need ? "i-help" : "i-minus"} s />
                <div>
                  <b>{r().title}</b>
                  <small>{r().state}</small>
                </div>
                <Go step={r().id === "name" ? "assistant" : r().id === "harness" ? "harnesses" : "devices"} class="onb-lk">
                  By hand
                </Go>
                <Show when={r().need === "sign-in" && waitingHarness()}>
                  <div class="sub onb-hx">
                    <HarnessAuth harness={waitingHarness()} label={shippedHarness(waitingHarness())?.label ?? harnessName(waitingHarness())} s={s} />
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
      </div>
    </Pane>
  );
}
