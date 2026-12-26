// The tour, and the two steps that bracket the setup work: the welcome and its five ideas (played out in a sample
// workspace beside them), naming the assistant (the workspace's real name, `workspace.name_assistant`), and Ready (the
// workspace's real assistant, harnesses, devices and pill.link).

import { For, Show, createEffect } from "solid-js";
import type { JSX } from "@solidjs/web";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { harnessName, str } from "../ui";
import { BEATS, BEAT_COUNT, DIAL, FACTS, PLUGS, RUNS_ON } from "./data";
import { and, freshTour } from "./state";
import { progress, setProgress } from "./live";
import type { Setup } from "./live";
import { act, sending } from "./tour";
import { Go, I, Lab, Lanes, Pane, Seg, narrow, openOnboarding, upTo } from "./parts";
import { ModeBand } from "./ModeBand";
import { resetTour } from "./tour";
import { closeOnboarding, sealedBefore } from "./host";
import { draft, nameState, nameWhy, saveName, setDraft, setNameState } from "./name";
import { AssistantAvatar, AssistantPicturePlaceholder, useAssistantPictureEdit } from "../assistant/AssistantAvatar";
import { Seal } from "../kit/Seal";
import { REVIEW, plays, sampleReady } from "../kit/pieces";
import { useSettings } from "../settings/Settings";
import { generalDrawn } from "../settings/find";
import { paletteFor } from "../appearance/palettes";
import { appearanceOffered, synced } from "../appearance/store";
import { settingsAt } from "../route";

// ------------------------------------------------------------ the welcome

const TOC = BEATS.map((b, i) => [b.h, i + 1] as const);
const FACT_CHIPS = FACTS.map((f, i) => [f, i] as const);
const PLUG_CHIPS = Object.entries(PLUGS);

export function Welcome(): JSX.Element {
  return (
    <Pane
      h="Welcome to Pill"
      lede="One hive mind for all your agents, on your own machine."
      acts={
        <>
          <Go step="how" beat={1} class="onb-btn pri">
            See how it works
          </Go>
          <Go step="assistant" class="onb-btn q">
            Skip to setup
          </Go>
        </>
      }
      after={
        <Go step="agent" class="onb-lk u">
          Or let an agent you already use set it up
        </Go>
      }
    >
      <div class="onb-try">
        <Lab id="onb-l-ideas">Five ideas</Lab>
        <ol class="onb-toc" aria-labelledby="onb-l-ideas">
          <For each={TOC}>
            {(b) => (
              <li>
                <Go step="how" beat={b[1]}>
                  <span class="num">{b[1]}</span>
                  <span>{b[0]}</span>
                </Go>
              </li>
            )}
          </For>
        </ol>
      </div>
    </Pane>
  );
}

// ------------------------------------------------------------ the five ideas

