// Nothing for a project's thread to run on, said over its composer with the model picked right there. The composer's own
// picker names no model in a project, so this is where one is set: on the role the thread runs as, whose waiting messages
// then go on, or on the thread itself where it runs as none. That role is Hive (made before a model could be picked, or
// its model removed) but in an older record, where a member's thread may hold a workspace role: a project's other roles
// run its tasks, which take no messages (`messageable.ts`).

import { Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { useModel } from "../model";
import { send } from "../sync";
import { ModelPicker } from "../kit/ModelPicker";
import { rowIn } from "../kit/modelPick";
import { cap, str } from "../ui";
import { usePickerData } from "./pickerData";
import type { StartOn } from "./startOn";
import "../design/composer-model.css";

/** What is missing, in words: the role with no model, else that none is picked. */
export const noModelWords = (role: Row | null): string => (role ? `${cap(str(role.name)) || "Role"} has no model` : "No model picked");

/** `start`: what new work starts on, offered in one press. */
export function NoModel(props: { role: Row | null; thread: string | null; start: StartOn | null }): JSX.Element {
  const data = usePickerData(useModel());
  const [fault, setFault] = createSignal("");
  const pick = (v: { model: string | null; harness: string | null; effort: string | null }) => {
    if (!v.model || (!props.role && !props.thread)) return;
    setFault("");
    const on = { model: v.model, ...(v.harness ? { harness: v.harness } : {}), ...(v.effort ? { effort: v.effort } : {}) };
    const sent = props.role ? send("role.update", { role: str(props.role.id), ...on }) : send("thread.handoff", { thread: props.thread!, ...on });
    sent.answer.then(
      (a) => void (!a.ok && setFault("Not saved")),
      () => setFault("Not saved"),
    );
  };
  const offered = () => (props.start ? (rowIn(data.index(), props.start)?.name ?? props.start.model) : "");
  const whose = () => (props.role ? `${cap(str(props.role.name)) || "Role"}'s model` : "Model");
  return (
    <div class="cmp-model u-kit u-on-panel" role="group" aria-label={whose()}>
      <span class="cmp-model-w">{fault() || noModelWords(props.role)}</span>
      <div class="cmp-model-a">
        <Show when={props.start}>
          {(s) => (
            <button type="button" class="u-btn pri" onClick={() => pick(s())}>
              Use {offered()}
            </button>
          )}
        </Show>
        <ModelPicker rows={data.baseRows} index={data.index} favs={data.favs} iconOf={data.iconOf} value={{ model: null, harness: null, effort: null }} none="Pick a model" label={`${whose()}: Pick a model`} allowSpeed={false} onChange={pick} />
      </div>
    </div>
  );
}
