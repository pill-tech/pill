// A rule or a role one of the record's own asks proposes (`rule.add`, `rule.edit`, `role.create`, `role.update`), read
// and edited in one place, the same on a thread's card and on Inbox's ask page:
//
//   - one line at its head: what it is, and Edit at its end; its fields open, Cancel stands there instead, and once one
//     is changed Edited and Reset, on the same line, so nothing under it moves. Inbox's page asks "Create this role?" over
//     it already, and takes Edit onto that line (`ProposalActions`), with no second head;
//   - a rule is its words. A role is its Pill Pal beside its name and when to use it, its model and how many at once;
//     Edit turns those into fields where they stand (`ProposalEditor.tsx` `RuleFields`, `RoleFields`);
//   - under them, one list: whose it is where that is not the ask's own project, what else it sets (a grant, a limit,
//     where it runs), a label and a value each, and why it was proposed, unless the ask over it says so already. A field
//     left as every role has it is not said, and one the command sets always is (`proposalFacts.ts`).

import { For, Match, Show, Switch, createMemo } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { useModel } from "../model";
import { status, useRow } from "../sync";
import { RoleBotAvatar } from "../board/RoleBotAvatar";
import { HarnessMark } from "../kit/ModelPicker";
import { chipFaceOf, effortWord, rowIn, rowName } from "../kit/modelPick";
import { usePickerData } from "../thread/pickerData";
import type { PickerData } from "../thread/pickerData";
import { harnessName, markOf } from "../ui";
import { heldOf } from "./held";
import { editDirty, harnessKept, pickOf, proposalOf } from "./askEdits";
import type { ModelPick, Proposal } from "./askEdits";
import { editsGoing, resetDraft, shownDraft } from "./askEditSend";
import { EditedMark, RoleFields, RuleFields, editorShown, editsInPlace, openFields, pickValue, proposalName } from "./ProposalEditor";
import { ReviewBlocks } from "./ReviewBlocks";
import { commandOf } from "./native";
import { factLabel, factValue } from "./factWords";
import { ROLE_PICK_WHOLE_FEATURE, RUNS_ON, atOnceWas, cardFacts, factsEdited, keptFallbacks, modelWas, speedSaid, speedSays, wasWords, whose, whySaid } from "./proposalFacts";
import type { CardFacts, Fact, Placing } from "./proposalFacts";
import "../design/asks-interactive.css";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

/**
 * Edit; its fields open, Cancel in its place, and once changed, Edited and Reset. `id`: the card's, whose first field
 * takes the keyboard.
 */
export function ProposalActions(props: { ask: string; part: Row; id: string; disabled?: boolean; class?: string }): JSX.Element {
  let el: HTMLSpanElement | undefined;
  const pid = () => str(props.part.id);
  const off = () => !!props.disabled || editsGoing(props.ask, pid());
  const dirty = () => editDirty(props.part, heldOf(props.ask, pid()).edit);
  /** The fields put away, as proposed. What was pressed goes with them: the keyboard stays here, on Edit. */
  const put = () => {
    resetDraft(props.ask, pid());
    queueMicrotask(() => el?.querySelector("button")?.focus());
  };
  return (
    <Show when={editsInPlace(props.part)}>
      <span class={`aki-act${props.class ? ` ${props.class}` : ""}`} ref={(e) => (el = e)}>
        <Show
          when={editorShown(props.ask, props.part)}
          fallback={
            <button type="button" class="lk aki-edit" aria-label={t("asks.editWhat", { what: proposalName(props.part) })} disabled={off()} onClick={() => openFields(props.ask, pid(), props.id)}>
              {t("asks.w.edit")}
            </button>
          }
        >
          <Show
            when={dirty() || props.part.edited_by_member}
            fallback={
              <button type="button" class="lk aki-cancel" aria-label={t("asks.prop.cancel", { what: proposalName(props.part) })} disabled={off()} onClick={put}>
                {t("asks.w.cancel")}
              </button>
            }
          >
            <EditedMark edited dirty={dirty()} label={proposalName(props.part)} onReset={put} />
          </Show>
        </Show>
      </span>
    </Show>
  );
}