function Try(props: { n: number }): JSX.Element {
  const t = () => progress().tour;
  return (
    <>
      <Show when={props.n === 1}>
        <div class="onb-try">
          <Lab id="onb-l-fact">Tell Hive something</Lab>
          <div class="onb-chips" role="group" aria-labelledby="onb-l-fact">
            <For each={FACT_CHIPS}>
              {(f) => {
                const told = () => t().facts.includes(f[1]);
                return (
                  <button type="button" class="onb-chip" aria-disabled={told() ? "true" : undefined} onClick={() => !told() && act.fact(f[1])}>
                    <Show when={told()}>
                      <I i="i-check" s />
                    </Show>
                    {f[0]}
                  </button>
                );
              }}
            </For>
          </div>
        </div>
      </Show>
      <Show when={props.n === 2}>
        <Beat2 />
      </Show>
      <Show when={props.n === 3}>
        <div class="onb-try">
          <Seg label="Place" value={t().place} options={[["home", "Home"], ["project", "A project"]]} onPick={(v) => act.place(v as "home" | "project")} />
          <p class="onb-note">Press @ in the composer to pick a {t().place === "home" ? "model" : "role"}.</p>
        </div>
      </Show>
      <Show when={props.n === 4}>
        <div class="onb-try g">
          <div>
            <Lab id="onb-l-hive">Hive runs on</Lab>
            <Seg label="Hive runs on" value={t().runsOn.hive} options={RUNS_ON} onPick={(v) => act.runs("hive", v)} />
          </div>
          <div>
            <Lab id="onb-l-wh">Workhorse runs on</Lab>
            <Seg label="Workhorse runs on" value={t().runsOn.workhorse} options={RUNS_ON} onPick={(v) => act.runs("workhorse", v)} />
          </div>
        </div>
        <p class="onb-note">Add a role from the list when a job calls for one.</p>
      </Show>
      <Show when={props.n === 5}>
        <div class="onb-try">
          <Lab id="onb-l-plug">Ask for</Lab>
          <div class="onb-chips" role="group" aria-labelledby="onb-l-plug">
            <For each={PLUG_CHIPS}>
              {([id, p]) => {
                const on = () => t().plugged.includes(id);
                const drafting = () => t().plug === id && !sending();
                return (
                  <button type="button" class="onb-chip" aria-disabled={on() ? "true" : undefined} aria-pressed={on() ? undefined : drafting() ? "true" : "false"} onClick={() => !on() && act.plug(id)}>
                    <I i={on() ? "i-check" : p.icon} s />
                    {p.label}
                  </button>
                );
              }}
            </For>
          </div>
          <p class="onb-note">{t().plug && !sending() ? "The draft is yours to edit. Nothing goes out until you send it." : "Pick one. Pill drafts the request and you send it."}</p>
        </div>
      </Show>
    </>
  );
}

function Beat2(): JSX.Element {
  const t = () => progress().tour;
  // A phone shows the list of discussions first; a wider screen opens one beside the list.
  const disc = () => (narrow() ? "list" : t().b2 !== "needs" && t().b2 !== "list" ? t().b2 : "booking");
  const needs = () => t().b2 === "needs";
  return (
    <>
      <div class="onb-try">
        <Seg label="Place" value={needs() ? "needs" : "discs"} options={[["needs", "Inbox"], ["discs", "Discussions"]]} onPick={(v) => act.b2(v === "needs" ? "needs" : disc())} />
      </div>
      <Show when={needs()} fallback={<p class="onb-note">Both run at once. Open one and tell it where to go.</p>}>
        <div class="onb-try">
          <Lab id="onb-l-dial">How much agents ask first</Lab>
          <SegmentedControl class="onb-opts" orientation="vertical" aria-labelledby="onb-l-dial" value={t().dial} onValueChange={(v: string | null) => v && act.dial(v)}>
            <For each={DIAL}>
              {(d) => (
                <SegmentedControlItem value={d[0]}>
                  <I i="i-check" s />
                  <span>{d[1]}</span>
                </SegmentedControlItem>
              )}
            </For>
          </SegmentedControl>
          <p class="onb-note">Some things always ask: spending money, acting outside Pill, changing the rules, and anything that can't be undone.</p>
        </div>
      </Show>
    </>
  );
}

export function BeatStep(props: { n: number }): JSX.Element {
  const b = () => BEATS[props.n - 1]!;
  // Reaching the last idea is the tour done.
  createEffect(
    () => props.n,
    (n) => {
      if (n === BEAT_COUNT && !progress().tourDone) setProgress((p) => ({ ...p, tourDone: true }));
    },
  );
  return (
    <Pane
      h={b().h}
      lede={b().lede}
      band={narrow() ? undefined : <Lanes states={upTo(props.n)} label={`Idea ${props.n} of ${BEAT_COUNT}`} />}
      acts={
        <>
          <Show
            when={props.n < BEAT_COUNT}
            fallback={
              <Go step="assistant" class="onb-btn pri">
                Set up Pill
              </Go>
            }
          >
            <Go step="how" beat={props.n + 1} class="onb-btn pri">
              Next
            </Go>
          </Show>
          <Go step={props.n > 1 ? "how" : "welcome"} beat={props.n > 1 ? props.n - 1 : undefined} class="onb-btn q">
            Back
          </Go>
        </>
      }
    >
      <Try n={props.n} />
    </Pane>
  );
}

