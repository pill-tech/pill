// What a role is doing now, beside its settings: how many of its threads run of how many may, the turns waiting for its
// room, and each of those threads by name, one press away. Counted as the hub counts it (capacity.ts), so the figure
// and the list never disagree; live from the device's copy.

import { For, Show, createMemo } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { hashOf } from "../route";
import { useRows, useRowsOf } from "../sync";
import { dur, now, str } from "../ui";
import { fill, longestFirst, takesRoom, waitingIn } from "./capacity";
import type { RoleLoad } from "./capacity";

/** Threads named before the rest are a count: the list says what is going on, the count how much. */
const NAMED = 8;

export function RoleNow(props: { role: Row; project: string; load: RoleLoad }): JSX.Element {
  const id = () => str(props.role.id);
  const running = useRows("thread", () => ({ kind: "thread", where: { project: props.project, state: "running" } }));
  const queue = useRows("queue_entry", () => ({ kind: "queue_entry", where: { "waits_for.kind": "role" } }));
  // The longest at work first: what may be stuck is what is looked for. One that does not say since when goes last.
  const atWork = createMemo(() => running().filter((t) => str(t.role) === id() && takesRoom(props.role, t)).sort(longestFirst));
  const waiting = useRowsOf("thread", createMemo(() => waitingIn(id(), queue())));
  // The app's clock moves every 20 s: one started since it last did has run for no time yet by it, and says so.
  const since = (t: Row) => (typeof t.running_since === "number" && t.running_since > 0 ? dur(Math.max(0, now() - t.running_since)) || "now" : "");
  return (
    <aside class="rp-now" aria-labelledby="rp-now" data-full={props.load.full ? "" : undefined}>
      <h2 id="rp-now">Now</h2>
      <p class="rp-fig num">
        {/* One run, read left to right on every page: apart, right to left puts its first number last. */}
        <span class="rp-of" dir="ltr">
          <b>{props.load.used}</b>
          <span>{props.load.atOnce === null ? "active" : `of ${props.load.atOnce} active`}</span>
        </span>
        <Show when={props.load.waiting > 0}>
          <span class="rx-wait">{props.load.waiting} waiting</span>
        </Show>
      </p>
      <Show when={fill(props.load) !== null}>
        <span class="rx-tr" aria-hidden="true">
          <span class="rx-in" style={{ display: "block", width: `${(fill(props.load) ?? 0) * 100}%` }} />
        </span>
      </Show>
      <Threads name="Active" rows={atWork} end={since} project={props.project} />
      <Threads name="Waiting" rows={waiting} project={props.project} />
    </aside>
  );
}

/** Threads by name, each a way into it, with what it ends in (how long it has run). None: nothing is drawn. */
function Threads(props: { name: string; rows: Accessor<Row[]>; end?: (t: Row) => string; project: string }): JSX.Element {
  return (
    <Show when={props.rows().length > 0}>
      <h3>{props.name}</h3>
      <ul aria-label={`${props.name} threads`}>
        <For each={props.rows().slice(0, NAMED)} keyed={(t) => str(t.id)}>
          {(t) => (
            <li>
              <a href={hashOf({ project: props.project, screen: { kind: "thread", id: str(t().id) } })}>
                <span class="rp-th">{str(t().title) || "Untitled"}</span>
                <Show when={props.end?.(t())}>{(w) => <span class="rp-te num">{w()}</span>}</Show>
              </a>
            </li>
          )}
        </For>
      </ul>
      <Show when={props.rows().length > NAMED}>
        <p class="rp-rest num">{props.rows().length - NAMED} more</p>
      </Show>
    </Show>
  );
}
