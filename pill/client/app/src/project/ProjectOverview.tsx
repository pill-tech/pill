// A project's Overview, redesigned (`feat:project_overview_v2`, wiki ux/project-overview-v2): the one place a project is
// steered from. What needs the member or is moving now, one short band of a fixed height (`NowBand.tsx`); then what the
// project works towards, every outcome in priority order, put in order here (`outcome/OutcomeLedger.tsx`); and a composer
// that starts a discussion with Hive. Where the hub does not offer it, `Project.tsx` is drawn as it was.
//
// A chunk of its own, and the first screen of a page opened at a project: it draws no file, so it waits for none of what
// draws one (`kit/later.tsx`, `alone`).

import { Show, createEffect, createMemo, createSignal, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import type { Ranked } from "../glance/Glance";
import "../i18n/catalogs/en/outcomes";
import "../i18n/catalogs/en/project";
import { t } from "../i18n/t";
import { Btn } from "../kit/Button";
import { OutcomeLedger, takeOpened } from "../outcome/OutcomeLedger";
import { ranksOn } from "../outcome/figures";
import { useFigures } from "../outcome/useFigures";
import { useOutcomeOrder } from "../outcome/useOutcomeOrder";
import { phone } from "../route";
import { useSettings } from "../settings/state";
import { SyncChromeStatus, SyncOfflineBar } from "../shell/InitialSync";
import { ScreenTrail } from "../shell/ScreenTrail";
import { keepListScroll } from "../shell/listScroll";
import { isPopoutWindow } from "../shell/popoutDesktop";
import { sendSaid } from "../shell/sendSaid";
import { useTrail } from "../shell/useTrail";
import { useRow, useRowsLoaded } from "../sync";
import { Composer } from "../thread/Composer";
import { Ic, str } from "../ui";
import { NowBand } from "./NowBand";
import "./overview.css";

/** A project that is paused or stopped says so first, with the way on for a member who has it in Settings. */
function Off(props: { project: Row }): JSX.Element {
  const stopped = () => props.project.state === "stopped";
  const settings = useSettings();
  const may = () => settings()?.some((s) => s.scope === "project" && s.name === (stopped() ? "Stop" : "Pause")) === true;
  // One press, one answer: the hub refuses a second, and a toast would say it failed after it had not.
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  // Apart from the signal, which a second press in the same moment would read as it was.
  let asked = false;
  const ask = (now: boolean) => void setBusy((asked = now));
  createEffect(() => props.project.state, () => ask(false));
  const on = () => {
    if (asked) return;
    ask(true);
    const project = str(props.project.id);
    const sent = stopped() ? sendSaid("project.start", { project }, t("outcomes.now.notStarted")) : sendSaid("project.resume", { project }, t("outcomes.couldnt.resume"));
    // Taken, it stays so until the project's row says it.
    sent.answer.then((a) => void (a.ok || ask(false)), () => ask(false));
  };
  return (
    <div class="po-off" role="status">
      <Ic i={stopped() ? "i-stop" : "i-pause"} class="ic" />
      <span>{stopped() ? t("outcomes.now.stopped") : t("common.paused")}</span>
      <Show when={may()}>
        <Btn onClick={on} disabled={busy()}>{stopped() ? t("common.start") : t("outcomes.resume")}</Btn>
      </Show>
    </div>
  );
}

/** How much of the page's foot the phone's dock stands over. */
function dockOver(page: HTMLElement | undefined): { bottom: number } {
  const dock = document.querySelector<HTMLElement>(".u-dock")?.getBoundingClientRect();
  return { bottom: page && dock?.height ? Math.max(0, page.getBoundingClientRect().bottom - dock.top) : 0 };
}

export function ProjectOverview(props: { project: string }): JSX.Element {
  const project = useRow("project", () => props.project);
  const { rows: all, loaded } = useRowsLoaded("outcome", () => ({ kind: "outcome", where: { project: props.project }, order: [{ field: "rank" }, { field: "created_rev" }] }));
  const open = createMemo(() => all().filter((o) => !o.parent && o.state === "open"));
  const later = createMemo(() => all().filter((o) => !o.parent && o.state === "later"));
  const listed = createMemo(() => [...open(), ...later()].map((o) => str(o.id)));

  // What scrolls: the page itself on a phone, else what stands between its bar and its composer. There a drag sets the
  // order; over the composer, and anywhere else, it is a reference.
  let page: HTMLElement | undefined;
  let body: HTMLElement | undefined;
  const scroller = () => (untrack(phone) ? page : body) ?? null;
  const order = useOutcomeOrder(() => props.project, open, { area: scroller, scroller, inset: () => (untrack(phone) ? dockOver(page) : null) });
  const figures = useFigures(() => props.project, all, listed);
  const ranks = createMemo(() => ranksOn(all(), figures.owed(), order.standing().map((o) => str(o.id))));
  const rankOf = (thread: Row): Ranked | null => {
    const rank = ranks().get(str(thread.id));
    return rank ? { rank, title: str(order.standing()[rank - 1]?.title) } : null;
  };

  // Come back to by a step back: where it was scrolled, with the keyboard on the outcome that was opened.
  const kept = keepListScroll(`overview ${untrack(() => props.project)}`);
  const cameBack = untrack(() => kept.back());
  const wasOpened = untrack(() => takeOpened(props.project));
  const back = cameBack ? wasOpened : null;

  const trail = useTrail();
  // Under its project's own crumb this page is its Overview; with none drawn, the title is what names the project.
  const crumbed = createMemo(() => trail.drawn().some((c) => c.to?.screen.kind === "none" && c.to.project === props.project));
  const title = () => (crumbed() ? t("common.overview") : str(project()?.name));
  // In a pop-out as narrow as a phone its bar stands as a root's: its line only with something under it.
  const pop = isPopoutWindow();
  const [scrolled, setScrolled] = createSignal(false);
  // Beside a sidebar what is under the bar fades out, once there is any.
  const [under, setUnder] = createSignal(false);
  const heading = (cls: Record<string, boolean>) => (
    <h1 class={{ tt: true, ...cls, "u-trail-fixed": crumbed(), "pj-ov": crumbed() }} id="pj-t">
      {title()}
    </h1>
  );
  return (
    <div class="main nar dk s10e pjo po" aria-labelledby="pj-t" ref={(el: HTMLElement) => (page = el)} onScroll={(e) => pop && setScrolled(e.currentTarget.scrollTop > 2)}>
      <Show
        when={!phone()}
        fallback={
          <header class={{ pgh: true, wrh: true, "ho-bar": pop }} data-under={pop && scrolled() ? "1" : undefined}>
            <ScreenTrail trail={trail.drawn} />
            {heading({ who: true })}
            <SyncChromeStatus />
          </header>
        }
      >
        <div class="mh" data-trail-host>
          <ScreenTrail trail={trail.drawn} />
          {heading({})}
          <SyncChromeStatus />
        </div>
      </Show>
      <SyncOfflineBar />
      <div class="gl pj-gl" ref={(el: HTMLElement) => (kept(el), (body = el))} data-under={under() ? "1" : undefined} onScroll={(e) => setUnder(e.currentTarget.scrollTop > 2)}>
        <Show when={project()?.state === "paused" || project()?.state === "stopped" ? project() : null}>{(p) => <Off project={p()} />}</Show>
        <NowBand project={props.project} back={cameBack} rankOf={rankOf} />
        <OutcomeLedger project={props.project} all={all} loaded={loaded} open={open} later={later} order={order} figures={figures} back={back} />
      </div>
      {/* A phone opens this page from the project's list; its dock's New starts the discussion. */}
      <Show when={!phone()}>
        <Composer thread={null} project={props.project} name="Hive" autoFocus={!back} />
      </Show>
    </div>
  );
}
