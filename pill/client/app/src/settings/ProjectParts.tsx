// A project's settings parts that change how its work runs: the places it may use, as one list (each on or off,
// machines in the order they are tried, one Isolated VM or cloud sandbox tasks may be sent to; each row its name, what
// it is and its state, its controls at its end: A21), the integrations
// its work may use (each opens its page in the system window), and pausing, stopping or archiving it. Hive picks the best enabled place for each task from what the task needs; anything
// more to say about where work runs goes in the project's Rules wiki page.

import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { allTargets } from "@pill/sync";
import { Switch as Toggle } from "@ui-sdk/solid/switch";
import { useModel } from "../model";
import { hasFeature } from "../features";
import { send, useHealth, useRow, useRows } from "../sync";
import { Ic, str } from "../ui";
import { Select } from "../Select";
import { IconPicker } from "../shell/IconPicker";
import { Page } from "../kit/Page";
import { ScreenTrail } from "../shell/ScreenTrail";
import { Confirm as KitConfirm, Sheet } from "../kit/Sheet";
import { Field } from "../kit/Field";
import { Btn } from "../kit/Button";
import { toast } from "../kit/Toast";
import { cadenceOptions, cadenceOf } from "../wiki/words";
import { CHECK_INS, DESCRIPTION, FOLDER_WORDS, INTEREST_MODES, LIFE_PAGE, QUIET, WORDS, archivedToast, checkInName, descriptionFault, descriptionSent, firstMachine, folderFault, folderRefusal, folderResnap, folderSnap, folderWord, foldersAfter, machineChoices, memoryAsk, mins, nameFault, oneLine, onUnlessOff, pickedWords, projectCanNotify, projectFolders, sentWire, stateWord, takes, withSaved } from "./projectPage";
import type { FolderSnap, SentFolder } from "./projectPage";
import { plainWords } from "../shell/refusals";
import { composing } from "../shell/inlineRename";
import "../design/project-page.css";
import "../design/settings-lineless.css";
import "../design/settings-ends.css";
import "../design/settings-surfaces.css";
import "../design/settings-next.css";
import { answering } from "../asks/askRow";
import { Help, Why, useAct } from "./Form";
import { AdvancedRow, useSent } from "./Advanced";
import { CHECK_IN_ADVANCED, COALESCE, DEBOUNCE, EMPTY_BACKOFF, REVIEW_ADVANCED, ROTATE_REVIEW, STALE_WAKES, WARM_OVER, checkInPolicyOf, presetOptions, reviewTuningOf } from "./advancedWords";
import type { Presets } from "./advancedWords";
import { Confirm } from "./Overlay";
import { StopsList } from "../shell/Stops";
import { useReaching } from "./Reach";
import { keepAsking, overlayOpen } from "./nameFocus";
import { useTargets } from "./PlaceTargetPicker";
import { machineHealth, machineLabel } from "./placesWords";
import { offeredChain } from "../thread/failover";
import { FailoverBadge, FailoverOrder } from "../thread/FailoverBadge";
import { LRow, LRows, LSection } from "./DetailParts";
import { ProjectFolderAccess } from "./FolderAccess";
import { ProjectCards } from "./VaultSection";
import { discussBrief } from "../route";
import { gitLabel } from "./Git";
import { connHealth, connMeta } from "./connections";
import { newIntegration } from "./briefs";
import { openSystem } from "./state";
import { go, settingsAt } from "../route";
import { lastOn, machineLineState, moved, placesList, targetLineState, unplacedNodes } from "./projectPlaces";
import { integrationRows, useCatalog, useMachines } from "./integrations/api";
import { ActiveLinks, PUBLIC_LINKS_HINT, PUBLIC_LINKS_NAME } from "../chat/SharedLinks";
import { cardsOnHub } from "../chat/cardsData";
import { accessSays, entryOf, machineName, policyFor, profileMachine, withReason, accessAcross, accessInRow, shownAs, shownProfiles, unifiedIds, profilesNow } from "./integrations/catalog";
import type { Entry, ProfileRow } from "./integrations/types";
import { openIntegrations } from "./integrations/launch";
import { gitLeft, gitState } from "./integrations/Area";
import type { Badge, Kept, PlaceLine } from "./projectPlaces";
import { findOf } from "./find";
import "../i18n/catalogs/en/memory";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { factComma } from "./commas";

const BADGE = { Local: "settings.projectParts.badgeLocal", Machine: "settings.projectParts.badgeMachine", "Isolated VM": "settings.projectParts.badgeVm", "Cloud sandbox": "settings.projectParts.badgeSandbox" } as const;
/** A place's badge as the page says it; the badge itself is what the page knows it by. */
const badgeWord = (badge: Badge): string => t(BADGE[badge]);

/** Memory interests' modes, made once: never a new list for the select while a choice is on its way. */
const INTEREST_OPTIONS = () => INTEREST_MODES().map(([value, name]) => ({ value, name }));

/** What a refused choice goes back to: the select changed, and what stands now (read when the refusal comes). */
type Back = { el: HTMLSelectElement; now: () => string };

const settingsOf = (project: Row) => (project.settings as Row | undefined) ?? {};
const keptOf = (raw: unknown): Kept[] => ((raw as Row[] | undefined) ?? []).map((x) => ({ place: str(x.place), on: x.on !== false }));

// ------------------------------------------------------------ places