// ------------------------------------------------------------ naming the assistant

export function AssistantStep(props: { s: Setup }): JSX.Element {
  const settings = useSettings();
  const current = () => props.s.name();
  const value = () => draft() ?? current();
  // The typed name leaves the field only once the workspace carries it.
  createEffect(
    () => nameState() === "saved" && draft() !== null && draft()!.trim() === current(),
    (synced) => void (synced && setDraft(null)),
  );
  const edit = (v: string) => {
    setDraft(v);
    if (nameState() !== "saving") setNameState("idle");
  };
  const next = async () => {
    if (!(await saveName())) return;
    setProgress((p) => ({ ...p, nameDone: true }));
    openOnboarding("harnesses");
  };
  return (
    <Pane
      h="Name your assistant"
      lede="It is the one you message, from here or from your phone. It knows what every agent knows."
      band={<ModeBand agent={false} />}
      acts={
        <>
          <button type="button" class="onb-btn pri" onClick={() => void next()}>
            Continue
          </button>
          <button
            type="button"
            class="onb-btn q"
            onClick={() => {
              setProgress((p) => ({ ...p, skipped: { ...p.skipped, assistant: true } }));
              openOnboarding("harnesses");
            }}
          >
            Skip for now
          </button>
        </>
      }
    >
      {/* Only for a hub that keeps an assistant's picture (its record names the setting): an older one never offers it. */}
      <Show when={generalDrawn(settings() ?? []).assistantPicture}>
        <AssistantPicturePick s={props.s} />
      </Show>
      <form
        class="onb-try onb-name"
        onSubmit={(e) => {
          e.preventDefault();
          void saveName().then((ok) => ok && setProgress((p) => ({ ...p, nameDone: true })));
        }}
      >
        <div class="onb-field">
          <label class="onb-lab" for="onb-name">
            Name
          </label>
          <input
            class="onb-in"
            id="onb-name"
            type="text"
            value={value()}
            maxlength={40}
            autocomplete="off"
            autocorrect="off"
            spellcheck="false"
            autocapitalize="off"
            aria-describedby="onb-name-s"
            aria-invalid={nameState() === "failed" ? "true" : undefined}
            onInput={(e) => edit(e.currentTarget.value)}
            onBlur={() => void saveName()}
          />
          <p class={{ "onb-status": true, "onb-fault": nameState() === "failed", bad: nameState() === "failed" }} id="onb-name-s" role="status">
            {nameState() === "saved" ? "Saved" : nameState() === "failed" ? nameWhy() : ""}
          </p>
        </div>
      </form>
    </Pane>
  );
}

/**
 * The assistant's picture, beside its name: optional, none by default, and never in the way of Continue or Skip. A
 * circle (the picture, or a quiet one with none), then Add picture or Change, and Remove while one is set. Removed,
 * the keyboard is left on Add picture, never on the page.
 */
function AssistantPicturePick(props: { s: Setup }): JSX.Element {
  const edit = useAssistantPictureEdit();
  const set = () => !!props.s.picture();
  let add: HTMLButtonElement | undefined;
  const remove = async () => {
    if (edit.busy()) return;
    if (await edit.remove()) add?.focus({ preventScroll: true });
  };
  return (
    <div class="onb-try onb-pic" role="group" aria-labelledby="onb-pic-l" aria-busy={edit.busy() ? "true" : undefined}>
      <AssistantAvatar size={56} at={props.s.picture()} fallback={<AssistantPicturePlaceholder size={56} />} />
      <div class="onb-pic-t">
        <span class="onb-lab" id="onb-pic-l">
          Picture <span class="onb-opt">Optional</span>
        </span>
        <div class="onb-pic-a">
          <button
            type="button"
            class="onb-btn sm"
            ref={(el) => (add = el)}
            aria-label={set() ? "Change assistant picture" : "Add assistant picture"}
            aria-disabled={edit.busy() ? "true" : undefined}
            onClick={() => !edit.busy() && edit.choose()}
          >
            {set() ? "Change" : "Add picture"}
          </button>
          <Show when={set()}>
            <button type="button" class="onb-btn sm q" aria-label="Remove assistant picture" aria-disabled={edit.busy() ? "true" : undefined} onClick={() => void remove()}>
              Remove
            </button>
          </Show>
          {edit.input()}
        </div>
        <Show when={edit.why()}>
          <p class="onb-status onb-fault" role="alert">
            {edit.why()}
          </p>
        </Show>
      </div>
    </div>
  );
}

