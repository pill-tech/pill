// One role on a page of its own (`#/p/<project>/roles/<role>`): when to use it, then what it is set to, in three
// groups. Engine is what its threads run on, what they turn to when that is down and how their context is kept;
// Execution, where, how many at once, who starts them and on which tasks; Access, what they may touch and what they ask
// first. What it is doing now stands beside them (RoleNow.tsx), over them where there is no room.
// A row is a name and the one control that sets it, saved as it is changed, a refusal
// said under its row. When to use it is saved by its own Save: words are written, not switched. Every width has the
// same rows in the same order (roles-ux.css, `.rp`).

import { For, Show, createMemo, createSignal, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { hasFeature } from "../features";
import { Select } from "../Select";
import type { SelectOption } from "../Select";
import { Seg, Toggle, fieldId } from "../kit/Field";
import { useModel } from "../model";
import { Advanced } from "../settings/Advanced";
import { CACHE_TTLS, ROTATE_ROLE, presetOptions, roleAdvancedSays } from "../settings/advancedWords";
import { useAct } from "../settings/Form";
import { fallbacksOf, fallbacksUpdate } from "../settings/effortPick";
import type { FallbackPick } from "../settings/effortPick";
import { sourcesOn } from "../settings/sourcesOn";
import { wholeWriter } from "../settings/writeLane";
import { usePickerData } from "../thread/pickerData";
import { CACHE_HARNESS, runsOnHarness } from "../thread/promptCache";
import { useStartModel } from "../thread/startModel";
import { cap, str } from "../ui";
import { startsItself } from "./capacity";
import type { RoleLoad } from "./capacity";
import { AtOnce, RunsAt, RunsOn, choiceOf, useLatest, usePick, usePointed, useRunsOn } from "./controls";
import type { RunsOnPick, Where } from "./controls";
import { FallbackList } from "./Fallbacks";
import type { FallbackEdit } from "./Fallbacks";
import { APPROVALS, approvalArgs, factsOf, inheritedApprovals } from "./facts";
import type { Fact, Tuned } from "./facts";
import { RoleNow } from "./RoleNow";
import { inheritedAt } from "./where";

/** What a role with no words of its own is for: a project's Hive and Workhorse. */
export const ROLE_HELP: Record<string, string> = {
  hive: "The thread you talk to. It starts, hands out and tracks the project's other threads.",
  workhorse: "Takes the tasks Hive hands out when no other role fits.",
};

/** A group of a role's rows under its name. */
export function Group(props: { name: string; children: JSX.Element }): JSX.Element {
  const id = fieldId("rp-g");
  return (
    <section class="rp-g" aria-labelledby={id}>
      <h2 id={id}>{props.name}</h2>
      {props.children}
    </section>
  );
}

/** A row: what is set, what the choice made means in a few words, and its control at the row's end. */
export function Line(props: { name: string; id?: string; sub?: string; why?: string; stack?: boolean; children: JSX.Element }): JSX.Element {
  return (
    <div class="rp-l" data-stack={props.stack ? "" : undefined}>
      <span class="rp-t">
        <span class="rp-n" id={props.id}>
          {props.name}
        </span>
        <Show when={props.sub}>
          <span class="rp-s">{props.sub}</span>
        </Show>
      </span>
      <span class="rp-v">{props.children}</span>
      <Show when={props.why}>
        <span class="rp-why" role="alert">
          {props.why}
        </span>
      </Show>
    </div>
  );
}

/** What is set with no control for it here, each a row that says it: after the rows of the group it belongs to. */
export function FactLines(props: { list: readonly Fact[] }): JSX.Element {
  return (
    <For each={props.list} keyed={(f) => f[0]}>
      {(f) => (
        <Line name={f()[0]}>
          <span class="rp-fact">{f()[1]}</span>
        </Line>
      )}
    </For>
  );
}

/**
 * Whether a role has its Advanced settings here (`on`: the hub offers them), and whether the prompt cache is one of them
 * (`caches`): it is Claude Code's alone, so only while the role runs on it, by its own pick or by what new work starts on.
 */
export function useTuning(pick: () => RunsOnPick) {
  const m = useModel();
  const data = usePickerData(m);
  const on = () => hasFeature("token_efficiency_settings_ui");
  const starts = useStartModel(m, () => on() && !pick().harness && !pick().model);
  return { on, caches: createMemo(() => on() && runsOnHarness(data.index(), pick(), starts.model()) === CACHE_HARNESS) };
}

/** One of them as it is drawn: what is set, how a change is made, and why the last was refused. */
export interface Tuning<T> {
  value: T;
  set: (v: T) => void;
  why?: string;
}

/**
 * How a role spends its tokens, under Advanced: its page's (`of` its Engine, each saved as it is changed) and the Add
 * sheet's, one set of rows. `ttl` is left out where the prompt cache is not the role's to set.
 */
export function TuningRows(props: { id: string; of?: string; label: string; ttl?: Tuning<string>; rotate: Tuning<number> }): JSX.Element {
  return (
    <Advanced id={props.id} of={props.of} says={roleAdvancedSays(props.ttl?.value ?? "", props.rotate.value)}>
      <Show when={props.ttl}>
        {(ttl) => <Choice name="Prompt cache lifetime" label={props.label} why={ttl().why} value={ttl().value} usual="" options={CACHE_TTLS} set={(v) => ttl().set(v)} />}
      </Show>
      <Choice
        name="Fresh session when idle over"
        label={props.label}
        why={props.rotate.why}
        value={String(props.rotate.value)}
        usual="0"
        options={presetOptions(ROTATE_ROLE, props.rotate.value)}
        set={(v) => props.rotate.set(Number(v))}
      />
    </Advanced>
  );
}

/** A row set from a short list; left at the `usual`, it is said quietly, as every inherited choice here is. */
function Choice(props: { name: string; label: string; why?: string; value: string; usual: string; options: readonly SelectOption[]; set: (v: string) => void }): JSX.Element {
  const { pointed, onPointerDown } = usePointed();
  return (
    <Line name={props.name} why={props.why}>
      <span class="rx-at" data-inherit={props.value === props.usual ? "" : undefined} data-ptr={pointed()} onPointerDown={onPointerDown}>
        <Select aria-label={`${props.name} for ${props.label}`} value={props.value} options={props.options} onChange={props.set} />
      </span>
    </Line>
  );
}

export function RolePage(props: { role: Row; project: string; load: RoleLoad; where: Where; renaming: boolean; renamed: () => void }): JSX.Element {
  const label = () => cap(str(props.role.name));
  const tuning = useTuning(() => choiceOf(props.role));
  // What has a control under Advanced is said there alone. A prompt cache set and out of use is still said as a fact.
  const drawn = (): Tuned[] => (tuning.on() ? (tuning.caches() ? ["prompt_cache_ttl", "auto_rotate_over"] : ["auto_rotate_over"]) : []);
  const facts = createMemo(() => factsOf(props.role, sourcesOn(), drawn()));
  return (
    <div class="rp">
      <div class="rp-main">
        <Show when={props.renaming}>
          <Rename role={props.role} done={props.renamed} />
        </Show>
        <WhenToUse role={props.role} label={label()} />
        <Group name="Engine">
          <Model role={props.role} label={label()} />
          <FallsBack role={props.role} label={label()} />
          <FactLines list={facts().engine} />
          <Show when={tuning.on()}>
            <EngineAdvanced role={props.role} label={label()} caches={tuning.caches()} />
          </Show>
        </Group>
        <Group name="Execution">
          <Line name="Runs on" sub={props.role.target ? undefined : inheritedAt(props.where.inherited())}>
            <RunsAt role={props.role} label={label()} where={props.where} order />
          </Line>
          <Line name="At once">
            <AtOnce role={props.role} used={props.load.used} label={label()} />
          </Line>
          <AutoStart role={props.role} />
          <FactLines list={facts().execution} />
        </Group>
        <Group name="Access">
          <Files role={props.role} label={label()} />
          <Approvals role={props.role} label={label()} />
          <FactLines list={facts().access} />
        </Group>
      </div>
      <RoleNow role={props.role} project={props.project} load={props.load} />
    </div>
  );
}

/** Its new name, over its page while Rename is on. */
function Rename(props: { role: Row; done: () => void }): JSX.Element {
  const [name, setName] = createSignal(str(props.role.name));
  const { why, busy, act } = useAct("Not renamed");
  const save = async () => {
    const next = name().trim();
    if (busy() || !next) return;
    if (next === str(props.role.name) || (await act("role.update", { role: str(props.role.id), name: next }))) props.done();
  };
  return (
    <form
      class="rp-when rp-rename"
      novalidate
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") props.done();
      }}
    >
      <input
        class="rp-in"
        aria-label="Name"
        value={name()}
        autocomplete="off"
        autocapitalize="off"
        autocorrect="off"
        spellcheck="false"
        onInput={(e) => setName(e.currentTarget.value)}
        ref={(el) => queueMicrotask(() => (el.focus(), el.select()))}
      />
      <Foot why={why()} busy={busy()} can={!!name().trim()} cancel={props.done} />
    </form>
  );
}