export function PlacesPart(props: { project: Row; /** On the project's settings page: its visible heading, "Places for {project}". */ title?: string }): JSX.Element {
  const m = useModel();
  const health = useHealth();
  const reach = useReaching();
  const id = () => str(props.project.id);
  const s = () => settingsOf(props.project);
  const targets = useTargets(() => ({ project: id() }));
  const covered = (row: Row) => reach.covers(row, reach.ofProject(id()));
  const machines = createMemo(() => m.places().filter((p) => str(p.kind) === "node" && covered(p)).map((p) => str(p.id)));
  // Machines run a project's tasks and its jobs alike: one order, kept as both lists.
  const order = createMemo(() => placesList(keptOf(s().task_places ?? s().thread_places), machines()));
  // Health's rows are the machines' (`nod_…`), never the places' (`plc_…`): a place is read by the machine it runs on.
  const healthOf = (node: string, name = "") => (node ? machineHealth(health(), { id: node, name }) : undefined);
  /** The machine a target runs on (`node:…`, `vm:…`): none for a sandbox provider's. */
  const targetHealth = (target: string) => healthOf(/^(?:node|vm):(.+)$/.exec(target)?.[1] ?? "");
  const target = () => str(props.project.target) || null;
  /** The hub's own machine: its place is Local, every other machine's is a Machine. */
  const localNode = () => str(m.workspace()?.local_node);
  const every = createMemo(() => allTargets(targets() ?? { groups: [] }));
  const isolated = createMemo(() => every().filter((t) => t.kind === "vm" || t.kind === "sandbox"));
  // A paired machine with no place of its own yet: shown all the same, chosen as a target.
  const unplaced = createMemo(() => unplacedNodes(every(), m.places().map((p) => str(p.node))));
  const lines = createMemo((): PlaceLine[] => [
    ...isolated().map((t) => ({ key: t.target, name: t.label, chain: offeredChain(every(), t.target), badge: (t.kind === "vm" ? "Isolated VM" : "Cloud sandbox") as Badge, on: target() === t.target, state: targetLineState(t.available, targetHealth(t.target)), ordered: false })),
    ...unplaced().map((t) => ({ key: t.target, name: t.label, badge: (t.target === `node:${localNode()}` ? "Local" : "Machine") as Badge, on: target() === t.target, state: targetLineState(t.available, targetHealth(t.target)), ordered: false })),
    ...order().map((x) => {
      const row = m.places().find((p) => str(p.id) === x.place);
      const badge: Badge = row && str(row.node) && str(row.node) === localNode() ? "Local" : "Machine";
      // The hub's own machine named by its container reads "Pill hub", as Places says it (#36979).
      return { key: x.place, name: machineLabel(str(row?.name), badge === "Local") || t("settings.projectParts.place"), badge, on: x.on, state: machineLineState(healthOf(str(row?.node), str(row?.name))), ordered: true };
    }),
  ]);
  const act = useAct(() => t("settingsInline.settings.notSaved"));
  const put = (next: Kept[]) => {
    void act.act("project.set_places", { project: id(), tasks: next, jobs: next });
  };
  const flip = (line: PlaceLine, on: boolean) => {
    if (!line.ordered) return void act.act("project.set_target", { project: id(), target: on ? line.key : null });
    put(order().map((x) => (x.place === line.key ? { ...x, on } : x)));
  };
  const at = (key: string) => order().findIndex((x) => x.place === key);
  // With every place off the hub runs the project's work anywhere, so the last one on stays on.
  const kept = (line: PlaceLine) => line.ordered && line.on && lastOn(order(), line.key);
  // A section of the page as the others are (Wave F): its name over a hairline and its rows flat on the ledger, no box.
  return (
    <section class="pjs2 ppl" aria-labelledby="pp-h">
      <h2 id="pp-h" class={props.title ? undefined : "sr"}>
        {props.title ?? t("settingsInline.places.places")}
      </h2>
      <Show
        when={lines().length > 0}
        fallback={
          <div class="pp-nil">
            <p class="q nil">{t("settings.projectParts.noPlacesYet")}</p>
            <Show when={props.title}>
              <Btn onClick={() => openSystem("Places", null, true)}>{t("settings.projectParts.openPlaces")}</Btn>
            </Show>
          </div>
        }
      >
        <ul class="ppu" aria-labelledby="pp-h">
          <For each={lines()} keyed={(l) => l.key}>
            {(l) => (
              <li class={l().on ? "ppr" : "ppr off"} data-a21="">
                {/* A21: the name takes a second line when it must (never cut); what it is and its state under it, the
                    fault colour on the state word only, while its place is on; the controls at the row's end. Providers tried in order: the
                    first with how many stand behind it, and which they are under its state, as the composer's list. */}
                <span class="ppn">
                  <Show when={l().chain} fallback={<b>{l().name}</b>}>
                    {(c) => (
                      <span class="ppch" title={c().full}>
                        <b>{c().primary}</b>
                        <FailoverBadge count={c().count} />
                      </span>
                    )}
                  </Show>
                  <span class="ppst">
                    <span class="ppb">{badgeWord(l().badge)}</span>
                    {factComma()}
                    <span class={l().state.bad && l().on ? "ppst bad" : undefined}>{l().state.word}</span>
                  </span>
                  <Show when={l().chain}>{(c) => <FailoverOrder class="ppst" failovers={c().failovers} />}</Show>
                </span>
                <span class="pmv">
                  <Show when={l().ordered && order().length > 1}>
                    <button type="button" class="ib" data-tip={t("settings.projectParts.sooner")} aria-label={t("settings.projectParts.trySooner", { name: l().name })} disabled={at(l().key) === 0} onClick={() => put(moved(order(), at(l().key), -1))}>
                      <Ic i="i-up" class="ic s" />
                    </button>
                    <button type="button" class="ib" data-tip={t("settings.projectParts.later")} aria-label={t("settings.projectParts.tryLater", { name: l().name })} disabled={at(l().key) === order().length - 1} onClick={() => put(moved(order(), at(l().key), 1))}>
                      <Ic i="i-up" class="ic s rv" />
                    </button>
                  </Show>
                  <Show when={kept(l())}>
                    <Help id={`pp-kept-${at(l().key)}`} label={l().name}>
                      {WORDS.onePlace}
                    </Help>
                  </Show>
                  <Toggle class="u-switch" checked={l().on} disabled={kept(l())} aria-label={t("settings.projectParts.for", { name: l().name, name2: str(props.project.name) })} onCheckedChange={(on: boolean) => flip(l(), on)}>
                    <i />
                  </Toggle>
                </span>
              </li>
            )}
          </For>
        </ul>
      </Show>
      <Why why={act.why()} />
    </section>
  );
}

// ------------------------------------------------------------ folders sent with the work (RF-2)

/**
 * The folders a project sends with its work (`settings.sent.folders`), a ledger row each: its path in the code face
 * (wrapping, never cut) and the machine it is bound to at the row's end ("Any machine", the machine's name, or
 * "Unavailable machine" in the fault colour once that machine is gone), each opening its sheet. "Add folder" opens the
 * same sheet empty. Saved whole with `project.set_sent`, the project's credentials and connections sent as held.
 */
export function ProjectFolders(props: { project: Row }): JSX.Element {
  const nodes = useRows("node", () => ({ kind: "node", order: [{ field: "name" }] }));
  const id = () => str(props.project.id);
  const folders = createMemo(() => projectFolders(props.project));
  const choices = createMemo(() => machineChoices(nodes()));
  // null: closed; -1: a new folder; else the folder at that place in the list.
  const [editing, setEditing] = createSignal<number | null>(null);
  /**
   * The list and the project's row as the sheet opened (P2-2): what is saved is built on them, and sent at that row's
   * revision, so a list changed elsewhere while the sheet is open is refused ("Changed elsewhere") rather than a folder
   * that moved in it replaced or taken out. Refused so, both are taken again as the change comes in (`again`), what is
   * typed kept, and Save can be pressed once more; a folder removed there meanwhile leaves nothing to edit, so its
   * sheet closes.
   */
  const [snap, setSnap] = createSignal<FolderSnap | null>(null);
  const [path, setPath] = createSignal("");
  const [node, setNode] = createSignal("");
  const [fault, setFault] = createSignal("");
  const { busy, act, why, setWhy, rejected } = useAct(() => t("settingsInline.settings.notSaved"), (r) => folderRefusal(r) || plainWords(r, t("settingsInline.settings.notSaved")));
  const at = () => snap()?.at ?? null;
  const held = () => {
    const s = snap();
    return s && s.at !== null ? (s.folders[s.at] ?? null) : null;
  };
  const start = (i: number) => {
    const s = folderSnap(props.project, folders(), i);
    const f = s.at === null ? null : s.folders[s.at];
    setSnap(s);
    setPath(f?.path ?? "");
    setNode(f ? (f.node ?? "") : firstMachine(choices()));
    setFault("");
    setWhy("");
    setEditing(i);
  };
  // Refused as changed elsewhere: the row's revision it was refused at, until the row moves past it.
  const [stale, setStale] = createSignal<number | null>(null);
  const close = () => (setEditing(null), setSnap(null), setStale(null));
  const revOf = (row: { rev?: unknown }) => Number(row.rev ?? 0) || 0;
  const again = () => {
    if (!snap()) return;
    const next = folderResnap(props.project, folders(), held());
    setStale(null);
    if (next) return void setSnap(next);
    close();
    toast({ text: t("settings.projectParts.folderRemovedElsewhere") });
  };
  createEffect(
    () => (stale() !== null && revOf(props.project) > stale()! ? revOf(props.project) : null),
    (moved) => void (moved !== null && again()),
  );
  // A bound machine no longer offered (removed, revoked) stays chosen until another is picked.
  const missing = () => {
    const n = held()?.node;
    return n && n === node() && !choices().some((c) => c.value === n) ? { value: n, name: FOLDER_WORDS.unavailable } : undefined;
  };
  const write = async (s: FolderSnap, next: SentFolder[]) => {
    const ok = await act("project.set_sent", { project: id(), sent: sentWire(s.row, next) }, { kind: "project", row: s.row as Row });
    if (!ok && rejected() === "expect") setStale(revOf(s.row));
    return ok;
  };
  const submit = async () => {
    const s = snap();
    if (busy() || !s) return;
    const f = folderFault(path(), node() || null, s.folders, s.at);
    if (f) return void setFault(f);
    const next: SentFolder = { path: path().trim(), node: node() || null };
    const was = held();
    if (was && was.path === next.path && (was.node ?? null) === next.node) return close();
    if (await write(s, foldersAfter(s.folders, s.at, next))) close();
  };
  const remove = async () => {
    const s = snap();
    if (busy() || !s || s.at === null) return;
    if (await write(s, foldersAfter(s.folders, s.at, null))) close();
  };
  return (
    <LSection find="Folders" name={t("settings.nodeSpotlight.folders")} id="pj-fo" class="pjfo" action={{ label: t("settings.nodeSpotlight.addFolder"), add: true, onPress: () => start(-1) }}>
      <Show when={hasFeature("folder_access_policy")}>
        <ProjectFolderAccess project={props.project} />
      </Show>
      <LRows label={t("settings.nodeSpotlight.folders")}>
        <Show when={folders().length} fallback={<LRow find="None" name={t("settingsInline.projectPage.none")} />}>
          <For each={folders()} keyed={(f) => `${f.path}\u0000${f.node ?? ""}`}>
            {(f, i) => {
              const m = () => folderWord(f(), nodes());
              return <LRow class="pjfo-r" name={<span class="pjfo-p">{f().path}</span>} value={m().word} fault={m().fault} label={`${f().path}${factComma()}${m().word}`} onOpen={() => start(i())} />;
            }}
          </For>
        </Show>
      </LRows>
      <Sheet
        open={editing() !== null}
        title={at() === null ? t("settings.nodeSpotlight.addFolder") : t("settings.projectParts.editFolder")}
        initialFocus=".u-input"
        class="pjfo-sh"
        onClose={close}
        foot={
          <>
            <Btn onClick={close}>{t("settingsInline.form.cancel")}</Btn>
            <Show when={at() !== null}>
              <Btn kind="danger" disabled={busy()} onClick={() => void remove()}>
                {t("settingsInline.settings.remove3")}
              </Btn>
            </Show>
            <Btn kind="pri" disabled={busy()} onClick={() => void submit()}>
              {at() === null ? t("settingsInline.form.add") : t("settingsInline.settings.save")}
            </Btn>
          </>
        }
      >
        <form
          class="pjfo-f"
          onSubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
        >
          <Field label={t("settings.attachPlugin.folder")} mono value={path()} placeholder={FOLDER_WORDS.placeholder} error={fault() || why()} onInput={(x) => (setPath(x), setFault(""), setWhy(""))} />
          <div class="u-field">
            <label for="pj-fo-m">{t("settingsInline.projectPage.machine")}</label>
            <Select id="pj-fo-m" value={node()} none={FOLDER_WORDS.anyMachine} options={choices()} missing={missing()} onChange={(v) => (setNode(v), setFault(""), setWhy(""))} />
          </div>
        </form>
      </Sheet>
    </LSection>
  );
}

