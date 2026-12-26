// The interactive asks lab's page (test/asks-interactive-lab.mjs): one surface with one ask, as its address says, drawn
// by the real components inside the markup of the screen they live in. `?surface=` inbox (the ask's page in Inbox), row
// (its list) or card (an ask's card in a thread); `scene=` model, text, bundle, setup-acct or
// setup-eng; `edited=1` the member's edits made; `mode=` ink or paper. `window.__akiLab` says what it drew once drawn.

import { render } from "@solidjs/web";
import { For, Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import "virtual:aki-lab-css";
import sprite from "../../../src/design/sprite.svg?raw";
import { ModelChoice } from "../../../src/asks/ModelPart";
import { ProposalEditor, ProposalText } from "../../../src/asks/ProposalEditor";
import { rowAnswer } from "../../../src/asks/rowAnswer";
import { heldOf, hold } from "../../../src/asks/held";
import { putDraft } from "../../../src/asks/askEditSend";
import { createProjectLabel, proposalOf } from "../../../src/asks/askEdits";
import type { Draft } from "../../../src/asks/askEdits";
import { Ic } from "../../../src/ui";
import { BUNDLE_ASK, LAB_THREAD, MODEL_ASK, TEXT_ASK, setupAsk } from "../../../src/demo/asksInteractiveFixtures";

type Rec = Record<string, unknown>;
const q = new URLSearchParams(location.search);
const surface = q.get("surface") ?? "inbox";
const scene = q.get("scene") ?? "model";
const edited = q.get("edited") === "1";
const mode = q.get("mode") === "paper" ? "paper" : "ink";
const phone = innerWidth <= 600;

document.documentElement.dataset.mode = mode;
Object.assign(document.documentElement.style, { height: "auto", overflow: "visible" });
Object.assign(document.body.style, { position: "static", inset: "auto", height: "auto", overflow: "visible" });
const rootEl = document.getElementById("root");
if (rootEl) Object.assign(rootEl.style, { height: "auto", overflow: "visible" });
if (phone) document.documentElement.dataset.uAt = "phone";

const ASKS: Record<string, Rec> = { model: MODEL_ASK, text: TEXT_ASK, bundle: BUNDLE_ASK, "setup-acct": setupAsk("accounting"), "setup-eng": setupAsk("engineering") };
const ask = ASKS[scene] ?? MODEL_ASK;
const askId = String(ask.id);
const parts = ask.parts as Rec[];
(globalThis as { __aki?: unknown }).__aki = {
  rows: { ask: Object.fromEntries(Object.values(ASKS).map((a) => [String(a.id), a])), thread: { [LAB_THREAD]: { id: LAB_THREAD, title: "Weekly planning" } } },
  sent: [],
  went: [],
};

/** The member's edits, as made on the ask: a model picked, words changed, a role's model swapped, a project renamed. */
function edit(a: Rec): void {
  const id = String(a.id);
  for (const p of a.parts as Rec[]) {
    const pid = String(p.id);
    const kind = String((p.spec as Rec).kind);
    if (kind === "model") hold(id, pid, { model: { model: "gpt-6.1-terra", harness: "codex", effort: "medium" } });
    if (kind === "text") hold(id, pid, { words: `${String((p.spec as Rec).initial)}\nFixed: notifications open the right ask.` });
    const prop = proposalOf(p);
    if (!prop) continue;
    putDraft(id, p, prop, (d: Draft): Draft => {
      if (d.kind === "role") return { ...d, model: { model: "gpt-6.1-terra", harness: "codex", effort: "high" }, at_once: 3 };
      if (d.kind === "rule") return { ...d, text: "Every change gets one reviewer, and two for anything touching billing." };
      if (d.kind === "routine") return { ...d, name: "Friday review at 4pm" };
      if (d.kind === "project_setup") {
        const s = d.draft.setup;
        return { ...d, draft: { setup: { ...s, name: `${String(s.name)} Studio` } } };
      }
      return d;
    });
  }
}
// A rows list shows the bundle edited and the others as raised.
if (edited) edit(ask);
if (surface === "row") edit(BUNDLE_ASK);

const holder = document.createElement("div");
holder.style.display = "none";
holder.innerHTML = sprite;
document.body.prepend(holder);

const Shell = (p: { children: JSX.Element }) => (
  <div class="bd" style={{ height: "auto", overflow: "visible" }}>
    <div class={phone ? "scr pd app r27 phn" : "scr pd app r27"} data-mode={mode} style={{ display: "block", height: "auto", "min-height": "100dvh", overflow: "visible" }}>
      {p.children}
    </div>
  </div>
);

const heading = (p: Rec): string => {
  const s = p.spec as Rec;
  if (s.question) return String(s.question);
  const of = (s.of ?? {}) as Rec;
  if (of.kind === "project_setup") return "Create this project?";
  return "Make this change?";
};
const yesOf = (p: Rec): string => {
  const s = p.spec as Rec;
  const of = (s.of ?? {}) as Rec;
  if (s.kind === "model") return "Choose";
  if (s.kind === "text") return "Send answer";
  if (of.kind === "project_setup") return createProjectLabel(edited);
  const c = ((of.command ?? {}) as Rec).name;
  return c === "rule.add" ? "Add rule" : c === "role.create" ? "Create role" : of.kind === "routine" ? "Create routine" : "Make it";
};

/** What a part draws to be answered: the model's picker, the proposal's words, or its fields. */
const PartBody = (p: { part: Rec; id: string }) => {
  const kind = String((p.part.spec as Rec).kind);
  return (
    <Show when={kind === "model"} fallback={<Show when={kind === "text"} fallback={<ProposalEditor ask={askId} part={p.part} id={p.id} />}><ProposalText ask={askId} part={p.part} id={p.id} /></Show>}>
      <ModelChoice ask={askId} part={p.part} id={p.id} />
    </Show>
  );
};

/** The ask's page in Inbox: its title, its context, every part as its own section, then the answer bar. */
const InboxPage = () => (
  <div class="main nar akv" data-ask={askId} style={{ "grid-area": "auto", height: "auto", overflow: "visible" }}>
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
        <div class="akv-m">
          <Show when={ask.record_raised}>
            <span class="ntc">{String(((ask.parts as Rec[])[0]!.spec as Rec).of && (((ask.parts as Rec[])[0]!.spec as Rec).of as Rec).kind === "project_setup" ? "Project" : "Setting")}</span>
          </Show>
          <span class="q akv-from">Hive in Weekly planning</span>
        </div>
        <p class="akv-ctx">{String((ask.brief as Rec).context)}</p>
      </header>
      <div class="akv-b">
        <div class="akv-parts">
          <For each={parts}>
            {(p, i) => (
              <section class="akv-pt akq" data-part={String(p.id)} aria-labelledby={`lab-${String(p.id)}-h`}>
                <h2 class="akq-h" id={`lab-${String(p.id)}-h`} tabindex="-1">
                  <Show when={parts.length > 1}>
                    <span class="n num">{i() + 1}</span>
                  </Show>
                  <span class="akv-q">{heading(p)}</span>
                </h2>
                <div class="akq-b">
                  <PartBody part={p} id={`lab-${String(p.id)}`} />
                </div>
              </section>
            )}
          </For>
        </div>
      </div>
      <div class="akb" role="group" aria-label="Your answer">
        <div class="akb-row">
          <Show when={String((parts[0]!.spec as Rec).kind) !== "text"}>
            <div class="akf-w akb-f">
              <div class="akf-r">
                <label class="akf">
                  <span class="sr">Add a comment</span>
                  <textarea rows={1} placeholder="Add a comment" />
                </label>
              </div>
            </div>
          </Show>
          <div class="acts akb-acts">
            <button type="button" class="btn pri">
              {parts.length > 1 ? `Send ${parts.length} answers` : yesOf(parts[0]!)}
            </button>
            <Show when={parts.length === 1 && String((parts[0]!.spec as Rec).kind) === "change"}>
              <button type="button" class="btn">
                Not now
              </button>
            </Show>
          </div>
        </div>
      </div>
    </article>
  </div>
);

/** Inbox's list: each fixture ask's row, as `rowAnswer` prints and ticks it. */
const InboxRows = () => {
  const list = [MODEL_ASK, BUNDLE_ASK, setupAsk("engineering"), setupAsk("accounting"), TEXT_ASK];
  return (
    <div class="main akn" style={{ "grid-area": "auto", height: "auto", overflow: "visible" }}>
      <h1 class="tt who">Inbox</h1>
      <section class="gp" data-group="lab">
        <ul class="al akrl">
          <For each={list}>
            {(a) => {
              // The row reads what each part holds, as Inbox does.
              const r = rowAnswer(a, (part) => heldOf(String(a.id), part));
              return (
                <li data-ask-id={String(a.id)} class={r.ok ? "akr tk" : "akr"}>
                  <button type="button" class="ar akr" data-ask={String(a.id)}>
                    <span class="akr-pi" aria-hidden="true">
                      <Ic i="i-home" class="ic s" />
                    </span>
                    <span class="l1 akr-t">
                      <span class="pal-t">{String(a.title)}</span>
                    </span>
                    <Show when={r.ok} fallback={<span class="akr-an akr-no">{r.ok ? "" : r.why}</span>}>
                      <span class="akr-an">
                        <span class="akr-a1">
                          <span class="rt">{r.ok ? r.says[0] : ""}</span>
                        </span>
                        <Show when={r.ok && r.own}>
                          <span class="akr-own q">{r.ok ? r.own : ""}</span>
                        </Show>
                      </span>
                    </Show>
                    <span class="l2">
                      <span class="akr-who">Hive</span>
                    </span>
                    <span class="akr-at num">2m</span>
                  </button>
                  <Show when={r.ok}>
                    <button type="button" class="u-ib ib apr" aria-label={`Approve: ${String(a.title)}`}>
                      <Ic i="i-check" class="ic s" />
                    </button>
                  </Show>
                </li>
              );
            }}
          </For>
        </ul>
      </section>
    </div>
  );
};

/** A thread's flow, then the ask's card at its end. */
const Card = () => (
  <section class="th pane" style={{ "min-height": "100dvh", height: "auto", overflow: "visible" }}>
    <div class="msgs" style={{ height: "auto", overflow: "visible" }}>
      <div class="tl" style={{ "max-width": "768px", "margin-inline": "auto", padding: phone ? "12px 16px" : "16px 24px", display: "grid", gap: "16px" }}>
        <div class="me">
          <p class="bub">Set this up for me, I'll check it in the ask</p>
        </div>
        <div class="ag">
          <p>Here is everything in one place. Change anything before you confirm.</p>
        </div>
        <article class="ask" aria-label={String(ask.title)}>
          <h3>
            <span>{String(ask.title)}</span>
          </h3>
          <p class="q wh">Hive in this thread</p>
          <For each={parts}>
            {(p) => (
              <div class="pt">
                <PartBody part={p} id={`card-${String(p.id)}`} />
                <div class="acts">
                  <button type="button" class="btn pri">
                    {yesOf(p)}
                  </button>
                  <Show when={String((p.spec as Rec).kind) === "change"}>
                    <button type="button" class="btn">
                      Not now
                    </button>
                  </Show>
                  <button type="button" class="lk">
                    Answer in words
                  </button>
                  <span class="ask-trail">
                    <button type="button" class="lk ask-src">
                      <Ic i="i-open" class="ic s" />
                      Open thread
                    </button>
                  </span>
                </div>
              </div>
            )}
          </For>
        </article>
      </div>
    </div>
  </section>
);

render(
  () => <Shell>{surface === "row" ? <InboxRows /> : surface === "card" ? <Card /> : <InboxPage />}</Shell>,
  document.getElementById("root")!,
);
requestAnimationFrame(() => requestAnimationFrame(() => ((window as { __akiLab?: unknown }).__akiLab = { surface, scene, edited, mode, phone })));