/** Whether a harness has a mark of its own to be told by: any other wears the server's, and is named beside it. */
const marked = (harness: string | null, data: PickerData): boolean => markOf(harness) !== "i-server" || !!data.iconOf(harness);

/**
 * A model as its chip says it, read and not picked: its harness's mark, its name, its effort and its speed. The harness
 * is named too: to a screen reader, and to everyone where it has no mark of its own. The speed is the one proposed,
 * whatever this device's catalogue still offers. `kept`: the harness it runs in where the model names none; `unread`:
 * not known yet, so no mark is drawn, never a guess.
 */
function ModelWords(props: { value: ModelPick | null; data: PickerData; none?: string; kept?: string | null; unread?: boolean }): JSX.Element {
  const v = () => ({ ...pickValue(props.value), harness: props.value?.harness || props.kept || null });
  const row = createMemo(() => rowIn(props.data.index(), v()) ?? rowIn(props.data.index(), { ...v(), harness: null }));
  const face = createMemo(() => chipFaceOf(row(), v(), props.none ?? t("asks.fact.defaultModel")));
  const harness = () => (props.value?.model ? (v().harness ?? (props.unread ? null : (row()?.harness ?? null))) : null);
  const speed = () => (props.value?.model ? speedSaid(props.value.speed) : "");
  return (
    <>
      <Show when={harness()}>
        <HarnessMark harness={harness()} icon={props.data.iconOf(harness())} small />
      </Show>
      <bdi class="aki-m-n">{face().name}</bdi>
      <Show when={harness()}>
        <bdi class={marked(harness(), props.data) ? "sr" : "aki-m-q"}>{harnessName(harness())}</bdi>
      </Show>
      <Show when={face().effort}>
        <span class="aki-m-q">{face().effort}</span>
      </Show>
      <Show when={speed()}>
        <span class="aki-m-q">{speed()}</span>
      </Show>
    </>
  );
}

/** One of a changed role's own fields, as a row. `words`: it runs on, so what it was goes under it, not beside it. */
type Changed = { key: string; label: string; value: () => JSX.Element; was: string; words?: boolean };

const atOnceWords = (n: number | null): string => (n === null ? t("asks.fact.noLimit") : String(n));
/** A fact's value as it is read: a harness by its name, an effort and a speed in their words, anything else as the hub names it. */
const valueWords = (key: string, value: string): string => (key === "harness" ? harnessName(value) : key === "effort" ? effortWord(value) : key === "speed" ? speedSays(value) : value);