// ------------------------------------------------------------ integrations

/**
 * The integrations a project's work may use (spec 2): each built-in connection the project can use and how ("Work,
 * read-only"), each opening its page; the Git accounts and custom connections whose reach covers it, each opening its
 * own page under its name; or one row "None" that leads to Integrations. Adding another for this project with an
 * agent is the section's action.
 */
export function ProjectIntegrations(props: { project: Row }): JSX.Element {
  const reach = useReaching();
  const id = () => str(props.project.id);
  const covered = (row: Row) => reach.covers(row, reach.ofProject(id()));
  const gits = useRows("git_account", () => ({ kind: "git_account", order: [{ field: "created_rev" }] }));
  const connections = useRows("connection", () => ({ kind: "connection", order: [{ field: "name" }] }));
  // Wave B: a connection this project's policy lets it use, and how.
  const catalog = useCatalog();
  const machines = useMachines();
  const ints = integrationRows();
  // A Git account moved to its forge's profile is shown once, as that forge's row; one moved onto a forge the catalog
  // lacks (an Other forge) has no such row, so it stays listed here.
  const mineGit = createMemo(() => gitLeft(gits(), ints.profiles(), catalog()).filter(covered));
  const mineCon = createMemo(() => connections().filter(covered));
  const mineInt = createMemo(() =>
    ints.connections().flatMap((k) => {
      const e = entryOf(catalog(), k.integration_id);
      if (!e) return [];
      const profiles = shownProfiles(e.id, profilesNow(e, k, ints.profiles().filter((p) => p.integration_id === k.integration_id), machines()));
      const policy = policyFor(ints.policies(), { kind: "project", project: id() }, k.integration_id);
      // Your Browser's and Dia's: a Dia on one of two Macs is told by its machine.
      const on = unifiedIds(shownAs(e.id)).length > 1 ? (p: ProfileRow) => machineName(machines(), profileMachine(k, p)) : undefined;
      const says = accessSays(policy, profiles, on);
      return says === t("settingsInline.catalog.noAccess") ? [] : [{ e, says, profiles, policy, on }];
    }),
  );
  // Dia is a browser of Your Browser: the two are one row here, what each may do said once.
  const shownInt = createMemo(() => {
    const out: Array<{ e: Entry; says: string; parts: ReturnType<typeof mineInt> }> = [];
    for (const x of mineInt()) {
      const id = shownAs(x.e.id);
      const was = out.find((o) => o.e.id === id);
      if (was) {
        was.parts.push(x);
        was.says = accessAcross(was.parts);
        continue;
      }
      out.push({ e: id === x.e.id ? x.e : (entryOf(catalog(), id) ?? x.e), says: x.says, parts: [x] });
    }
    return out;
  });
  const none = () => !mineInt().length && !mineGit().length && !mineCon().length;
  return (
    <LSection find="Integrations" name={t("settingsInline.projectParts.integrations")} id="ps-int" class="pji" action={{ label: t("settings.projectParts.addIntegrationAgent"), add: true, onPress: () => discussBrief(newIntegration({ id: id(), name: str(props.project.name) })) }}>
      <LRows>
        {/* Each integration's row: its access here. Which account a project uses belongs in its wiki and rules. */}
        <For each={shownInt()} keyed={(x) => x.e.id}>
          {(x) => (
            <LRow name={x().e.name} line={accessInRow(x().says).line} value={accessInRow(x().says).value} onOpen={() => openIntegrations(x().e.id)} detailKey={`int:${x().e.id}`} />
          )}
        </For>
        <For each={mineGit()} keyed={(g) => str(g.id)}>
          {(g) => {
            const s = () => gitState(g());
            return <LRow name={gitLabel(g())} line={s().fault ? s().status : withReason("Git", s().status)} value={s().word} fault={s().fault} onOpen={() => openSystem("Integrations", `git:${str(g().id)}`, true, gitLabel(g()))} />;
          }}
        </For>
        <For each={mineCon()} keyed={(c) => str(c.id)}>
          {(c) => {
            const l = () => connHealth(c());
            return <LRow name={str(c().name)} line={connMeta(c())} value={l().word} fault={l().bad} onOpen={() => openSystem("Integrations", `con:${str(c().id)}`, true, str(c().name))} />;
          }}
        </For>
        <Show when={none()} fallback={<LRow find="All integrations" name={t("settings.projectParts.allIntegrations")} onOpen={() => openIntegrations()} />}>
          <LRow find="None" name={t("settingsInline.projectPage.none")} line={t("settings.projectParts.giveProjectProfileIntegrationsPage")} onOpen={() => openIntegrations()} />
        </Show>
      </LRows>
    </LSection>
  );
}

// ------------------------------------------------------------ pause, stop, archive

type Life = "pause" | "stop" | "archive";