/** Cancel and Save at the foot of what is written on the page, inside its container, and why it was not saved. */
function Foot(props: { why: string; busy: boolean; can: boolean; cancel: () => void }): JSX.Element {
  return (
    <span class="rp-foot">
      <Show when={props.why}>
        <span class="rp-why" role="alert">
          {props.why}
        </span>
      </Show>
      <button type="button" class="u-btn quiet" onClick={() => props.cancel()}>
        Cancel
      </button>
      <button type="submit" class="u-btn pri" disabled={!props.can} aria-busy={props.busy ? "true" : undefined}>
        Save
      </button>
    </span>
  );
}

/**
 * When other agents should hand work to it, whole and edited where it stands: a quiet container that grows with its
 * words, Cancel and Save inside it once they differ from what is saved. Cmd or Ctrl with Enter saves; Escape puts the
 * saved words back.
 */
function WhenToUse(props: { role: Row; label: string }): JSX.Element {
  const id = fieldId("rp-w");
  const saved = () => str(props.role.text);
  const [draft, setDraft] = createSignal<string | null>(null);
  const words = () => draft() ?? saved();
  const changed = () => draft() !== null && draft()!.trim() !== saved().trim();
  const { why, busy, change, setWhy } = useLatest("Not saved");
  // The words of the last save still out. A save is drawn at once and answered later, much later with no line, and the
  // field stays the member's meanwhile: what is typed after it is kept, and saved by its own Save without waiting.
  let out: string | null = null;
  const cancel = () => {
    setDraft(out);
    setWhy("");
  };
  const save = async () => {
    const sent = draft();
    if (sent === null || !changed() || sent === out) return;
    out = sent;
    const next = sent.trim();
    const { ok, last } = await change(next ? { role: str(props.role.id), text: next } : { role: str(props.role.id), clear: ["text"] });
    if (last) out = null;
    if (ok) setDraft((now) => (now === sent ? null : now));
  };
  return (
    <section class="rp-g" aria-labelledby={id}>
      <h2 id={id}>When to use</h2>
      <form
        class="rp-when"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
        onKeyDown={(e) => {
          if (e.isComposing) return;
          if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
            e.preventDefault();
            void save();
          } else if (e.key === "Escape" && changed()) {
            e.preventDefault();
            cancel();
          }
        }}
      >
        <textarea
          aria-labelledby={id}
          rows={2}
          spellcheck="true"
          value={words()}
          placeholder={(props.role.project_role && ROLE_HELP[str(props.role.name).toLowerCase()]) || "The work other agents should hand to this role."}
          onInput={(e) => setDraft(e.currentTarget.value)}
        />
        <Show when={changed()}>
          <Foot why={why()} busy={busy()} can cancel={cancel} />
        </Show>
      </form>
    </section>
  );
}