export function ProposalCard(props: {
  ask: string;
  /** The ask's row: a rule or a role of its project does not say so, nor a card the reason the ask gives itself. */
  row: Row | null | undefined;
  part: Row;
  id: string;
  thread: string | null;
  /** Whether it is answered here: read as it stands, there is nothing to edit. */
  live: boolean;
  disabled?: boolean;
  /** Its head's level; none where the question over it is its head (Inbox's page). */
  head?: 3 | 4;
  /** Whether it says whose it is: where not the ask's own project's, unless told (`proposalFacts.ts`). */
  placing?: Placing;
}): JSX.Element {
  const m = useModel();
  const data = usePickerData(m);
  const command = () => commandOf(props.part);
  const args = (): Row => command()?.args ?? {};
  const role = () => command()?.name.startsWith("role.") ?? false;
  const changes = () => command()?.name === "role.update" || command()?.name === "rule.edit";
  const proposal = createMemo(() => proposalOf(props.part));
  const off = () => !!props.disabled || editsGoing(props.ask, str(props.part.id));
  const editing = () => props.live && editorShown(props.ask, props.part);
  const facts = createMemo((): CardFacts => {
    const f = cardFacts(props.part, str(props.row?.project) || null, props.placing);
    return f.why && whySaid(props.row, f.why) ? { ...f, why: "" } : f;
  });
  const target = useRow("role", () => (command()?.name === "role.update" ? str(args().role) || null : null));
  const rule = useRow("rule", () => (command()?.name === "rule.edit" ? str(args().rule) || null : null));
  /** Whose rule or role it changes, where the card says so (`placing`). */
  const theirs = createMemo(() => (changes() ? whose(facts(), role() ? target() : rule(), str(props.row?.project) || null, (id) => str(m.projects().find((p) => p.id === id)?.name).trim(), props.placing) : { scope: "", what: "" }));
  const roleOf = () => (proposal()?.kind === "role" ? (proposal() as Extract<Proposal, { kind: "role" }>) : null);
  const says = (f: "name" | "text" | "model" | "at_once") => !!roleOf()?.fields.includes(f);
  // A role changed is called what it is now, its new name one of its changes; a new one, what it was proposed as, so its
  // pal does not change with every letter typed.
  const name = () => (changes() ? str(target()?.name) || facts().was.Name || "" : str(args().name));
  /** Its model as it reads now, the member's pick while its fields are open. */
  const pick = (): ModelPick | null => {
    const d = roleOf() && says("model") ? shownDraft(props.ask, props.part, roleOf()!) : null;
    return d?.kind === "role" ? d.model : null;
  };
  /** The harness it runs in where its model names none: said in a row of its own, else the role's, which the change keeps. */
  const kept = (): string | null => facts().facts.find((f) => f.key === "harness" && !f.was)?.value || harnessKept(props.part, target());
  const unread = () => command()?.name === "role.update" && !target() && !kept();
  /** What the card lists beside its fields; those open, only what they leave standing and what they cannot show. */
  const shown = createMemo((): readonly Fact[] => {
    const all = facts().facts;
    const r = roleOf();
    if (!editing() || !r?.fields.includes("model")) return all;
    const now = pick();
    const left = factsEdited(all, r.model, now, changes() && !status()?.features?.includes(ROLE_PICK_WHOLE_FEATURE) ? { had: facts().was.Effort ?? "" } : null);
    if (!now) return left;
    // The picker's chip says a harness by its mark alone, and a speed only as far as this device's catalogue offers it.
    const v = { ...pickValue(now), harness: now.harness ?? kept() };
    const fast = speedSaid(now.speed);
    const more: Fact[] = [];
    if (v.harness && !marked(v.harness, data)) more.push({ key: "harness", label: "Harness", value: v.harness, was: "" });
    if (fast && chipFaceOf(rowIn(data.index(), v), v).speed !== fast) more.push({ key: "speed", label: "Speed", value: fast, was: "" });
    return [...more.filter((f) => !left.some((l) => l.key === f.key)), ...left];
  });
  /** The pal wears the mark of the harness it would run in: none once the member took its model away, harness and all. */
  const runsOn = (): string | null => {
    const on = pick();
    if (!on && roleOf()?.model) return null;
    const own = on?.harness || str(args().harness) || kept();
    return own || (on && !unread() ? (rowIn(data.index(), pickValue(on))?.harness ?? null) : null);
  };
  const modelName = (m: string) => {
    const row = rowIn(data.index(), pickValue({ model: m, harness: null, effort: null }));
    return rowName(row ?? { harness: "", model: m });
  };

  /** Its own fields as rows, where it changes one that is there: each beside what it was. */
  const changed = createMemo((): Changed[] => {
    if (!changes()) return [];
    const f = facts();
    const out: Changed[] = [];
    const r = roleOf();
    if (r?.fields.includes("name")) out.push({ key: "name", label: "Name", value: () => <bdi>{r.name}</bdi>, was: f.was.Name ?? "" });
    if (r?.fields.includes("model")) out.push({ key: "model", label: "Model", value: () => <ModelWords value={r.model} data={data} none={str(target()?.built_in) ? t("asks.fact.noModel") : undefined} kept={kept()} unread={unread()} />, was: modelWas(f, modelName, harnessName) });
    if (r?.fields.includes("at_once")) out.push({ key: "at_once", label: "At once", value: () => atOnceWords(r.at_once), was: atOnceWas(f) });
    if (r?.fields.includes("text") && !f.diff) out.push({ key: "text", label: "When to use", value: () => <bdi>{r.text}</bdi>, was: f.was["When to use"] ?? "", words: true });
    return out;
  });
  /** What its open fields were, in one row, each by its field's name: the fields say what it would be. */
  const before = createMemo((): Array<{ label: string; was: string }> => {
    if (!changes()) return [];
    const f = facts();
    const all = role()
      ? [
          { label: t("asks.w.name"), was: f.was.Name ?? "" },
          { label: "When to use", was: f.was["When to use"] ?? "" },
          { label: t("asks.w.model"), was: modelWas(f, modelName, harnessName) },
          { label: "At once", was: atOnceWas(f) },
        ]
      : [{ label: "", was: f.was.Text ?? "" }];
    return all.filter((x) => x.was);
  });
  /** What a role's model runs with, where a row says it: right under the model, its open field or its row. */
  const beside = createMemo(() => (says("model") && (editing() || changes()) ? shown().filter((f) => RUNS_ON.has(f.key)) : []));

  /** A fact's value: a fallback as every model reads, from the command or, kept, the role; anything else as the hub names it. */
  const Value = (p: { fact: Fact }): JSX.Element => {
    const models = () => (p.fact.key !== "fallbacks" ? [] : Array.isArray(args().fallbacks) ? (args().fallbacks as Row[]) : keptFallbacks(p.fact.value, target())).map(pickOf).filter((m) => m !== null);
    return (
      <Show when={models().length} fallback={<bdi>{factValue(valueWords(p.fact.key, p.fact.value))}</bdi>}>
        <For each={models()}>
          {(m) => (
            <span class="aki-m">
              <ModelWords value={m} data={data} />
            </span>
          )}
        </For>
      </Show>
    );
  };
  const Was = (p: { was: string; of: string }): JSX.Element => (
    <Show when={p.was}>
      <span class="aki-was">
        {t("asks.prop.was")} <bdi>{factValue(wasWords(valueWords(p.of, p.was), p.of))}</bdi>
      </span>
    </Show>
  );
  const Said = (p: { fact: Fact }): JSX.Element => (
    <div data-fact={p.fact.key}>
      <dt>{factLabel(p.fact.label)}</dt>
      <dd data-lines={p.fact.key === "fallbacks" ? "" : undefined}>
        <Value fact={p.fact} />
        <Was was={p.fact.was} of={p.fact.key} />
      </dd>
    </div>
  );
  /** Everything beside its fields, on one value edge: whose it is, what changes (read), what each was (edited), its grants, why. */
  const List = (): JSX.Element => (
    <Show when={theirs().scope || shown().length || facts().why || (editing() ? before().length : changed().length)}>
      <dl class="aki-facts">
        <Show when={theirs().scope}>
          <div data-fact="scope">
            <dt>{t("asks.fact.scope")}</dt>
            <dd>
              <bdi>{factValue(theirs().scope)}</bdi>
            </dd>
          </div>
        </Show>
        <Show
          when={editing()}
          fallback={
            <For each={changed()}>
              {(r) => (
                <>
                  <div>
                    <dt>{factLabel(r.label)}</dt>
                    <dd data-lines={r.words ? "" : undefined}>
                      <span class="aki-m">{r.value()}</span>
                      <Was was={r.was} of={r.key} />
                    </dd>
                  </div>
                  <Show when={r.key === "model"}>
                    <For each={beside()}>{(f) => <Said fact={f} />}</For>
                  </Show>
                </>
              )}
            </For>
          }
        >
          <For each={beside()}>{(f) => <Said fact={f} />}</For>
          <Show when={before().length}>
            <div>
              <dt>{t("asks.prop.wasName")}</dt>
              <dd data-was="">
                <For each={before()}>
                  {(w) => (
                    <>
                      <Show when={w.label}>
                        <span class="aki-was">{factLabel(w.label)}</span>
                      </Show>
                      <bdi>{factValue(w.was)}</bdi>
                    </>
                  )}
                </For>
              </dd>
            </div>
          </Show>
        </Show>
        <For each={shown().filter((f) => !beside().includes(f))}>{(f) => <Said fact={f} />}</For>
        <Show when={facts().why}>
          <div data-fact="why">
            <dt>{t("asks.why")}</dt>
            <dd>
              <span>{facts().why}</span>
            </dd>
          </div>
        </Show>
      </dl>
    </Show>
  );
  /** Its words changed at length: line by line, as any ask draws a change, until they are edited. */
  const diff = () => (!editing() && changes() ? facts().diff : null);
  /** The hub's own line for whose it is, where its row or its project is not read here: never a change to no one's. */
  const Theirs = (): JSX.Element => (
    <Show when={theirs().what}>
      <p class="aki-role-h">
        <bdi>{theirs().what}</bdi>
      </p>
    </Show>
  );
  /** A role by its name; one not read yet, by what the ask calls its change. */
  const Named = (): JSX.Element => (
    <Show
      when={name()}
      fallback={
        <b class="aki-role-n">
          <bdi>{theirs().what || str(props.row?.title)}</bdi>
        </b>
      }
    >
      <b class="aki-role-n">
        <bdi>{name()}</bdi>
      </b>
      <Theirs />
    </Show>
  );
  const Blocks = (p: { blocks: Row[]; k: string }): JSX.Element => (
    <Show when={p.blocks.length}>
      <ReviewBlocks blocks={p.blocks} ask={props.ask} part={props.live ? str(props.part.id) : null} thread={props.thread} id={`${props.id}-${p.k}`} live={props.live} />
    </Show>
  );

  return (
    <section class={{ "aki-card": true, "aki-ed-box": editing() }} id={props.id} data-kind={role() ? "role" : "rule"} data-edited={editing() && (editDirty(props.part, heldOf(props.ask, str(props.part.id)).edit) || props.part.edited_by_member) ? "" : undefined} aria-label={props.head ? undefined : role() ? t("asks.w.role") : t("asks.prop.rule")} aria-labelledby={props.head ? `${props.id}-h` : undefined}>
      <Show when={props.head}>
        <div class="aki-sec-h">
          <Show when={props.head === 3} fallback={<h4 class="aki-h" id={`${props.id}-h`}>{role() ? t("asks.w.role") : t("asks.prop.rule")}</h4>}>
            <h3 class="aki-h" id={`${props.id}-h`}>
              {role() ? t("asks.w.role") : t("asks.prop.rule")}
            </h3>
          </Show>
          <Show when={props.live}>
            <ProposalActions ask={props.ask} part={props.part} id={props.id} disabled={props.disabled} />
          </Show>
        </div>
      </Show>
      <Show
        when={role()}
        fallback={
          <>
            <Theirs />
            <Switch>
              <Match when={editing() && proposal()?.kind === "rule" && (proposal() as Extract<Proposal, { kind: "rule" }>)}>{(p) => <RuleFields ask={props.ask} part={props.part} proposal={p()} id={props.id} disabled={off()} />}</Match>
              <Match when={!diff()}>
                <p class="aki-words">{str(args().text)}</p>
              </Match>
            </Switch>
            <Blocks blocks={diff() ? [diff()!] : []} k="df" />
            <Show when={!editing() && !diff() && facts().was.Text}>
              <p class="aki-was">
                {t("asks.prop.was")} <bdi>{wasWords(facts().was.Text ?? "", "text")}</bdi>
              </p>
            </Show>
            <List />
          </>
        }
      >
        <div class="aki-role">
          <span class="aki-pal" aria-hidden="true">
            <RoleBotAvatar role={name()} harness={runsOn()} size={44} edge />
          </span>
          <div class="aki-role-b">
            <Show
              when={editing() && roleOf()}
              fallback={
                <div class="aki-role-id">
                  <Named />
                  <Show when={!changes() && str(args().text).trim()}>
                    <p class="aki-words">{str(args().text)}</p>
                  </Show>
                </div>
              }
            >
              {(p) => (
                <>
                  <Show when={!says("name")} fallback={<Theirs />}>
                    <div class="aki-role-id">
                      <Named />
                    </div>
                  </Show>
                  <RoleFields ask={props.ask} part={props.part} proposal={p()} data={data} id={props.id} kept={kept()} disabled={off()} />
                </>
              )}
            </Show>
            <Show when={!editing() && !changes() && roleOf()}>
              {(r) => (
                <ul class="aki-toks" aria-label={t("asks.prop.runsOn")}>
                  <li class="aki-tok">
                    <ModelWords value={r().model} data={data} />
                  </li>
                  <li class="aki-tok">{((n) => (n === null ? t("asks.prop.noLimit") : t("asks.prop.atOnce", { n })))(r().at_once)}</li>
                </ul>
              )}
            </Show>
            <Blocks blocks={diff() ? [diff()!] : []} k="df" />
            <List />
          </div>
        </div>
      </Show>
      <Blocks blocks={facts().rest} k="bk" />
    </section>
  );
}
