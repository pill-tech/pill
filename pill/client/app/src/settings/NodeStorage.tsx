// A machine's disk on its page (Settings, Places): what its Pill folder holds, as it last said, with a fresh look and a
// cleanup now ("Storage"); how its cleanup is set ("Disk cleanup"), which the hub keeps and sends the
// machine as it connects, so it is set while the machine is away too; and, behind the question in its head, whether it
// deletes anyone's work. Mounted by Places only where the hub offers it (the `disk_retention_ui` feature): nothing here is
// drawn, and none of its commands sent, elsewhere.

import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { status } from "../sync";
import { Ic, iso, str } from "../ui";
import { Btn } from "../kit/Button";
import { WAIT_MS } from "../kit/say";
import { Sheet } from "../kit/Sheet";
import { Note } from "../kit/States";
import { plainWords } from "../shell/refusals";
import { LActs, LRow, LRows, LSection } from "./DetailParts";
import { LChoice, LSwitch, LWords, PressPill, Why, uid, useAct } from "./Form";
import type { Wrote } from "./Form";
import { since, useSecond } from "./Overlay";
import { NO_LINE, lineUp } from "./vaultParts";
import { ASKS, LIMITS, WORK_ASK, WORK_TITLE, answered, automaticOn, counted, customOf, defaultOf, effectiveHarnesses, heldFacts, limitArgs, limitOptions, limitValue, machineWords, markOf, partsOf, reportOf, retentionOf, rulesSaid, sharedCap, sizeSaid, sweepSaid, workSaid } from "./nodeStorageModel";
import type { Asked, HarnessUse, LimitGroup, Mark, Part, Retention, Said, StorageReport, WorkSaid } from "./nodeStorageModel";
import "./node-storage.css";

/** How long a cleanup's result is news: said to a screen reader, and "Last cleanup" marked as just in. */
const RESULT_MS = 10_000;
/** The longest a cleanup out is taken for one still running, where its machine never says how it ended. */
const CLEANING_MS = 30 * 60_000;

/** Short facts side by side, apart by room alone; each, as every figure here, in its own order right to left too (`iso`). */
function Facts(props: { of: string[] }): JSX.Element {
  return (
    <span class="nsto-facts">
      <For each={props.of}>{(fact) => <span class="num">{iso(fact)}</span>}</For>
    </span>
  );
}

/** A figure under its name; `fresh`, just in: it ticks once, as Usage's figure does. */
function Stat(props: { name: string; value: string; more?: string; fresh?: boolean }): JSX.Element {
  return (
    <div data-fresh={props.fresh ? "" : undefined}>
      <dt>{props.name}</dt>
      <dd class="num">
        <span>{iso(props.value)}</span>
        <Show when={props.more}>
          <span class="nsto-more">{iso(props.more!)}</span>
        </Show>
      </dd>
    </div>
  );
}

/** What it holds, at a glance: the bar, the figures under it, and what the last cleanup could not do. */
function Glance(props: { report: StorageReport; now: number; fresh: boolean }): JSX.Element {
  const r = () => props.report;
  // The same words again are not drawn again: an alert drawn anew is read aloud anew, at every report.
  const fault = createMemo(() => r().error && machineWords(plainWords(r().error, "The last cleanup or check didn't finish")));
  return (
    <>
      {/* The rows say all of it in words. */}
      <div class="nsto-bar" aria-hidden="true">
        <For each={partsOf(r()).filter((p) => p.bytes > 0)} keyed={(p) => p.id}>
          {(p) => <span data-part={p().id} style={{ "flex-grow": String(p().percent) }} />}
        </For>
      </div>
      <dl class="nsto-stats">
        <Stat name="Used" value={sizeSaid(r().total)} />
        <Stat name="Reclaimable" value={sizeSaid(r().reclaimable)} />
        <Show when={r().diskTotal > 0}>
          <Stat name="Disk free" value={sizeSaid(r().diskFree)} more={`of ${sizeSaid(r().diskTotal)}`} />
        </Show>
        <Show when={r().sweep}>{(s) => <Stat name="Last cleanup" value={sweepSaid(s())} more={since(s().at, props.now)} fresh={props.fresh} />}</Show>
      </dl>
      <Show when={fault()}>
        <p class="us-none fault" role="alert">
          {iso(fault())}
        </p>
      </Show>
    </>
  );
}

