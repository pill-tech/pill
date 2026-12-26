// The computer use setup lab's page (test/cua-lab.mjs): one surface in one state, as its address says, drawn by the real
// components inside the markup of the screen they live in. `?surface=` inbox (the ask's page in Inbox), row (its row
// in Inbox's list), card (its card in a thread) or recovery (the thread's recovery card); `state=` one of
// `CUA_STATES`; `answer=` open, ready or not_now; `ro=1` read only; `err=` the failed step's error kind; `mode=` ink
// or paper. `window.__cuaLab` says what it drew once it is drawn.

import { render } from "@solidjs/web";
import { For, Show } from "solid-js";
import "virtual:cua-lab-css";
import sprite from "../../../src/design/sprite.svg?raw";
import { ComputerUsePart } from "../../../src/asks/ComputerUsePart";
import { CuaAccessPanel } from "../../../src/cua/CuaAccessPanel";
import { cuaRowWords } from "../../../src/asks/rowAnswer";
import { Ic } from "../../../src/ui";
import { CUA_MACHINE, CUA_NODE, CUA_THREAD, cuaAsk, cuaFailedStep, cuaHealth, cuaNode } from "../../../src/demo/cuaFixtures";
import type { CuaAnswer, CuaState } from "../../../src/demo/cuaFixtures";

const q = new URLSearchParams(location.search);
const surface = q.get("surface") ?? "inbox";
const state = (q.get("state") ?? "needs") as CuaState;
const answer = (q.get("answer") ?? "open") as CuaAnswer;
const ro = q.get("ro") === "1";
const err = (q.get("err") ?? "missing_permission") as Parameters<typeof cuaFailedStep>[0];
const mode = q.get("mode") === "paper" ? "paper" : "ink";
const phone = innerWidth <= 600;

document.documentElement.dataset.mode = mode;
// The app locks its document to one screen for iOS (`app.css`: html and body 100% and hidden, body fixed with inset 0,
// #root 100%). The lab draws the whole column instead, so a capture beyond the viewport is never cut at one screen.
Object.assign(document.documentElement.style, { height: "auto", overflow: "visible" });
Object.assign(document.body.style, { position: "static", inset: "auto", height: "auto", overflow: "visible" });
const rootEl = document.getElementById("root");
if (rootEl) Object.assign(rootEl.style, { height: "auto", overflow: "visible" });
if (phone) document.documentElement.dataset.uAt = "phone";
const node = cuaNode(state);
const ask = cuaAsk(answer);
(globalThis as { __cua?: unknown }).__cua = {
  rows: { node: node ? { [CUA_NODE]: node } : {}, ask: { [String(ask.id)]: ask }, thread: { [CUA_THREAD]: { id: CUA_THREAD, title: "November invoices", node: CUA_NODE } } },
  list: { workspace: [{ id: "wsp_lab", local_node: "" }], node: node ? [node] : [] },
  health: cuaHealth(state !== "offline"),
  sent: [],
  went: [],
};

const holder = document.createElement("div");
holder.style.display = "none";
holder.innerHTML = sprite;
document.body.prepend(holder);

// The app's frame, its own grid let go: the lab draws one screen's column, not the shell around it.
const Shell = (p: { children: unknown }) => (
  // Every box of the frame grows with what it holds (`.bd` 100%, `.main` and `.th` their own scrollers in the app): the
  // lab draws the whole column, so nothing past one screen is cut (Step 3, V-P1-3).
  <div class="bd" style={{ height: "auto", overflow: "visible" }}>
    <div class={phone ? "scr pd app r27 phn" : "scr pd app r27"} data-mode={mode} style={{ display: "block", height: "auto", "min-height": "100dvh", overflow: "visible" }}>
      {p.children as never}
    </div>
  </div>
);

/** The ask's page in Inbox: its title, then the part as its own section (`AskView.tsx`). */
const InboxPage = () => (
  <div class="main nar akv" data-ask={String(ask.id)} style={{ "grid-area": "auto", height: "auto", overflow: "visible" }}>
    <Show when={phone}>
      <header class="pgh">
        <button type="button" class="ib akv-bk" aria-label="Back">
          <Ic i="i-back" />
        </button>
        <h1 class="tt who one akv-t">{String(ask.title)}</h1>
      </header>
    </Show>
    <Show when={!phone}>
      <nav class="akv-nav" aria-label="Back">
        <button type="button" class="lk akv-bk">
          <Ic i="i-back" class="ic s" />
          Inbox
        </button>
      </nav>
    </Show>
    <article class="akv-a" aria-labelledby="lab-h">
      <header class="akv-h">
        <Show when={!phone}>
          <h1 class="tt akv-t" id="lab-h">
            {String(ask.title)}
          </h1>
        </Show>
        <p class="akv-ctx">{String((ask.brief as { context: string }).context)}</p>
      </header>
      <div class="akv-parts">
        <section class="akv-pt akq" data-part="cu" aria-labelledby="lab-cu-h">
          <h2 class="akq-h" id="lab-cu-h" tabindex="-1">
            <span class="akv-q">Set up computer use</span>
          </h2>
          <div class="akq-b">
            <ComputerUsePart ask={ask} part={(ask.parts as Record<string, unknown>[])[0]!} heading={false} live={!ro && answer === "open"} />
          </div>
        </section>
      </div>
    </article>
  </div>
);