// ------------------------------------------------------------ Ready

export function ReadyStep(props: { s: Setup }): JSX.Element {
  const s = props.s;
  const seal = () => {
    const still = sealedBefore();
    return (
      <Seal class="lg" still={still} words={() => [...document.querySelectorAll(".onb-pane :is(.onb-h, .onb-lede, .onb-try)")]}>
        <img class="wmk-cap" src="/favicon.svg" alt="" width="34" height="34" />
      </Seal>
    );
  };
  const named = () => s.named();
  const harnesses = () => s.ready().map((h) => harnessName(str(h.name)));
  const others = () => s.others().map((d) => str(d.name) || "A device");
  const all = () => (REVIEW && sampleReady()) || (named() && harnesses().length > 0 && others().length > 0);
  const relayOn = () => s.conn().relayOn;
  const Row = (r: { k: string; v: string; to: "assistant" | "harnesses" | "devices"; text: string; aria: string }) => (
    <div>
      <dt>{r.k}</dt>
      <dd>{r.v}</dd>
      <dd>
        <Go step={r.to} class="onb-lk" label={r.aria}>
          {r.text}
        </Go>
      </dd>
    </div>
  );
  return (
    <Pane
      seal={all() && plays("seal") ? seal : undefined}
      h={all() ? "You're set" : "Ready when you are"}
      lede={all() ? "Start a thread whenever you like." : "Finish the rest now, or later from Settings."}
      acts={
        <>
          <button type="button" class="onb-btn pri onb-start" onClick={() => void closeOnboarding({ project: null, screen: { kind: "none" } })}>
            Start
          </button>
          <button
            type="button"
            class="onb-btn q"
            onClick={() => {
              // The sample workspace starts as it was the first time: no fact told, no ask answered, nothing plugged in.
              resetTour();
              setProgress((p) => ({ ...p, tour: freshTour() }));
              openOnboarding("how", 1);
            }}
          >
            Take the tour again
          </button>
        </>
      }
      after={
        all() ? undefined : (
          <Go step="agent" class="onb-lk u">
            Hand the rest to your agent
          </Go>
        )
      }
    >
      <div class="onb-try">
        <dl class="onb-kv">
          <Row k="Assistant" v={s.name()} to="assistant" text="Rename" aria="Rename the assistant" />
          <Row k="Harnesses" v={and(harnesses()) || "None yet"} to="harnesses" text={harnesses().length ? "Change" : "Connect"} aria={harnesses().length ? "Change harnesses" : "Connect a harness"} />
          <Row k="Devices" v={and(["This computer", ...others()])} to="devices" text={others().length ? "Change" : "Add a phone"} aria={others().length ? "Change devices" : "Add a phone"} />
          <Row k="pill.link" v={relayOn() ? s.relay().word : "Off"} to="devices" text={relayOn() ? "Change" : "Turn on"} aria={relayOn() ? "Change pill.link" : "Turn on pill.link"} />
          <Show when={appearanceOffered() === true}>
            <div>
              <dt>Appearance</dt>
              <dd>{paletteFor(synced()).name}</dd>
              <dd>
                <button type="button" class="onb-lk" aria-label="Change appearance" onClick={() => void closeOnboarding(settingsAt("appearance"))}>
                  Change
                </button>
              </dd>
            </div>
          </Show>
        </dl>
      </div>
    </Pane>
  );
}
