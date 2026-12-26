// Adds a role to a project, in the kit's sheet: its name and when to use it, then the rows its page has (RolePage.tsx),
// in the same words and order, so a role is made as it is later read. Duplicating one opens
// the same sheet, filled in as that role is set.

import { Show, createMemo, createSignal, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { AtOnceStepper } from "../kit/AtOnceStepper";
import { Field, Seg, Toggle, fieldId } from "../kit/Field";
import { Sheet } from "../kit/Sheet";
import { chipSpeedWord, rowIn } from "../kit/modelPick";
import { useModel } from "../model";
import { phone } from "../route";
import { roleAdvancedChange } from "../settings/advancedWords";
import { useAct } from "../settings/Form";
import { fallbacksOf, fallbacksUpdate } from "../settings/effortPick";
import type { FallbackPick } from "../settings/effortPick";
import { PlaceTargetPicker } from "../settings/PlaceTargetPicker";
import { sourcesOn } from "../settings/sourcesOn";
import { Picker } from "../thread/Picker";
import { usePickerData } from "../thread/pickerData";
import { Ic, cap, str } from "../ui";
import { atOnceOf, startsItself } from "./capacity";
import { choiceOf, usePointed } from "./controls";
import type { Where } from "./controls";
import { TUNED, alsoCopied, carried, inheritedApprovals } from "./facts";
import { FallbackList } from "./Fallbacks";
import { FactLines, Line, TuningRows, useTuning } from "./RolePage";
import { inheritedAt } from "./where";

/**
 * `from`: the role it starts as a copy of, `name` the copy's own; left out, an empty role. `done`: the sheet closed,
 * with the name of the role it made.
 */
export function AddRole(props: { project: string; from?: Row; name?: string; where: Where; done: (made?: string) => void }): JSX.Element {
  // A copy is of the role as it was when asked for: what changes there meanwhile moves nothing under the member's hand.
  const from = untrack(() => props.from);
  const m = useModel();
  const data = usePickerData(m);
  const [name, setName] = createSignal(untrack(() => props.name) ?? "");
  const [text, setText] = createSignal(str(from?.text));
  const [model, setModel] = createSignal(choiceOf(from));
  const [atOnce, setAtOnce] = createSignal<number | null>(from ? atOnceOf(from) : 2);
  const [readsOnly, setReadsOnly] = createSignal(!!from?.reads_only);
  const [autoStart, setAutoStart] = createSignal(!from || startsItself(from));
  const [fallbacks, setFallbacks] = createSignal<FallbackPick[]>(from ? fallbacksOf(from) : []);
  const [runsAt, setRunsAt] = createSignal<string | null>(str(from?.target) || null);
  const [ttl, setTtl] = createSignal(str(from?.prompt_cache_ttl));
  const [rotate, setRotate] = createSignal(Number(from?.auto_rotate_over ?? 0) || 0);
  const tuning = useTuning(model);
  // What has a control of its own here is never also taken along unasked.
  const drawn = () => (tuning.on() ? TUNED : []);
  const { why, busy, act } = useAct("Not added");
  const { pointed, onPointerDown } = usePointed();
  const id = fieldId("rl-sh");
  const named = () => name().trim() || "new role";
  const can = () => !!name().trim() && !busy();
  // Whether a copy still runs on what it is a copy of: another model leaves that one's own settings behind.
  const sameModel = () => model().model === (str(from?.model) || null) && model().harness === (str(from?.harness) || null);
  // What a copy takes along that this sheet has no control for: said before it is made, each after the rows of its group
  // on the role's page, and changed there after.
  const also = createMemo(() => (from ? alsoCopied(from, sameModel(), sourcesOn(), drawn()) : null));
  // The source picked, where several are offered: a copy's starts as the role's own and the picked one wins. One its
  // harness no longer runs the model on is left out (the hub takes none there anew), so the copy runs as the chip says.
  const picked = () => {
    const on = model();
    return on.model && on.source && rowIn(data.index(), on)?.source === on.source ? on.source : undefined;
  };
  const save = async () => {
    const on = model();
    const { source: own, ...rest } = carried(from, sameModel(), drawn());
    const source = sourcesOn() ? picked() : own;
    const ok = await act("role.create", {
      ...rest,
      scope: { kind: "project", project: props.project },
      name: name().trim(),
      text: text().trim(),
      ...(on.model ? { model: on.model } : {}),
      ...(on.harness ? { harness: on.harness } : {}),
      ...(on.effort ? { effort: on.effort } : {}),
      ...(on.model && on.speed ? { speed: on.speed } : {}),
      ...(source ? { source } : {}),
      ...(atOnce() ? { at_once: atOnce() } : {}),
      ...(fallbacks().length ? { fallbacks: fallbacksUpdate("", fallbacks()).fallbacks } : {}),
      ...(readsOnly() ? { reads_only: true } : {}),
      ...(autoStart() ? {} : { auto_dispatch: false }),
      ...(runsAt() ? { target: runsAt() } : {}),
      ...(tuning.on() ? roleAdvancedChange({}, tuning.caches() ? ttl() : "", rotate()).set : {}),
    });
    if (ok) props.done(name().trim());
  };
  return (
    <Sheet
      open
      wide
      class="rl-sh rx-sh"
      title={from ? `Duplicate ${cap(str(from.name))}` : "Add a role"}
      onClose={() => props.done()}
      // A phone opens on its Close, never on a field that raises the keyboard over the sheet.
      initialFocus={phone() ? undefined : ".rl-sh input.u-input"}
      foot={
        <>
          <button type="button" class="u-btn" onClick={() => props.done()}>
            Cancel
          </button>
          <button type="submit" form={`${id}-f`} class="u-btn pri" disabled={!name().trim()} aria-busy={busy() ? "true" : undefined}>
            Add role
          </button>
        </>
      }
    >
      <form
        id={`${id}-f`}
        class="rx-shf"
        aria-label={from ? "Duplicate a role" : "Add a role"}
        novalidate
        onKeyDown={(e) => {
          // Enter in the at-once field settles the number; it never sends the form.
          if (e.key === "Enter" && (e.target as Element | null)?.closest?.(".nst")) e.preventDefault();
        }}
        onSubmit={(e) => {
          e.preventDefault();
          if (can()) void save();
        }}
      >
        <Field label="Name" value={name()} onInput={setName} placeholder="Reviewer" required />
        <Field
          label="When to use"
          value={text()}
          onInput={setText}
          multiline
          placeholder="Pull requests that touch release scripts or schema migrations, before merge."
        />
        <div class="rp-g">
          <Line name="Model">
            <span class="rxm">
              <span class="cr mc">
                <Picker placeless allowSource={sourcesOn()} none="Choose a model" label={(v, row) => ["Model", chipSpeedWord(row, v)].filter(Boolean).join(", ")} value={model()} onChange={(c) => setModel({ model: c.model, harness: c.harness, effort: c.effort, speed: c.speed ?? null, source: c.source ?? null, place: null })} />
              </span>
            </span>
          </Line>
          <Line name="Fallbacks" sub={fallbacks().length ? "Tried in order" : "None"} stack={fallbacks().length > 0}>
            <FallbackList
              label={named()}
              list={fallbacks()}
              put={(edit) => {
                setFallbacks(edit);
                return Promise.resolve(true);
              }}
            />
          </Line>
          <FactLines list={also()?.engine ?? []} />
          <Line name="Runs on" id={`${id}-w`} sub={runsAt() ? undefined : inheritedAt(props.where.inherited())}>
            <span class="rx-at" data-inherit={runsAt() ? undefined : ""} data-ptr={pointed()} onPointerDown={onPointerDown}>
              <PlaceTargetPicker value={runsAt()} none={props.where.inherited().word} noneTitle={props.where.inherited().chain?.full} labelledby={`${id}-w`} targets={props.where.targets()} onChange={setRunsAt} />
            </span>
          </Line>
          <Line name="At once">
            {/* Its presses are named by the role (More Tester threads at once); a role not yet named reads as the new role. */}
            <AtOnceStepper class="rx-ao" label={named()} value={atOnce()} onChange={setAtOnce} />
          </Line>
          <div class="rp-l rp-sw">
            <Toggle label="Auto start" hint={autoStart() ? "Ready tasks start by themselves" : "Hive starts each task"} checked={autoStart()} onChange={setAutoStart} />
          </div>
          <FactLines list={also()?.execution ?? []} />
          <Line name="Files" sub={readsOnly() ? "Shares the project folder" : "A worktree for each thread"}>
            <Seg
              label="What it may do to files"
              value={readsOnly() ? "read" : "edit"}
              options={[
                { value: "edit", name: "Edits" },
                { value: "read", name: "Read only" },
              ]}
              onChange={(v) => setReadsOnly(v === "read")}
            />
          </Line>
          {/* The role's own approval level stays with it: the copy starts at the workspace's, said where the two differ. */}
          <Show when={str(from?.asks_first)}>
            <Line name="Approvals" sub={inheritedApprovals(m.workspace())}>
              <span class="rp-fact">Workspace default</span>
            </Line>
          </Show>
          <FactLines list={also()?.access ?? []} />
        </div>
        <Show when={tuning.on()}>
          <TuningRows id={`${id}-adv`} label={named()} ttl={tuning.caches() ? { value: ttl(), set: setTtl } : undefined} rotate={{ value: rotate(), set: setRotate }} />
        </Show>
        <Show when={why()}>
          <p class="u-note fault" role="alert">
            <Ic i="i-fault" class="u-ic" />
            <span>{why()}</span>
          </p>
        </Show>
      </form>
    </Sheet>
  );
}
