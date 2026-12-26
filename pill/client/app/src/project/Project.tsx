// A project's own page (board 10e, "Project"), its hive mind at a glance: what waits on the member, what is being worked
// on now, its outcomes in the member's order with how much of each one's open work is active (a part's tasks count in
// its outcome), those put off for later in the same list after them (a quiet "Later" tag), the tasks in no outcome
// ("Other", a page of its own), its latest notices, and a composer that starts a discussion with Hive. All of it from
// rows the device holds: nothing here asks the hub for a project's closed tasks. An outcome is opened from a
// discussion, where Hive asks what it needs first, so the page has no Add
// outcome of its own: New discussion is the way in. What agents and Pill
// opened on their own is read under the project's Agent discussions (its
// menu), not here (UNIFIED_SPEC 7.5, A14).

import { For, Show, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { OTHER_OUTCOME, go, goBack, phone, previousPlace, type Place } from "../route";
import { backLabelFor, liveNames } from "../shell/backLabel";
import { shownScreen } from "../shell/shownPlace";
import { isPopoutWindow } from "../shell/popoutDesktop";
import { rootBack } from "../shell/wideBack";
import { status, usePage, useRow, useRows } from "../sync";
import { Composer } from "../thread/Composer";
import { dragProps } from "../attach/drag";
import { stand } from "../outcome/stand";
import { PriorityInfo } from "../outcome/Priority";
import { Ic, str } from "../ui";
import { CopyIdButton } from "../CopyId";
import { lines } from "../outcome/Long";
import { SyncChromeStatus, SyncOfflineBar } from "../shell/InitialSync";
import { Notices, WaitingOnYou, WorkingNow } from "../glance/Glance";
import { fill, flag, tally, type Tally } from "../glance/model";

/** An outcome's row: its name, how much of its open work is active, and what holds it up. */
function OutcomeRow(props: { name: string; t: Tally; tag?: string; onOpen?: () => void }): JSX.Element {
  const t = createMemo(() => props.t);
  return (
    <button type="button" class="gl-oc num" onClick={() => props.onOpen?.()}>
      <span class="gl-on">
        <span class="gl-t">{lines(props.name)}</span>
        <Show when={props.tag}>{(tag) => <span class="gl-tag">{tag()}</span>}</Show>
      </span>
      <Show when={t().open} fallback={<span class="sr">Nothing open</span>}>
        <span class="gl-d" aria-hidden="true">
          <Show when={fill(t())}>{(w) => <i style={{ width: `${w()}%` }} />}</Show>
        </span>
        <span class="gl-of">
          <b>{t().active}</b> of {t().open} active
        </span>
      </Show>
      <Show when={flag(t())}>{(says) => <span class="gl-st">{says()}</span>}</Show>
    </button>
  );
}

export function Project(props: { id: string }): JSX.Element {
  const project = useRow("project", () => props.id);
  const outcomes = useRows("outcome", () => ({ kind: "outcome", where: { project: props.id }, order: [{ field: "rank" }, { field: "created_rev" }] }));
  const items = useRows("item", () => ({ kind: "item", where: { project: props.id } }));
  // On a working set (Wave S3b) the project's open tasks are read a page at a time: four on their own as the page opens,
  // so each outcome's counts are whole for most projects, then "Load more".
  const itemsPage = usePage("items", () => ({ project: props.id }), { pages: 4, held: () => owed().length });
  const top = createMemo(() => outcomes().filter((o) => !o.parent && o.state === "open"));
  const later = createMemo(() => outcomes().filter((o) => !o.parent && o.state === "later"));
  // Each outcome's own id and its parts' ids, all the way down.
  const under = createMemo(() => {
    const kids = new Map<string, string[]>();
    for (const o of outcomes()) if (o.parent) kids.set(str(o.parent), [...(kids.get(str(o.parent)) ?? []), str(o.id)]);
    const all = (id: string): string[] => [id, ...(kids.get(id) ?? []).flatMap(all)];
    return (id: string) => new Set(all(id));
  });
  const owed = createMemo(() => items().filter((i) => i.state === "open" || i.state === "later"));
  const tallyOf = (ids: ReadonlySet<string>): Tally => {
    const me = status()?.member ?? null;
    return tally(owed().filter((i) => ids.has(str(i.outcome))), (i) => stand(i, me));
  };
  /** The tasks in no outcome. */
  const other = createMemo(() => tallyOf(new Set([""])));
  const discuss = () => go({ project: props.id, screen: { kind: "new" } });
  const open = (id: string) => go({ project: props.id, screen: { kind: "outcome", id } });
  const name = () => str(project()?.name);
  // Back to where the project was opened from; with nothing behind it in this session, the project's own list (a
  // phone's, which this page is opened from: its parent, as `route.ts` says of `overview`).
  const list = (): Place => ({ project: props.id, screen: { kind: "none" } });
  // In a pop-out as narrow as a phone the page is that list too (`App.tsx`): Back there only to the screen it was come to from.
  const backs = () => shownScreen().kind === "overview" || !!rootBack();
  const backSays = () => backLabelFor(previousPlace() ?? list(), liveNames);
  // There its bar stands as a root's, Home's overview's beside it: its line only with something under it.
  const pop = isPopoutWindow();
  const [scrolled, setScrolled] = createSignal(false);
  return (
    <div class="main nar dk s10e pjo" aria-labelledby="pj-t" onScroll={(e) => pop && setScrolled(e.currentTarget.scrollTop > 2)}>
      <Show
        when={!phone()}
        fallback={
          <header class={{ pgh: true, wrh: true, "ho-bar": pop }} data-under={pop && scrolled() ? "1" : undefined}>
            <Show when={backs()}>
              <button type="button" class="ib" aria-label={backSays()} title={backSays()} onClick={() => void goBack(list())}>
                <Ic i="i-back" />
              </button>
            </Show>
            <h1 class="tt who" id="pj-t">
              {name()}
            </h1>
            <SyncChromeStatus />
          </header>
        }
      >
        <div class="mh">
          <h1 class="tt" id="pj-t">
            {name()}
          </h1>
          <SyncChromeStatus />
          <button type="button" class="btn pj-nd" onClick={discuss}>
            New discussion
          </button>
        </div>
      </Show>
      <SyncOfflineBar />
      <div class="gl pj-gl">
        <WaitingOnYou project={props.id} />
        <WorkingNow project={props.id} />
        <Show
          when={top().length || later().length || owed().length}
          fallback={
            <div class="pj-none">
              <p class="nil">No outcomes yet</p>
              <p class="q">Tell Hive what done looks like. It asks what it needs, then opens the outcome.</p>
            </div>
          }
        >
          <section class="gl-p" aria-labelledby="gl-out">
            <div class="gl-h">
              <h2 id="gl-out">Outcomes</h2>
              <PriorityInfo />
            </div>
            <ol class="gl-l" aria-label="Outcomes">
              <For each={[...top(), ...later()]} keyed={(o) => str(o.id)}>
                {(o) => (
                  <li class="gl-r gl-ro cpw" {...dragProps(() => ({ kind: "outcome", id: str(o().id), title: str(o().title) }))}>
                    <OutcomeRow name={str(o().title)} tag={o().state === "later" ? "Later" : undefined} t={tallyOf(under()(str(o().id)))} onOpen={() => open(str(o().id))} />
                    <CopyIdButton id={str(o().id)} kind="outcome" class="ib cpr" small label={`Copy ID for ${str(o().title)}`} />
                  </li>
                )}
              </For>
              <Show when={other().open > 0}>
                <li class="gl-r gl-ro">
                  <OutcomeRow name="Other" t={other()} onOpen={() => open(OTHER_OUTCOME)} />
                </li>
              </Show>
            </ol>
            <Show when={itemsPage.hasMore()}>
              <button type="button" class="lk pgm num" aria-busy={itemsPage.state().loading ? "true" : undefined} onClick={() => itemsPage.more()}>
                {itemsPage.label()}
              </button>
            </Show>
          </section>
        </Show>
        <Notices project={props.id} />
      </div>
      {/* A phone opens this page from the project's list; its dock's New starts the discussion. */}
      <Show when={!phone()}>
        <Composer thread={null} project={props.id} name="Hive" autoFocus />
      </Show>
    </div>
  );
}