/** What it is made of: a row a part, its mark its lane's tone in the bar, and under Harness sessions a line a harness, held to the cap `set` here or the machine's own. */
function Parts(props: { report: StorageReport; set: Retention }): JSX.Element {
  const r = () => props.report;
  const harnesses = createMemo(() => effectiveHarnesses(r().harnesses, props.set, r().defaults));
  const cap = createMemo(() => sharedCap(harnesses()));
  /** A part that holds nothing says so by its size alone. */
  const facts = (p: Part): string[] =>
    !p.bytes
      ? []
      : p.id === "threads"
        ? [counted(r().folders, "folder"), counted(r().worktrees, "worktree")]
        : p.id === "harnesses"
          ? [counted(harnesses().reduce((a, h) => a + h.sessions, 0), "session"), ...(cap() ? [`Cap ${sizeSaid(cap()!)} each`] : [])]
          : p.id === "engine"
            ? [`Engine ${sizeSaid(r().engine)}`, `Database ${sizeSaid(r().database)}`]
            : [];
  /** Its own cap only where they differ, and only while it is within it: past it, the badge says by how much, and these why. */
  const harnessFacts = (h: HarnessUse) => [counted(h.sessions, "session"), ...(cap() === null && h.cap && !h.over ? [`Cap ${sizeSaid(h.cap)}`] : []), ...heldFacts(h)];
  return (
    <LRows label="Storage by kind">
      <For each={partsOf(r())} keyed={(p) => p.id}>
        {(p) => (
          <>
            <LRow
              class="nsto-part"
              lead={<span class="nsto-key" data-part={p().id} />}
              name={p().name}
              line={facts(p()).length ? <Facts of={facts(p())} /> : undefined}
              value={sizeSaid(p().bytes)}
              data={{ "data-part-row": p().id }}
            />
            <Show when={p().id === "harnesses"}>
              <For each={harnesses()} keyed={(h) => h.id}>
                {(h) => (
                  <LRow
                    class="nsto-sub"
                    name={h().name}
                    line={<Facts of={harnessFacts(h())} />}
                    end={
                      <>
                        <Show when={h().over > 0}>
                          <span class="u-chip num nsto-over">{iso(`Over cap +${sizeSaid(h().over)}`)}</span>
                        </Show>
                        <span class="us-row-v">{iso(sizeSaid(h().bytes))}</span>
                      </>
                    }
                    data={{ "data-harness": h().id }}
                  />
                )}
              </For>
            </Show>
          </>
        )}
      </For>
    </LRows>
  );
}

/**
 * Words whose limits keep their own order, in a paragraph that keeps the page's edge. No line ends inside a limit, between
 * one and the word before it ("after 7 days"), or at a word's own hyphen ("non-Git": a word joiner after it).
 */
function Words(props: { of: Said[] }): JSX.Element {
  const beforeLimit = (i: number) => { const next = props.of[i + 1]; return typeof next === "object" && "limit" in next; };
  const held = () => props.of.map((bit, i) => (typeof bit !== "string" ? bit : (beforeLimit(i) ? bit.replace(/ $/, "\u00a0") : bit).replace(/(\w-)(?=\w)/g, "$1\u2060")));
  return (
    <bdi>
      <For each={held()}>{(bit) => (typeof bit === "string" ? bit : "limit" in bit ? <bdi class="num">{bit.limit}</bdi> : <strong>{bit.strong}</strong>)}</For>
    </bdi>
  );
}

/** What a cleanup never takes and what it does, as the limits stand, behind the one question a person has of it. */
function WorkSheet(props: { open: boolean; said: WorkSaid; onClose: () => void }): JSX.Element {
  return (
    <Sheet
      open={props.open}
      title={iso(WORK_TITLE)}
      class="nsto-work"
      onClose={props.onClose}
      foot={
        <Btn kind="pri" onClick={props.onClose}>
          Got it
        </Btn>
      }
    >
      <p class="nsto-work-lead">
        <Words of={props.said.lead} />
      </p>
      <Show when={props.said.note}>
        {(note) => (
          <Note icon="i-clock">
            <Words of={note()} />
          </Note>
        )}
      </Show>
      <For each={props.said.sections} keyed={(s) => s.name}>
        {(section) => {
          const head = uid("nsto-w");
          return (
            <section aria-labelledby={head}>
              <h3 id={head}>
                <Ic i={section().icon} class="u-ic" />
                {iso(section().name)}
              </h3>
              <ul>
                <For each={section().rows} keyed={(row) => row.id}>
                  {(row) => (
                    <li data-work={row().id} data-caution={row().caution ? "" : undefined}>
                      <div class="nsto-work-n">
                        <Show when={row().caution}>
                          <Ic i="i-warn" class="u-ic" />
                        </Show>
                        <h4>{iso(row().name)}</h4>
                        <Show when={row().at}>{(at) => <span class="u-chip">{at()}</span>}</Show>
                      </div>
                      <p>
                        <Words of={row().body} />
                      </p>
                    </li>
                  )}
                </For>
              </ul>
            </section>
          );
        }}
      </For>
    </Sheet>
  );
}