/** What each does, said in its confirmation before it is done. */
export const LIFE: Record<Life, { title: (name: string) => string; lead: string; ok: string; strong: boolean; typed: boolean }> = {
  pause: { title: (n) => t("settingsInline.projectPage.pause", { n }), get lead() { return t("settingsInline.projectPage.runningTurnsFinishCleanlyNothing"); }, get ok() { return t("settings.projectParts.pauseProject"); }, strong: false, typed: false },
  stop: { title: (n) => t("settingsInline.projectPage.stop", { n }), get lead() { return t("settingsInline.projectPage.interruptsActiveThreadsImmediatelyParks"); }, get ok() { return t("settings.projectParts.stopProject"); }, strong: true, typed: false },
  archive: { title: (n) => t("settingsInline.projectPage.archive", { n }), get lead() { return t("settingsInline.projectPage.archivesProjectHidesActiveSidebar"); }, get ok() { return t("settings.projectParts.archiveProject"); }, strong: true, typed: false },
};

export function LifeActions(props: { project: Row; can: (setting: string) => boolean }): JSX.Element {
  const id = () => str(props.project.id);
  const pname = () => str(props.project.name);
  const paused = () => props.project.state === "paused";
  const stopped = () => props.project.state === "stopped";
  const [asking, setAsking] = createSignal<Life | null>(null);
  const [reason, setReason] = createSignal("");
  const { why, busy, act, setWhy } = useAct(() => t("settings.projectParts.notDone"));
  const life = createMemo(() => (asking() ? LIFE[asking()!] : null));
  const open = (l: Life) => {
    setWhy("");
    setReason("");
    setAsking(l);
  };
  const run = async () => {
    const l = asking();
    if (!l) return;
    const ok = await act(`project.${l}`, l === "archive" ? { project: id() } : { project: id(), reason: reason().trim() });
    if (ok) setAsking(null);
  };
  return (
    <>
      <div class="acts ft">
        <Show when={props.can("Pause")}>
          <Show
            when={paused()}
            fallback={
              <button type="button" class="btn" disabled={stopped()} onClick={() => void act("project.pause", { project: id(), reason: "" })}>
                {t("settingsInline.projectPage.pause2")}
              </button>
            }
          >
            <button type="button" class="btn" onClick={() => void act("project.resume", { project: id() })}>
              {t("settings.updates.resume")}
            </button>
          </Show>
        </Show>
        <Show when={props.can("Stop")}>
          <Show
            when={stopped()}
            fallback={
              <button type="button" class="btn" onClick={() => open("stop")}>
                {t("settingsInline.projectPage.stop2")}
              </button>
            }
          >
            <button type="button" class="btn" onClick={() => void act("project.start", { project: id() })}>
              {t("settings.projectParts.start")}
            </button>
          </Show>
        </Show>
        <Show when={props.can("Archive")}>
          <button type="button" class="btn" onClick={() => open("archive")}>
            {t("settingsInline.projectPage.archive2")}
          </button>
        </Show>
      </div>
      <Show when={!asking()}>
        <Why why={why()} />
      </Show>
      <Confirm
        open={!!asking()}
        title={life()?.title(pname()) ?? ""}
        lead={life()?.lead ?? ""}
        ok={life()?.ok ?? ""}
        strong={life()?.strong}
        type={life()?.typed ? pname() : undefined}
        busy={busy()}
        why={why()}
        onCancel={() => setAsking(null)}
        onOk={() => void run()}
      >
        {/* What stops with it, read before it is confirmed. */}
        <Show when={asking()} keyed>
          {(l) => <StopsList action={l} target={{ kind: "project", project: id() }} />}
        </Show>
      </Confirm>
    </>
  );
}

// ------------------------------------------------------------ the project's page (Settings 13)

/**
 * A change sent from a row: refused, the record keeps what it had, a toast says "Not saved", and a select that was
 * changed (`el`) is put back to what stands now (`now()`), never to a value read before it was sent, which would undo
 * a later choice still on its way. The answer comes a moment before the copy drops the refused command's drawing (the
 * worker flushes it a microtask later), so `now()` may still read the refused value; `Select`'s effect then sets the
 * select to the saved value once `props.value` moves to it. Either way it ends on what stands.
 */
function save(command: string, args: Record<string, unknown>, back?: Back): Promise<boolean> {
  return saved(send(command, args), back);
}

/** `save`, for a command sent already. */
function saved(sent: ReturnType<typeof send>, back?: Back): Promise<boolean> {
  const refused = () => {
    toast({ text: t("settingsInline.settings.notSaved"), tone: "fault" });
    if (back) back.el.value = back.now();
    return false;
  };
  return sent.answer.then((a) => (a.ok ? true : refused())).catch(refused);
}

/**
 * One row of the ledger (A21): its name, with the help mark at the name's end, and a second line, which wrap and are
 * never cut; its one control at the row's end. `label` is the row's name for a screen reader where the same words
 * stand in another section ("Disable when inactive, Hive check-in"); its help mark and its control are named by it.
 */
function Line(props: { name: string; /** What Settings' search finds it by, where its name is translated. */ find?: string; id: string; label?: string; help?: string; second?: JSX.Element; children?: JSX.Element }): JSX.Element {
  return (
    <div class="pjr" data-a21="" data-find={findOf(props)}>
      <span class="pjr-t">
        <span class="pjr-n">
          <span id={props.id}>{props.name}</span>
          <Show when={props.help}>
            <Help id={`${props.id}-h`} label={props.label ?? props.name}>
              {props.help}
            </Help>
          </Show>
        </span>
        <Show when={props.second}>
          <span class="pjr-s">{props.second}</span>
        </Show>
      </span>
      <Show when={props.children}>
        <span class="pjr-e">{props.children}</span>
      </Show>
    </div>
  );
}

/** The kit's switch at a row's end, applied at once. */
function Switched(props: { label: string; checked: boolean; disabled?: boolean; onChange: (on: boolean) => void }): JSX.Element {
  return (
    <Toggle class="u-switch" checked={props.checked} disabled={props.disabled} aria-label={props.label} onCheckedChange={(on: boolean) => props.onChange(on)}>
      <i />
    </Toggle>
  );
}

/** A choice at a row's end, applied at once; refused, it is put back. */
function Choice(props: { label: string; value: string; options: readonly { value: string; name: string }[]; onPick: (v: string, back: Back) => void }): JSX.Element {
  return <Select aria-label={props.label} value={props.value} options={props.options} onChange={(v, el) => v !== props.value && props.onPick(v, { el, now: () => props.value })} />;
}

/**
 * One field of a row, drawn as it was last sent until the device's copy has caught up with it (`useSent`), and put back
 * with "Not saved" when refused: what to draw, and what sets it. A change is weighed against the last one sent, never
 * against a row still on its way, so one changed and at once changed back is sent both times.
 */
function useField<V extends string | number | boolean>(kept: () => V, rev: () => number, command: string, args: (value: V) => Record<string, unknown>): [() => V, (value: V) => void] {
  const held = useSent<V>(kept, rev);
  const set = (value: V) => {
    if (value === held.latest()) return;
    const done = held.put(value);
    const sent = send(command, args(value));
    void saved(sent).then(async (ok) => done(ok ? Number(((await sent.answer) as { rev?: unknown }).rev ?? 0) || 0 : null));
  };
  return [held.value, set];
}

/** A row whose control is a choice of numbers: its presets, and a saved number they lack in its place. */
function PresetRow(props: { name: string; find?: string; id: string; presets: Presets; value: number; onPick: (n: number) => void }): JSX.Element {
  const value = createMemo(() => props.value);
  const options = createMemo(() => presetOptions(props.presets, value()));
  return (
    <Line find={props.find} name={props.name} id={props.id}>
      <Select aria-label={props.name} value={String(value())} options={options()} onChange={(v) => props.onPick(Number(v))} />
    </Line>
  );
}