/** What its threads run on. */
function Model(props: { role: Row; label: string }): JSX.Element {
  const on = useRunsOn(() => props.role);
  return (
    <Line name="Model" why={on.why()}>
      <span class="rxm">
        <RunsOn on={on} label={props.label} />
      </span>
    </Line>
  );
}

/**
 * What it turns to while its own model is down or refuses, in order. The hub takes the list whole and the device draws
 * none of it ahead, so each change goes in a lane (settings/writeLane.ts), made to the last list that held, and the page
 * shows every change still out: two made in a row both stand, and one refused goes back alone.
 */
function FallsBack(props: { role: Row; label: string }): JSX.Element {
  const { why, act, rev } = useAct("Not saved");
  const id = untrack(() => str(props.role.id));
  const lane = wholeWriter<FallbackPick[]>(`fallbacks:${id}`, () => Number(props.role.rev ?? 0), () => fallbacksOf(props.role));
  const [out, setOut] = createSignal<readonly FallbackEdit[]>([], { ownedWrite: true });
  const list = () => out().reduce<FallbackPick[]>((was, edit) => edit(was), lane.now());
  const put = async (edit: FallbackEdit): Promise<boolean> => {
    setOut((all) => [...all, edit]);
    try {
      return await lane.write(edit, async (next) => {
        const ok = await act("role.update", fallbacksUpdate(id, next));
        return { ok, rev: ok ? rev() : 0, out: ok };
      });
    } finally {
      setOut((all) => all.filter((e) => e !== edit));
    }
  };
  return (
    <Line name="Fallbacks" sub={list().length ? "Tried in order" : "None"} why={why()} stack={list().length > 0}>
      <FallbackList label={props.label} list={list()} put={put} />
    </Line>
  );
}