/** Its row in Inbox's list (`NeedsYou.tsx`), between two others. */
const InboxRow = () => {
  const rows = [
    { id: "a1", title: "Approve the staging deploy", an: "Approve", who: "Workhorse", at: "2m" },
    { id: String(ask.id), title: String(ask.title), an: "", who: "Workhorse", at: "Now", cua: true },
    { id: "a3", title: "Which plan should the team move to?", an: "Team plan", who: "Hive", at: "1h" },
  ];
  return (
    <div class="main akn" style={{ "grid-area": "auto", height: "auto", overflow: "visible" }}>
      <h1 class="tt who">Inbox</h1>
      <section class="gp" data-group="lab">
        <ul class="al akrl">
          <For each={rows}>
            {(r) => (
              <li data-ask-id={r.id} class={r.cua ? "akr" : "akr tk"}>
                <button type="button" class="ar akr" data-ask={r.id}>
                  <span class="akr-pi" aria-hidden="true">
                    <Ic i="i-home" class="ic s" />
                  </span>
                  <span class="l1 akr-t">
                    <span class="pal-t">{r.title}</span>
                  </span>
                  <Show
                    when={!r.cua}
                    fallback={
                      <span class="akr-an akr-no">
                        <Ic i="i-laptop" class="ic s akr-key" />
                        {cuaRowWords(CUA_MACHINE)}
                      </span>
                    }
                  >
                    <span class="akr-an">
                      <span class="akr-a1">
                        <span class="rt">{r.an}</span>
                      </span>
                    </span>
                  </Show>
                  <span class="l2">
                    <span class="akr-who">{r.who}</span>
                  </span>
                  <span class="akr-at num">{r.at}</span>
                </button>
                <Show when={!r.cua}>
                  <button type="button" class="u-ib ib apr" aria-label={`Approve: ${r.title}`}>
                    <Ic i="i-check" class="ic s" />
                  </button>
                </Show>
              </li>
            )}
          </For>
        </ul>
      </section>
    </div>
  );
};

/** A thread's flow: the member's message, the agent's words, then what the surface draws at the end. */
const ThreadFlow = (p: { children: unknown }) => (
  <section class="th pane" style={{ "min-height": "100dvh", height: "auto", overflow: "visible" }}>
    <div class="msgs" style={{ height: "auto", overflow: "visible" }}>
      <div class="tl" style={{ "max-width": "768px", "margin-inline": "auto", padding: phone ? "12px 16px" : "16px 24px", display: "grid", gap: "16px" }}>
        <div class="me">
          <p class="bub">Download the November invoice from the billing portal and file it with the others</p>
        </div>
        <div class="ag">
          <p>The billing portal has no API, so I'll do this on the screen of {CUA_MACHINE}.</p>
        </div>
        {p.children as never}
      </div>
    </div>
  </section>
);

const Card = () => (
  <ThreadFlow>
    <article class="ask" aria-label={String(ask.title)}>
      <h3>
        <span>{String(ask.title)}</span>
      </h3>
      <p class="q wh">Workhorse in this thread</p>
      <div class="pt">
        <ComputerUsePart
          ask={ask}
          part={(ask.parts as Record<string, unknown>[])[0]!}
          inline
          heading={false}
          live={!ro && answer === "open"}
          trail={
            <span class="ask-trail">
              <button type="button" class="lk ask-src">
                <Ic i="i-open" class="ic s" />
                Open thread
              </button>
              <button type="button" class="lk ask-dms">
                Dismiss
              </button>
            </span>
          }
        />
      </div>
    </article>
  </ThreadFlow>
);

const Recovery = () => (
  <ThreadFlow>
    <div class="al cua-al">
      <span class="alc">
        <Ic i="i-fault" class="ic s" />
      </span>
      <span>{String(cuaFailedStep(err).summary)}: Failed</span>
    </div>
    <div class="cua-end">
      <section class="cua-rc" data-error={err} aria-labelledby="cua-rc-lab-t">
        <CuaAccessPanel id="cua-rc-lab" node={node ? CUA_NODE : null} mode="recovery" readOnly={ro} thread={CUA_THREAD} />
      </section>
    </div>
  </ThreadFlow>
);

const root = document.getElementById("root")!;
render(
  () => (
    <Shell>
      {surface === "row" ? <InboxRow /> : surface === "card" ? <Card /> : surface === "recovery" ? <Recovery /> : <InboxPage />}
    </Shell>
  ),
  root,
);
requestAnimationFrame(() => requestAnimationFrame(() => ((window as { __cuaLab?: unknown }).__cuaLab = { surface, state, answer, ro, err, mode, phone })));