/** Hive check-in's Advanced part (`project.set_check_in_policy`, each row the one field it sets). */
function CheckInAdvanced(props: { project: Row }): JSX.Element {
  const policy = createMemo(() => checkInPolicyOf(props.project.check_in_policy));
  const field = <V extends string | number | boolean>(kept: () => V, name: string) =>
    useField<V>(kept, () => Number(props.project.rev ?? 0) || 0, "project.set_check_in_policy", (v) => ({ project: str(props.project.id), [name]: v }));
  const [micro, setMicro] = field(() => policy().micro, "micro_check_ins");
  const [coalesce, setCoalesce] = field(() => policy().coalesce, "event_coalesce_secs");
  const [route, setRoute] = field(() => policy().route, "route_item_events_to_owner");
  const [backoff, setBackoff] = field(() => policy().backoff, "empty_micro_backoff_mins");
  const [stale, setStale] = field<string>(() => policy().stale, "stale_work_idle_wakes");
  return (
    <AdvancedRow id={CHECK_IN_ADVANCED} of={t("settings.projectParts.hiveCheck")}>
      <Line find="Check in on events" name={t("settings.projectParts.checkEvents")} id="pj-hcm" help={WORDS.events}>
        <Switched label={t("settings.projectParts.checkEvents")} checked={micro()} onChange={setMicro} />
      </Line>
      <Show when={micro()}>
        <PresetRow find="Batch events for" name={t("settings.projectParts.batchEvents")} id="pj-hcc" presets={COALESCE} value={coalesce()} onPick={setCoalesce} />
        <Line find="Reuse the task's Hive thread" name={t("settings.projectParts.reuseTasksHiveThread")} id="pj-hcr">
          <Switched label={t("settings.projectParts.reuseTasksHiveThread")} checked={route()} onChange={setRoute} />
        </Line>
        <PresetRow find="Pause after empty check-ins" name={t("settings.projectParts.pauseAfterEmptyCheckIns")} id="pj-hcb" presets={EMPTY_BACKOFF} value={backoff()} onPick={setBackoff} />
      </Show>
      <Line find="Wake idle threads for" name={t("settings.projectParts.wakeIdleThreads")} id="pj-hcs">
        <Select aria-label={t("settings.projectParts.wakeIdleThreads")} value={stale()} options={STALE_WAKES} onChange={setStale} />
      </Line>
    </AdvancedRow>
  );
}

/**
 * Wiki review's Advanced part (`wiki.review_schedule_set`, each row the one field it sets). Outdated pages are refreshed
 * early only between scheduled reviews: with "How often" Off there are none, and no row.
 */
function ReviewAdvanced(props: { project: string; schedule: Row | null | undefined; cadence: string }): JSX.Element {
  const tuning = createMemo(() => reviewTuningOf(props.schedule));
  const field = <V extends string | number | boolean>(kept: () => V, name: string) =>
    useField<V>(kept, () => Number(props.schedule?.rev ?? 0) || 0, "wiki.review_schedule_set", (v) => ({ project: props.project, [name]: v }));
  const [debounce, setDebounce] = field(() => tuning().debounce, "incremental_debounce_mins");
  const [warm, setWarm] = field(() => tuning().warm, "warm_compact");
  const [over, setOver] = field(() => tuning().warmOver, "warm_compact_over");
  const [rotate, setRotate] = field(() => tuning().rotate, "max_context_tokens");
  return (
    <AdvancedRow id={REVIEW_ADVANCED} of={t("settings.projectParts.wikiReview")}>
      <Show when={props.cadence !== "off"}>
        <PresetRow find="Refresh outdated pages" name={t("settings.projectParts.refreshOutdatedPages")} id="pj-wrd" presets={DEBOUNCE} value={debounce()} onPick={setDebounce} />
      </Show>
      <Line find="Compact after review" name={t("settings.projectParts.compactAfterReview")} id="pj-wrw">
        <Switched label={t("settings.projectParts.compactAfterReview")} checked={warm()} onChange={setWarm} />
      </Line>
      <Show when={warm()}>
        <PresetRow find="Compact when over" name={t("settings.projectParts.compactWhenOver")} id="pj-wrt" presets={WARM_OVER} value={over()} onPick={setOver} />
      </Show>
      <PresetRow find="Fresh discussion over" name={t("settings.projectParts.freshDiscussionOver")} id="pj-wrr" presets={ROTATE_REVIEW} value={rotate()} onPick={setRotate} />
    </AdvancedRow>
  );
}

/** A section of the page: its name over a hairline, at most one sentence under it, then its rows. */
function Part(props: { id: string; title: string; note?: string; children: JSX.Element }): JSX.Element {
  return (
    <section class="pjs2" aria-labelledby={props.id}>
      <h2 id={props.id}>{props.title}</h2>
      <Show when={props.note}>
        <p class="pjnote">{props.note}</p>
      </Show>
      {props.children}
    </section>
  );
}

/** A row that opens a sheet: one button, its value and a chevron at its end. */
function SheetRow(props: { name: string; value: string; onOpen: () => void }): JSX.Element {
  return (
    <button type="button" class="pjr pjb" data-a21="" aria-haspopup="dialog" aria-label={`${props.name}${factComma()}${props.value}`} onClick={() => props.onOpen()}>
      <span class="pjr-t">
        <span class="pjr-n">{props.name}</span>
      </span>
      <span class="pjr-e">
        <span class="pjv">{props.value}</span>
        <Ic i="i-chev" class="u-ic" />
      </span>
    </button>
  );
}

/** The project's name: a text, said in its row, changed in a sheet with the one field and "Save". */
function NameRow(props: { project: Row }): JSX.Element {
  const [open, setOpen] = createSignal(false);
  const [v, setV] = createSignal("");
  const [fault, setFault] = createSignal("");
  const { busy, act, why, setWhy } = useAct(() => t("settingsInline.settings.notSaved"));
  const name = () => str(props.project.name);
  const start = () => (setV(name()), setFault(""), setWhy(""), setOpen(true));
  const submit = async () => {
    const f = nameFault(v());
    if (f) return void setFault(f);
    if (v().trim() === name()) return void setOpen(false);
    if (await act("project.rename", { project: str(props.project.id), name: v().trim() })) setOpen(false);
  };
  return (
    <>
      <SheetRow name={t("settingsInline.devices.name")} value={name() || t("settingsInline.form.notSet")} onOpen={start} />
      <Sheet
        open={open()}
        title={t("settingsInline.devices.name")}
        initialFocus=".u-input"
        onClose={() => setOpen(false)}
        foot={
          <>
            <Btn onClick={() => setOpen(false)}>{t("settingsInline.form.cancel")}</Btn>
            <Btn kind="pri" disabled={busy()} onClick={() => void submit()}>
              {t("settingsInline.settings.save")}
            </Btn>
          </>
        }
      >
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
        >
          <Field label={t("settingsInline.devices.name")} value={v()} error={fault() || why()} onInput={(x) => (setV(x), setFault(""), setWhy(""))} />
        </form>
      </Sheet>
    </>
  );
}

/**
 * What the project is for (HM-10): one line the workspace's other projects are told of it, so they know when to work
 * with it. Said under its row's name (wrapping, never cut) or "Not set" at its end; changed in a sheet with the one
 * field and "Save", where Enter saves and a line break typed or pasted is a space. Saved empty, it is cleared. One
 * button for both, so the focus comes back to it when the sheet closes, set or not. Saved as it was opened, nothing is
 * sent: a description changed meanwhile (by the project's Hive) is never put back.
 */