/** How it spends its tokens, each saved as it is picked. */
function EngineAdvanced(props: { role: Row; label: string; caches: boolean }): JSX.Element {
  const id = fieldId("rp-adv");
  const role = () => str(props.role.id);
  const ttl = usePick(
    () => props.role,
    () => str(props.role.prompt_cache_ttl) || null,
    (v) => (v ? { role: role(), prompt_cache_ttl: v } : { role: role(), clear: ["prompt_cache_ttl"] }),
  );
  const rotate = usePick(
    () => props.role,
    () => (Number(props.role.auto_rotate_over ?? 0) ? String(props.role.auto_rotate_over) : null),
    (v) => (v ? { role: role(), auto_rotate_over: Number(v) } : { role: role(), clear: ["auto_rotate_over"] }),
  );
  return (
    <TuningRows
      id={id}
      of="Engine"
      label={props.label}
      ttl={props.caches ? { value: ttl.shown() ?? "", set: (v) => void ttl.pick(v || null), why: ttl.why() } : undefined}
      rotate={{ value: Number(rotate.shown() ?? 0), set: (v) => void rotate.pick(v ? String(v) : null), why: rotate.why() }}
    />
  );
}

/** Who starts its ready tasks: the hub by itself, or Hive, each. */
function AutoStart(props: { role: Row }): JSX.Element {
  const { why, act } = useAct("Not changed");
  const on = () => startsItself(props.role);
  return (
    <div class="rp-l rp-sw">
      <Toggle label="Auto start" hint={on() ? "Ready tasks start by themselves" : "Hive starts each task"} checked={on()} onChange={(v) => void act("role.update", { role: str(props.role.id), auto_dispatch: v })} />
      <Show when={why()}>
        <span class="rp-why" role="alert">
          {why()}
        </span>
      </Show>
    </div>
  );
}

/** What its threads may do to the project's files, and so where each works. */
function Files(props: { role: Row; label: string }): JSX.Element {
  const { why, act } = useAct("Not changed");
  const reads = () => !!props.role.reads_only;
  return (
    <Line name="Files" sub={reads() ? "Shares the project folder" : "A worktree for each thread"} why={why()}>
      <Seg
        label={`What ${props.label} may do to files`}
        value={reads() ? "read" : "edit"}
        options={[
          { value: "edit", name: "Edits" },
          { value: "read", name: "Read only" },
        ]}
        onChange={(v) => void act("role.update", { role: str(props.role.id), reads_only: v === "read" })}
      />
    </Line>
  );
}

/** What it asks before it acts: a level of its own, or the workspace's. */
function Approvals(props: { role: Row; label: string }): JSX.Element {
  const m = useModel();
  const { shown, why, pick } = usePick(
    () => props.role,
    () => str(props.role.asks_first) || null,
    (v) => approvalArgs(str(props.role.id), v ?? ""),
  );
  const { pointed, onPointerDown } = usePointed();
  return (
    <Line name="Approvals" sub={shown() ? undefined : inheritedApprovals(m.workspace())} why={why()}>
      <span class="rx-at" data-inherit={shown() ? undefined : ""} data-ptr={pointed()} onPointerDown={onPointerDown}>
        <Select
          aria-label={`Approvals for ${props.label}`}
          value={shown() ?? ""}
          none="Workspace default"
          options={APPROVALS.map(([value, name]) => ({ value, name }))}
          onChange={(v) => void pick(v || null)}
        />
      </span>
    </Line>
  );
}