/** `hub`: the hub runs on this machine. */
export function NodeStorage(props: { node: Row; online: boolean; hubUp: boolean; hub?: boolean }): JSX.Element {
  const now = useSecond();
  const id = () => str(props.node.id);
  const report = createMemo(() => reportOf(props.node.storage));
  const set = createMemo(() => retentionOf(props.node.retention));
  const automatic = () => automaticOn(set(), report());

  // ---------------------------------------------------------- a fresh look, a cleanup now
  // The hub's answer says only that the machine was told: a press is done once the machine's own report has moved on,
  // or it is refused. PressPill lets go of it by itself after 15 seconds (a large folder takes longer); a cleanup's
  // result is still said whenever it comes.
  const live = useAct("Not started");
  const [result, setResult] = createSignal("", { ownedWrite: true });
  let resultTimer: ReturnType<typeof setTimeout> | undefined;
  const out: Partial<Record<Asked, { from: Mark; done: () => void }>> = {};
  /** A cleanup still out once its button let go of it: said in the head until the machine's own word on it. */
  const [cleaning, setCleaning] = createSignal(false, { ownedWrite: true });
  let cleaningTimer: ReturnType<typeof setTimeout> | undefined;
  const settle = (asked: Asked) => {
    const press = out[asked];
    delete out[asked];
    if (asked === "cleanup") {
      clearTimeout(cleaningTimer);
      setCleaning(false);
    }
    press?.done();
  };
  /** Sent only on an open line: with it down the app would hold the order and send it later, with nobody watching. */
  const ask = (asked: Asked): Promise<void> | void => {
    if (!lineUp()) return void live.setWhy(NO_LINE);
    return new Promise<void>((done) => {
      // One is running there: waited on again, never asked for twice.
      if (asked === "cleanup" && cleaning() && out.cleanup) return void (out.cleanup.done = done);
      clearTimeout(resultTimer);
      setResult("");
      settle(asked);
      const press = { from: markOf(report()), done };
      out[asked] = press;
      if (asked === "cleanup")
        cleaningTimer = setTimeout(() => {
          setCleaning(true);
          cleaningTimer = setTimeout(() => settle("cleanup"), CLEANING_MS);
        }, WAIT_MS);
      void live.act(ASKS[asked], { node: id() }).then((ok) => void (!ok && out[asked] === press && settle(asked)));
    });
  };
  // A refusal goes with its cause: a fresh measure has come, or the line it had none of is back.
  let measured = 0;
  createEffect(() => status()?.line === "open", (up) => void (up && live.why() === NO_LINE && live.setWhy("")));
  createEffect(report, (r) => {
    const { measuredAt } = markOf(r);
    if (measuredAt !== measured) live.setWhy("");
    measured = measuredAt;
    for (const asked of ["refresh", "cleanup"] as const) {
      const press = out[asked];
      if (!press || !answered(asked, press.from, r)) continue;
      settle(asked);
      if (asked === "cleanup" && r?.sweep) {
        setResult(sweepSaid(r.sweep));
        resultTimer = setTimeout(() => setResult(""), RESULT_MS);
      }
    }
  });
  onCleanup(() => {
    clearTimeout(resultTimer);
    settle("refresh");
    settle("cleanup");
  });
  const away = () => !props.online || !props.hubUp;
  // A machine that went away says nothing of what it was doing: a cleanup out is waited on no more, its button and its
  // chip let go together, so one pressed once it is back is always sent. Should the first still run there, the machine
  // refuses the second, and the first's result answers it.
  createEffect(away, (gone) => void (gone && settle("cleanup")));

  // ---------------------------------------------------------- how its cleanup is set
  const own = useAct("Not changed");
  const reset = useAct("Not changed");
  const [open, setOpen] = createSignal(false);
  const [asking, setAsking] = createSignal(false);
  const said = createMemo(() => workSaid(set(), report(), { online: props.online, hubUp: props.hubUp, hub: !!props.hub }));
  const rules = uid("nsto-r");
  const custom = createMemo(() => customOf(set()));
  let fold: HTMLButtonElement | undefined;
  let resetPill: HTMLButtonElement | undefined;
  /** Reset defaults was pressed from the keyboard's place on it, until the rules' row says all is given back. */
  let pressed = false;
  const giveBack = () => {
    pressed = !!resetPill && document.activeElement === resetPill;
    return reset.act("node.retention_configure", { node: id(), clear: custom() }).then((ok) => void (ok || (pressed = false)));
  };
  // The button goes as it succeeds: the focus it held goes to the rules' own row, never one put elsewhere since.
  createEffect(() => custom().length, (any) => {
    if (any || !pressed) return;
    pressed = false;
    requestAnimationFrame(() => {
      const at = document.activeElement;
      if (!at || at === document.body || !at.isConnected) fold?.focus({ preventScroll: true });
    });
  });
  /** A row's write: refused, the row goes back and its toast says why (the row's own). */
  const configure = async (args: Record<string, unknown>): Promise<Wrote> => (await own.act("node.retention_configure", { node: id(), ...args })) || own.why() || false;

  const limits = (group: LimitGroup) => (
    <For each={LIMITS.filter((limit) => limit.group === group)}>
      {(limit) => <LChoice name={limit.name} line={limit.line} value={limitValue(set()[limit.field])} options={limitOptions(limit, set()[limit.field], defaultOf(limit, report()))} onChange={(v) => configure(limitArgs(limit.field, v))} />}
    </For>
  );

  return (
    <>
      <LSection
        name="Storage"
        class="nsto"
        data={{ "data-storage": id() }}
        note={
          <span class="nsto-note">
            <Show when={report()?.measuredAt}>{(at) => <span class="num">{iso(`Updated ${since(at(), now())}`)}</span>}</Show>
            <Show when={!props.online}>
              <span class="u-chip">Offline</span>
            </Show>
            <Show when={!automatic()}>
              <span class="u-chip">Automatic off</span>
            </Show>
            <Show when={cleaning()}>
              <span class="u-chip">Cleaning</span>
            </Show>
          </span>
        }
      >
        <Show when={report()} fallback={<p class="us-none">No storage report yet</p>}>
          {(r) => <Glance report={r()} now={now()} fresh={!!result()} />}
        </Show>
        {/* Right under the figures they change, over the rows: in reach on a phone however many harnesses there are.
            A machine that is away and never said anything has nothing to press. */}
        <Show when={report() || props.online}>
          <LActs>
            <Show when={report()}>
              <PressPill label="Run cleanup" busy="Cleaning…" disabled={away()} onPress={() => ask("cleanup")} />
            </Show>
            <PressPill label="Refresh" busy="Refreshing…" disabled={away()} onPress={() => ask("refresh")} />
            <span class="u-sr nsto-result" role="status">
              {result()}
            </span>
            <Why why={live.why()} />
          </LActs>
        </Show>
        <Show when={report()}>{(r) => <Parts report={r()} set={set()} />}</Show>
      </LSection>
      <LSection
        name="Disk cleanup"
        class="nsto"
        data={{ "data-retention": id() }}
        note={
          <span class="nsto-note">
            <Show when={!props.online}>
              <span>Applies when online</span>
            </Show>
            {/* A button beside the name it is asked of, before anything here is set: small, and never one among the settings. */}
            <Btn icon="i-tip" class="nsto-ask" aria-haspopup="dialog" onClick={() => setAsking(true)}>
              {iso(WORK_ASK)}
            </Btn>
          </span>
        }
      >
        <LRows>
          <LSwitch name="Automatic cleanup" checked={automatic()} onChange={(enabled) => configure({ enabled })} />
          <li>
            <button type="button" class="us-row nsto-fold" ref={(b) => (fold = b)} aria-expanded={open() ? "true" : "false"} aria-controls={rules} onClick={() => setOpen(!open())}>
              <LWords name="Retention rules" line={<Facts of={rulesSaid(set(), report())} />} />
              <span class="us-row-e">
                <span class="us-row-v" data-custom={custom().length ? "" : undefined}>
                  {iso(custom().length ? `${custom().length} custom` : "Defaults")}
                </span>
                <Ic i="i-down" class="ic s" />
              </span>
            </button>
          </li>
        </LRows>
        <div id={rules} class="nsto-rules" hidden={!open()}>
          <Show when={open()}>
            <LRows label="Size">{limits("size")}</LRows>
            <LRows label="Idle">{limits("idle")}</LRows>
            <LRows label="Archived">{limits("archived")}</LRows>
            {/* Under the rows, not in the head: it comes with the first limit set, and never moves the row just pressed. */}
            <Show when={custom().length}>
              <LActs>
                <PressPill label="Reset defaults" busy="Resetting…" ref={(b) => (resetPill = b)} onPress={giveBack} />
              </LActs>
            </Show>
          </Show>
        </div>
        <Why why={reset.why()} />
      </LSection>
      <WorkSheet open={asking()} said={said()} onClose={() => setAsking(false)} />
    </>
  );
}