function DescriptionRow(props: { project: Row }): JSX.Element {
  const [open, setOpen] = createSignal(false);
  const [v, setV] = createSignal("");
  const [fault, setFault] = createSignal("");
  const { busy, act, why, setWhy } = useAct(() => t("settingsInline.settings.notSaved"));
  const said = () => str(props.project.description);
  /** What it said when the sheet opened. */
  const [opened, setOpened] = createSignal("");
  const start = () => (setOpened(said()), setV(said()), setFault(""), setWhy(""), setOpen(true));
  const submit = async () => {
    if (busy()) return;
    const f = descriptionFault(v());
    if (f) return void setFault(f);
    const next = descriptionSent(v());
    if (next === opened()) return void setOpen(false);
    if (await act("project.set_description", next ? { project: str(props.project.id), description: next } : { project: str(props.project.id) })) setOpen(false);
  };
  return (
    <>
      <button type="button" class={{ pjr: true, pjb: true, pjdesc: !!said() }} data-a21="" aria-haspopup="dialog" aria-label={t("settings.projectParts.description", { said: said() || t("settingsInline.form.notSet") })} onClick={start}>
        <span class="pjr-t">
          <span class="pjr-n">{t("settings.skills.description")}</span>
          <Show when={said()}>
            <span class="pjr-s">{said()}</span>
          </Show>
        </span>
        <span class="pjr-e">
          <Show when={!said()}>
            <span class="pjv">{t("settingsInline.form.notSet")}</span>
          </Show>
          <Ic i="i-chev" class="u-ic" />
        </span>
      </button>
      <Sheet
        open={open()}
        title={t("settings.skills.description")}
        initialFocus=".u-input"
        onClose={() => setOpen(false)}
        foot={
          <>
            <Btn onClick={() => setOpen(false)}>{t("settingsInline.form.cancel")}</Btn>
            <Btn kind="pri" disabled={busy()} onClick={() => void submit()}>
              {t("settingsInline.settings.save")}
            </Btn>
          </>
        }
      >
        <form
          class="pjdesc-f"
          onSubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
          // One line: Enter saves, as the name's field does, never a line break.
          onKeyDown={(e) => {
            if (e.key !== "Enter" || e.shiftKey || composing(e) || (e.target as Element | null)?.tagName !== "TEXTAREA") return;
            e.preventDefault();
            void submit();
          }}
        >
          <Field
            label={t("settings.skills.description")}
            multiline
            value={v()}
            placeholder={DESCRIPTION.placeholder}
            hint={DESCRIPTION.hint}
            error={fault() || why()}
            onInput={(x) => (setV(oneLine(x)), setFault(""), setWhy(""))}
          />
        </form>
      </Sheet>
    </>
  );
}

/** The project's memory interests, saved as they are chosen; "Interested in" or "Not interested in" is ticked in a sheet. */
function Interests(props: { project: Row }): JSX.Element {
  const m = useModel();
  const id = () => str(props.project.id);
  const memory = () => (((props.project.settings as Row | undefined)?.memory as Row | undefined) ?? {}) as Row;
  const others = createMemo(() => m.projects().filter((p) => str(p.id) !== id() && str(p.state) !== "archived"));
  const saved = () => ((memory().interests as Row | undefined) ?? {}) as Row;
  // A memo: a change elsewhere in the project's row hands the select no new value to draw over a pick on its way.
  const mode = createMemo(() => str(saved().mode) || "all");
  const projects = () => ((saved().projects as unknown[] | undefined) ?? []).map(str).filter((p) => others().some((o) => str(o.id) === p));
  const projectless = () => saved().projectless === true;
  const [open, setOpen] = createSignal(false);
  const [ticked, setTicked] = createSignal<string[]>([]);
  const [home, setHome] = createSignal(false);
  const listName = () => (mode() === "only" ? t("settings.projectParts.interested") : t("settings.projectParts.notInterested"));
  // "Only selected" names the project first; it is always looked in, so it is not counted as a choice.
  const said = () => pickedWords(projects().map((p) => str(others().find((o) => str(o.id) === p)?.name)), projectless());
  const set = (interests: Row, back?: Back) => save("project.set_memory_filters", { project: id(), interests }, back);
  // Another mode starts with nothing ticked: what was picked for one means the opposite in the other.
  const pickMode = (v: string, back: Back) => void set(v === "all" ? { mode: "all" } : { mode: v, projects: [], projectless: false }, back);
  const start = () => (setTicked(projects()), setHome(projectless()), setOpen(true));
  // Only what the sheet still lists: a project archived while it was open (or before this device heard) leaves with it.
  const done = async () => {
    const listed = ticked().filter((p) => others().some((o) => str(o.id) === p));
    if (await set({ mode: mode(), projects: listed, projectless: home() })) setOpen(false);
  };
  const tick = (p: string, on: boolean) => setTicked((t) => (on ? [...t.filter((x) => x !== p), p] : t.filter((x) => x !== p)));
  return (
    <>
      <Line find="Memory interests" name={t("settings.projectParts.memoryInterests")} id="pj-mi" help={WORDS.interests}>
        <Choice label={t("settings.projectParts.memoryInterests")} value={mode()} options={INTEREST_OPTIONS()} onPick={pickMode} />
      </Line>
      <Show when={mode() !== "all"}>
        <SheetRow name={listName()} value={said()} onOpen={start} />
      </Show>
      <Sheet
        open={open()}
        title={listName()}
        onClose={() => setOpen(false)}
        foot={
          <>
            <Btn onClick={() => setOpen(false)}>{t("settingsInline.form.cancel")}</Btn>
            <Btn kind="pri" onClick={() => void done()}>
              {t("settingsInline.form.done")}
            </Btn>
          </>
        }
      >
        <ul class="pjpick" aria-label={listName()}>
          <Show when={mode() === "only"}>
            <li>
              <label>
                <input type="checkbox" checked disabled />
                <span>{str(props.project.name)}</span>
              </label>
            </li>
          </Show>
          <For each={others()}>
            {(p) => (
              <li>
                <label>
                  <input type="checkbox" checked={ticked().includes(str(p.id))} onChange={(e) => tick(str(p.id), e.currentTarget.checked)} />
                  <span>{str(p.name)}</span>
                </label>
              </li>
            )}
          </For>
          <li>
            <label>
              <input type="checkbox" checked={home()} onChange={(e) => setHome(e.currentTarget.checked)} />
              <span>{t("settingsInline.projectPage.personalHome")}</span>
            </label>
          </li>
        </ul>
      </Sheet>
    </>
  );
}

/**
 * Pause or Resume, Stop or Start, and Archive, the page's last things: the kit's buttons, Archive in the danger style.
 * Each of the three asks first in the kit's confirm and lists what stops (`StopsList`); Resume and Start act at once.
 * Neither Pause nor Resume while it is stopped. An archive says "{name} archived" and calls `onArchived`, so the place
 * can leave the page.
 */
function PageLife(props: { project: Row; can: (setting: string) => boolean; onArchived?: () => void }): JSX.Element {
  const id = () => str(props.project.id);
  const pname = () => str(props.project.name);
  const paused = () => props.project.state === "paused";
  const stopped = () => props.project.state === "stopped";
  const [asking, setAsking] = createSignal<Life | null>(null);
  const { why, busy, act, setWhy } = useAct(() => t("settings.projectParts.notDone"));
  const life = () => (asking() ? LIFE_PAGE[asking()!] : null);
  const open = (l: Life) => (setWhy(""), setAsking(l));
  const run = async () => {
    const l = asking();
    if (!l) return;
    const ok = await act(`project.${l}`, l === "archive" ? { project: id() } : { project: id(), reason: "" });
    if (!ok) return;
    setAsking(null);
    if (l === "archive") {
      toast(archivedToast(pname()));
      props.onArchived?.();
    }
  };
  return (
    <>
      <div class="pjacts">
        <Show when={props.can("Pause") && !stopped()}>
          <Show when={paused()} fallback={<Btn onClick={() => open("pause")}>{t("settingsInline.projectPage.pause2")}</Btn>}>
            <Btn onClick={() => void act("project.resume", { project: id() })}>{t("settings.updates.resume")}</Btn>
          </Show>
        </Show>
        <Show when={props.can("Stop")}>
          <Show when={stopped()} fallback={<Btn onClick={() => open("stop")}>{t("settingsInline.projectPage.stop2")}</Btn>}>
            <Btn onClick={() => void act("project.start", { project: id() })}>{t("settings.projectParts.start")}</Btn>
          </Show>
        </Show>
        <Show when={props.can("Archive")}>
          <Btn kind="danger" onClick={() => open("archive")}>
            {t("settingsInline.projectPage.archive2")}
          </Btn>
        </Show>
      </div>
      <Show when={!asking()}>
        <Why why={why()} />
      </Show>
      <KitConfirm
        open={!!asking()}
        title={life()?.title(pname()) ?? ""}
        lead={life()?.lead ?? ""}
        ok={life()?.ok ?? ""}
        danger={life()?.danger}
        busy={busy()}
        why={why()}
        onCancel={() => setAsking(null)}
        onOk={() => void run()}
      >
        {/* What stops with it, read before it is confirmed. */}
        <Show when={asking()} keyed>
          {(l) => <StopsList action={l} target={{ kind: "project", project: id() }} />}
        </Show>
      </KitConfirm>
    </>
  );
}

/**
 * A project's settings, one page (UNIFIED_SPEC 7.12, Projects; Settings 13): the two shipped tabs as one ledger.
 * "Project" (Name, Icon, State), "Agents" ("Stuck if silent for", "Can notify you"), "Hive check-in" and "Wiki review"
 * (each "How often" and "Disable when inactive", R16), "Memory", "Integrations", "Places for {project}", then Pause or
 * Resume, Stop or Start, and Archive, each asking first with what stops. Every row ends in its control and a help mark
 * stands at its name's end (A21). A row the record's list (`settings`) does not name is left out, and a row whose
 * command the hub does not take yet is left out too (`takes`, section 8.3): "Disable when inactive" where the hub's
 * commands take `skip_when_inactive` (G35), "Can notify you" where the record lists "Notices" (G38). Mounted at
 * `#/settings/projects/<project>` by the place (Settings 1), its bar's trail leading to the list of areas on the
 * phone (on the desktop that stands beside it); `onArchived` is called once it is archived.
 */
export function ProjectPage(props: { project: Row; settings: Row[]; onArchived?: () => void }): JSX.Element {
  const m = useModel();
  const id = () => str(props.project.id);
  const pname = () => str(props.project.name);
  const s = () => (props.project.settings as Row | undefined) ?? {};
  // The project's notification policy (`settings.notifications`), both on when none is kept; an older record's
  // `notices` switch read the same way.
  const notify = () => (s().notifications as Row | undefined) ?? {};
  const canNotify = () => projectCanNotify(props.project);
  const has = (name: string) => props.settings.some((x) => str(x.name) === name);
  // Kept as `stuck_if_silent` (rows kept before read `quiet_after` the same way); none set reads as the hub's 30.
  // Each a memo of its number, and its choices a memo of that: a change elsewhere in the project's row hands the selects
  // neither a new value nor a new list, so nothing draws them again over a pick on its way.
  const quiet = createMemo(() => Number(s().stuck_if_silent ?? s().quiet_after ?? 30));
  const quietOptions = createMemo(() => withSaved(QUIET, quiet()).map((n) => ({ value: String(n), name: mins(n) })));
  // None set reads as the hub's 10 minutes; 0 is off.
  const checkIn = createMemo(() => Number(s().hive_heartbeat_mins ?? 10));
  const checkInOptions = createMemo(() => withSaved(CHECK_INS, checkIn()).map((n) => ({ value: String(n), name: checkInName(n) })));
  const schedule = useRow("wiki_review_schedule", () => id());
  const cadence = () => cadenceOf(schedule()?.cadence);
  // R16 (G35): only where the hub's command takes the field; a hub without it would reset the check-in to 10 minutes.
  const checkInSkips = () => takes(props.settings, "project.set_hive_heartbeat", "skip_when_inactive");
  const reviewSkips = () => takes(props.settings, "wiki.review_schedule_set", "skip_when_inactive");
  // HM-10: a hub that keeps what a project is for takes it in `project.create` (the "Create" setting's schema); the
  // one that does not has no `project.set_description` to send.
  const describes = () => takes(props.settings, "project.create", "description");
  const memoryOn = () => ((s().memory as Row | undefined)?.on ?? true) !== false;
  const all = useRows("ask", () => ({ kind: "ask", where: { state: "open" } }));
  // A switch of this project's memory waiting for an answer: asked here, answered here.
  const asked = createMemo(() => {
    for (const a of [...m.asks(), ...all()]) {
      const part = ((a.parts as Row[] | undefined) ?? []).find((p) => !p.answer && (p.spec as Row | undefined)?.kind === "change" && ((p.spec as Row).of as Row | undefined)?.kind === "memory" && ((p.spec as Row).of as Row).project === id());
      if (part) return { ask: a, part };
    }
    return null;
  });
  const askWords = () => memoryAsk(pname(), memoryOn());
  // PC-3: public pill.link shares without asking each time (`card.set_public_links`): drawn at once, put back when refused.
  const [publicSent, setPublicSent] = createSignal<boolean | null>(null, { ownedWrite: true });
  const publicKept = () => s().allow_public_pill_links === true;
  createEffect(publicKept, () => {
    setPublicSent(null);
  });
  const publicLinks = () => publicSent() ?? publicKept();
  const setPublic = (on: boolean) => {
    setPublicSent(on);
    void save("card.set_public_links", { project: id(), allow: on }).then((ok) => !ok && setPublicSent(null));
  };
  const answer = (yes: boolean) => {
    const a = asked();
    if (!a) return;
    const ask = str(a.ask.id);
    void saved(answering([ask], send("ask.answer", { ask, part: str(a.part.id), value: { kind: yes ? "yes" : "no" } })));
  };
  // The page's name takes the focus once it is drawn (section 7.12, The place).
  let title: HTMLHeadingElement | undefined;
  // Once a project, not at each of its row's updates (an effect's apply runs on every run of its source).
  const pid = createMemo(id);
  // The next frame it is asked for on, where the name cannot take it yet: one at a time, and none once the page is gone.
  let asking = 0;
  const onFrame = (fn: () => void) => (cancelAnimationFrame(asking), (asking = requestAnimationFrame(fn)));
  onCleanup(() => asking && cancelAnimationFrame(asking));
  createEffect(pid, (shown) =>
    queueMicrotask(() => {
      if (!title?.isConnected) return;
      const on = document.activeElement;
      // Never from an overlay open over it (⌘K, the browser's Back drawing the page under it): `keepAsking` waits for that one to close.
      if (!overlayOpen()) title.focus({ preventScroll: true });
      keepAsking(() => title, on, () => pid() === shown, onFrame);
    }),
  );
  return (
    <Page title={pname()} layout="reading" trail={<ScreenTrail />} titleRef={(el) => (title = el)} class="pjp">
      <div class="pjc">
        <Part id="pj-p" title={t("settings.sandboxes.project2")}>
          <Show when={has("Name")}>
            <NameRow project={props.project} />
          </Show>
          {/* HM-10: only where the hub keeps a project's description (its `project.create` takes one). */}
          <Show when={describes()}>
            <DescriptionRow project={props.project} />
          </Show>
          <Show when={has("Icon")}>
            <Line find="Icon" name={t("settings.projectParts.icon")} id="pj-i">
              <IconPicker project={props.project} />
            </Line>
          </Show>
          <Line find="State" name={t("settings.updates.state")} id="pj-st">
            <span class="pjv">{stateWord(props.project.state)}</span>
          </Line>
        </Part>
        <Show when={has("Stuck if silent for")}>
          <Part id="pj-a" title={t("settings.settings.agents")}>
            <Line find="Stuck if silent for" name={t("settings.projectParts.stuckIfSilent")} id="pj-q" help={WORDS.stuck}>
              <Choice
                label={t("settings.projectParts.stuckIfSilent")}
                value={String(quiet())}
                options={quietOptions()}
                onPick={(v, back) => void save("project.set_stuck_if_silent", { project: id(), minutes: Number(v) }, back)}
              />
            </Line>
          </Part>
        </Show>
        {/* Mobile M5: whether the project may notify the member at all, and whether its agents may ping him; drawn at
            once (the copy predicts `project.set_notifications`), put back with "Not saved" when refused. */}
        <Part id="pj-n" title={t("settings.updates.notifications")}>
          <Line find="Can notify you" name={t("settings.projectParts.canNotify")} id="pj-nc" second={WORDS.canNotify}>
            <Switched label={t("settings.projectParts.canNotify")} checked={canNotify()} onChange={(on) => void save("project.set_notifications", { project: id(), can_notify: on })} />
          </Line>
          <Show when={canNotify()}>
            <Line find="Allow agent pings" name={t("settings.projectParts.allowAgentPings")} id="pj-np" second={WORDS.agentPings}>
              <Switched label={t("settings.projectParts.allowAgentPings")} checked={notify().agent_pings_enabled !== false} onChange={(on) => void save("project.set_notifications", { project: id(), agent_pings_enabled: on })} />
            </Line>
          </Show>
          <button type="button" class="pjr pjgo" data-a21="" data-detail-key={`notify-project:${id()}`} onClick={() => go(settingsAt("notifications", "projects", id()))}>
            <span class="pjr-t">
              <span class="pjr-n">{t("settings.projectParts.notificationOverrides")}</span>
            </span>
            <span class="pjr-e">
              <Ic i="i-chev" class="u-ic" />
            </span>
          </button>
        </Part>
        {/* PC-3: blanket approval for public pill.link card shares and the project's open links, only on a hub with
            cards on (its welcome says so; the setting itself has no tab, so the client's settings list never names
            it). */}
        <Show when={cardsOnHub()}>
          <Part id="pj-sh" title={t("settings.projectParts.sharing")}>
            <Line name={PUBLIC_LINKS_NAME()} id="pj-shp" second={PUBLIC_LINKS_HINT()}>
              <Switched label={PUBLIC_LINKS_NAME()} checked={publicLinks()} onChange={setPublic} />
            </Line>
            <ActiveLinks scope={{ project: id() }} class="pj-shl" />
          </Part>
        </Show>
        <Show when={has("Hive check-in")}>
          <Part id="pj-hc" title={t("settings.projectParts.hiveCheck")} note={WORDS.checkIn}>
            <Line find="How often" name={t("settings.projectParts.howOften")} id="pj-hco" label={t("settings.projectParts.howOftenHiveCheck")}>
              <Choice
                label={t("settings.projectParts.howOftenHiveCheck")}
                value={String(checkIn())}
                options={checkInOptions()}
                onPick={(v, back) => void save("project.set_hive_heartbeat", { project: id(), minutes: Number(v) }, back)}
              />
            </Line>
            {/* R16: on by default; left out while the schedule is Off, which keeps the choice. */}
            <Show when={checkInSkips() && checkIn() !== 0}>
              <Line find="Disable when inactive" name={t("settings.projectParts.disableWhenInactive")} id="pj-hci" label={t("settings.projectParts.disableWhenInactiveHiveCheck")} help={WORDS.checkInSkip}>
                <Switched
                  label={t("settings.projectParts.disableWhenInactiveHiveCheck")}
                  checked={onUnlessOff(s().hive_check_in_skip_when_inactive)}
                  onChange={(on) => void save("project.set_hive_heartbeat", { project: id(), skip_when_inactive: on })}
                />
              </Line>
            </Show>
            <Show when={hasFeature("token_efficiency_settings_ui")}>
              <CheckInAdvanced project={props.project} />
            </Show>
          </Part>
        </Show>
        <Show when={has("Wiki")}>
          <Part id="pj-wr" title={t("settings.projectParts.wikiReview")} note={WORDS.review}>
            <Line find="How often" name={t("settings.projectParts.howOften")} id="pj-wro" label={t("settings.projectParts.howOftenWikiReview")}>
              <Choice
                label={t("settings.projectParts.howOftenWikiReview")}
                value={cadence()}
                options={cadenceOptions()}
                onPick={(v, back) => void save("wiki.review_schedule_set", { project: id(), cadence: v }, back)}
              />
            </Line>
            <Show when={reviewSkips() && cadence() !== "off"}>
              <Line find="Disable when inactive" name={t("settings.projectParts.disableWhenInactive")} id="pj-wri" label={t("settings.projectParts.disableWhenInactiveWikiReview")} help={WORDS.reviewSkip}>
                <Switched
                  label={t("settings.projectParts.disableWhenInactiveWikiReview")}
                  checked={onUnlessOff(schedule()?.skip_when_inactive)}
                  onChange={(on) => void save("wiki.review_schedule_set", { project: id(), skip_when_inactive: on })}
                />
              </Line>
            </Show>
            <Show when={hasFeature("token_efficiency_settings_ui")}>
              <ReviewAdvanced project={id()} schedule={schedule()} cadence={cadence()} />
            </Show>
          </Part>
        </Show>
        <Show when={has("Memory")}>
          <Part id="pj-m" title={t("memory.memory.memory")}>
            <Line find="Memory" name={t("memory.memory.memory")} id="pj-mo" help={WORDS.memory}>
              <Switched label={t("memory.memory.memory")} checked={memoryOn()} disabled={!!asked()} onChange={(on) => void save("project.set_memory", { project: id(), on })} />
            </Line>
            <Show when={has("Memory filters") && memoryOn()}>
              <Line find="Filter out by default" name={t("settings.projectParts.filterOutDefault")} id="pj-mx" help={WORDS.filterOut}>
                <Switched
                  label={t("settings.projectParts.filterOutDefault")}
                  checked={!!((s().memory as Row | undefined)?.default_excluded)}
                  onChange={(on) => void save("project.set_memory_filters", { project: id(), default_excluded: on })}
                />
              </Line>
              <Interests project={props.project} />
            </Show>
            {/* Asked first, in the section's last row: the switch stays as it was and cannot be pressed meanwhile. */}
            <Show when={asked()}>
              <div class="pjask" role="group" aria-labelledby="pj-ma">
                <b id="pj-ma">{askWords().title}</b>
                <p>{str(asked()!.part.body) || askWords().lead}</p>
                <div class="pjacts">
                  <Btn kind={memoryOn() ? "danger" : "pri"} onClick={() => answer(true)}>
                    {askWords().yes}
                  </Btn>
                  <Btn onClick={() => answer(false)}>{askWords().no}</Btn>
                </div>
              </div>
            </Show>
          </Part>
        </Show>
        <ProjectIntegrations project={props.project} />
        <ProjectCards project={props.project} />
        <PlacesPart project={props.project} title={t("settings.projectParts.places2", { pname: pname() })} />
        {/* RF-2: the folders its work is sent, each bound to a machine or to any. A hub from before refuses a bound one. */}
        <Show when={hasFeature("sent_folder_machines")}>
          <ProjectFolders project={props.project} />
        </Show>
        <Show when={has("Pause") || has("Stop") || has("Archive")}>
          <section class="pjs2 pjlife" aria-label={t("settings.projectParts.pauseStopArchive")}>
            <PageLife project={props.project} can={has} onArchived={props.onArchived} />
          </section>
        </Show>
      </div>
    </Page>
  );
}
