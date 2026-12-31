// New project (design `del_01M9X1WXA8R5A38RW1MJ892EDX`, wiki `ux/new-project`): a sheet over wherever the member is,
// mounted once with the shell and opened by `openNewProject()` (the rail's +, Settings' two, the kept address
// `#/settings/projects/add`). It asks for one thing, the project's name, and shows the two things a project is made of:
// what it is (its icon beside its name) and, folded to the line that says their model, who starts on it (Hive and
// Workhorse, each a Pill Pal on a model, with how many of its threads run at once). What it covers is asked by its Hive
// in its Project setup discussion, never here.
// "Set up with an agent" hands the whole setup to Home's agent instead (an unsent brief carrying the typed name).
// Create makes the project and lands in its Project setup discussion (`setup_thread`), where its Hive asks what it
// needs; a hub that makes none lands on its New discussion, where its Hive stands at the composer.
//
// The project's id is made as the sheet opens (`rowId("prj_")`), so the Hive in the sheet (drawn from that id) is the
// one met at the composer; its setup discussion's id is made with it. `project.create` takes the name, the icon, the
// setup discussion's id and the two roles' models; the
// limits are each role's own (`role.update`'s `at_once`), sent once the project's roles reach this device: that wait
// lives with the shell (`useLimitsOnArrival`, beside the sheet's host), so it outlives the sheet.

import { For, Show, createEffect, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { rowId } from "@pill/sync";
import type { Row } from "@pill/sync";
import { Popover, PopoverClose, PopoverContent, PopoverTrigger } from "@ui-sdk/solid/popover";
import { useModel } from "../model";
import { discussBrief, go, phone } from "../route";
import { send, useRows } from "../sync";
import { Ic, ProjectIcon, harnessName, iso, str } from "../ui";
import { newProject } from "../settings/briefs";
import { sourcesOn } from "../settings/sourcesOn";
import { RoleBotAvatar } from "../board/RoleBotAvatar";
import { CAPSULES, capsuleIcon, capsuleOf } from "../craft/capsules";
import type { CapsuleId } from "../craft/capsules";
import { sendCapsule } from "../craft/flight";
import { crafted } from "../craft/which";
import { homePlace, leaving } from "../craft/rail";
import { RingStage } from "../craft/RingStage";
import { drawnWhile } from "../craft/drawnWhile";
import type { RingHandle } from "../craft/RingStage";
import { setupPlace } from "../craft/SetupHead";
import type { PalClip } from "../board/pillPal/Stage";
import { composing } from "../shell/inlineRename";
import { plainWords } from "../shell/refusals";
import { hiveSeed } from "../board/pillPal/traits";
import { HALO_FROM } from "../board/pillPal/cut";
import { harnessMark } from "../board/pillPal/icons";
import { Sheet } from "../kit/Sheet";
import { Fold } from "../kit/Fold";
import { ModelPicker } from "../kit/ModelPicker";
import type { PickValue } from "../kit/modelPick";
import { chipFaceOf, pickedSpeed, rowIn, shownHarness, speedWord } from "../kit/modelPick";
import { AtOnceStepper } from "../kit/AtOnceStepper";
import { IconGrid } from "../shell/IconPicker";
import { usePickerData } from "../thread/pickerData";
import { useStartModel } from "../thread/startModel";
import { takes } from "../settings/projectPage";
import { useSettings } from "../settings/state";
import type { PickerData } from "../thread/pickerData";
import { isOpen, onNewProject, openNewProject, setArriving, setOpen, teamLine } from "./newProjectState";
import "../design/new-project.css";
import { lessMotion } from "../appearance/motion";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/project";
import { fullStop, joinFacts } from "../i18n/join";

export { arrived, arriving, openNewProject } from "./newProjectState";

type RoleKey = "hive" | "workhorse";

/** The two roles a project starts with, and their words. Each one's limit as the sheet opens is `startLimits`. */
const ROLES: ReadonlyArray<{ key: RoleKey; name: string; help: string }> = [
  { key: "hive", name: "Hive", get help() { return t("project.new.hive"); } },
  { key: "workhorse", name: "Workhorse", get help() { return t("project.new.workhorse"); } },
];

/** A pal's height here: the smallest that still wears its Crown Halo (cut.ts HALO_FROM), 51 wide on the 52px rail. */
const PAL = HALO_FROM;
/**
 * With no halo to wear (no harness, or one with no mark: cursor, devin, …) it is drawn at the body's own share of PAL
 * (cut.ts: 1.58 of 2.02), so it keeps the haloed pal's width and never spills past the rail.
 */
const palSize = (harness: string | null | undefined) => (harnessMark(harness) ? PAL : Math.round((PAL * 1.58) / 2.02));

// ── The draft: what the sheet holds, made new each time it opens ────────────────────────────────────────────────────
const [draftId, setDraftId] = createSignal("", { ownedWrite: true });
const [name, setName] = createSignal("", { ownedWrite: true });
/** Who starts on it, opened to its models and limits: folded each time the sheet opens. */
const [teamOpen, setTeamOpen] = createSignal(false, { ownedWrite: true });
const [icon, setIcon] = createSignal<Row | null>(null, { ownedWrite: true });
/** The capsule at the front of the ring: its icon while none else is chosen, where the hub keeps capsules. */
const [taken, setTaken] = createSignal<CapsuleId>(CAPSULES[0][0], { ownedWrite: true });
/** One was picked from the icons, rather than come to in the ring: the ring starts on it. */
const [picked, setPicked] = createSignal(false, { ownedWrite: true });
/** The first letter of its name was chosen over a capsule. */
const [lettered, setLettered] = createSignal(false, { ownedWrite: true });
/** Its Project setup discussion's id, made with the draft's: where Create lands. */
const [setupId, setSetupId] = createSignal("", { ownedWrite: true });
/** Each role's model as chosen here; a role left out stays on the workspace's default. */
const [models, setModels] = createSignal<Partial<Record<RoleKey, PickValue>>>({}, { ownedWrite: true });
/** Each role's limit as the sheet opens: Hive none (it coordinates everything at once), the workhorse 3. */
const startLimits = (): Record<RoleKey, number | null> => ({ hive: null, workhorse: 3 });
const [limits, setLimits] = createSignal<Record<RoleKey, number | null>>(startLimits(), { ownedWrite: true });
/**
 * What a Create in flight and its answer belong to: the draft they were for. The sheet shows them only while that draft
 * is the one open, so a sheet closed while it was creating and opened again is a new one at once: never "Creating",
 * never its controls off, and never the refusal of the draft it left when that answer comes late (spec 7.3, 16.4).
 */
const [busyFor, setBusyFor] = createSignal<string | null>(null, { ownedWrite: true });
const [fault, setFault] = createSignal<{ draft: string; why: string } | null>(null, { ownedWrite: true });
/** What Hive plays for a draft: it thinks while its Create is out, and starts at the refusal once. */
const [hivePlays, setHivePlays] = createSignal<{ draft: string; clip: PalClip } | null>(null, { ownedWrite: true });
const busy = () => !!draftId() && busyFor() === draftId();
const why = () => {
  const f = fault();
  return f && f.draft === draftId() ? f.why : "";
};
const hiveClip = (): PalClip => {
  const h = hivePlays();
  return h && h.draft === draftId() ? h.clip : "spawn";
};

/** Each opening is a new draft: said as it opens, and at once when it was opened before this came (`newProjectState.ts`). */
onNewProject(() => {
  setDraftId(rowId("prj_"));
  setSetupId(rowId("thr_"));
  setName("");
  setTeamOpen(false);
  setIcon(null);
  setLettered(false);
  setPicked(false);
  setModels({});
  setLimits(startLimits());
});

// ── What outlives the sheet ─────────────────────────────────────────────────────────────────────────────────────────

/** The limits to give a new project's roles once they are here: project id → role name → at once. */
const pending = new Map<string, Record<string, number>>();

/** Once a new project's roles are here, each is given the limit chosen for it. Mounted once, with the shell. */
export function useLimitsOnArrival(): void {
  const roles = useRows("role", () => ({ kind: "role" }));
  createEffect(
    () => roles(),
    (list) => {
      if (!pending.size) return;
      for (const r of list) {
        const project = str((r.scope as Row | undefined)?.project);
        const want = pending.get(project);
        if (!want) continue;
        const key = str(r.project_role) || str(r.name);
        const n = want[key];
        if (n === undefined) continue;
        if (Number(r.at_once ?? 0) !== n) send("role.update", { role: str(r.id), at_once: n });
        delete want[key];
        if (!Object.keys(want).length) pending.delete(project);
      }
    },
  );
}

// ── Its parts ───────────────────────────────────────────────────────────────────────────────────────────────────────

/**
 * What a role starts on: the workspace's default model, else the one last used (`thread/startModel.ts`), its harness and
 * effort, at Standard. The default's speed is
 * never carried onto a new project's roles (as `project.create` never passes it on): only a speed the member picks on
 * a role's own picker is sent.
 */
function useStart(): () => PickValue {
  const start = useStartModel(useModel(), isOpen);
  return () => start.model() ?? { model: null, harness: null, effort: null };
}

/** The refusal line: "Not created." then why, in the hub's words. */
const refusal = (why: string) => {
  const w = why.trim().replace(/^Not created\.?\s*/i, "");
  return w ? t("project.new.notCreatedWhy", { why: /[.!?。！？]$/.test(w) ? w : w + fullStop(w) }) : t("project.new.notCreated");
};

/** A role's model as `project.create` takes it, its source only where several are offered; none chosen, left out. */
const sentModel = (c: PickValue) => (c.model ? { model: c.model, ...(c.harness ? { harness: c.harness } : {}), ...(c.effort ? { effort: c.effort } : {}), ...(pickedSpeed(c.speed) ? { speed: pickedSpeed(c.speed)! } : {}), ...(c.source && sourcesOn() ? { source: c.source } : {}) } : undefined);

/** Reduced motion: things move in place. */
const still = () => lessMotion();

/** The project's face: its picture, else its glyph, else the first letter of its name, else (no name yet) a picture's mark. */
function Face(props: { icon: Row | null }): JSX.Element {
  const icon = () => props.icon;
  return (
    <Show when={icon() || name().trim()} fallback={<Ic i="i-image" class="u-ic np-gl np-gl-none" />}>
      <Show when={icon()?.kind === "glyph" || icon()?.kind === "picture"} fallback={<span class="np-ltr" aria-hidden="true">{([...name().trim()][0] ?? "?").toUpperCase()}</span>}>
        <ProjectIcon name={name()} icon={icon()} class="np-gl" />
      </Show>
    </Show>
  );
}

/** The icon tile and its picker: a popover under the tile on the desktop frame, a sheet titled "Icon" on the phone. */
function IconChoice(props: { busy: boolean; icon: Row | null; onChange: (icon: Row | null) => void }): JSX.Element {
  const [open, setOpenPick] = createSignal(false);
  return (
    <Popover open={open()} onOpenChange={(o: boolean) => setOpenPick(o)} modal={phone() ? true : "trap-focus"} presentation={phone() ? "sheet" : "popover"}>
      <PopoverTrigger class="np-tile" aria-label={t("project.new.chooseIcon")} title={t("project.new.chooseIcon")} aria-haspopup="dialog" disabled={props.busy}>
        <Face icon={props.icon} />
      </PopoverTrigger>
      <PopoverContent
        class={phone() ? "np-ik np-ik-sheet u-on-panel u-kit" : "np-ik u-on-float u-kit"}
        side="bottom"
        align="start"
        sideOffset={4}
        collisionPadding={8}
        initialFocus={'.ikc[aria-pressed="true"]'}
        aria-label={t("project.new.icon")}
      >
        <Show when={phone()}>
          <div class="np-ik-h">
            <h2>{t("project.new.icon")}</h2>
            <PopoverClose class="u-ib" aria-label={t("project.w.close")} title={t("project.w.close")}>
              <Ic i="i-x" class="u-ic" />
            </PopoverClose>
          </div>
        </Show>
        <Show when={open()}>
          <div class="np-ik-b">
            <IconGrid
              name={name()}
              value={props.icon}
              onChange={(v) => {
                props.onChange(v);
                setOpenPick(false);
              }}
            />
          </div>
        </Show>
      </PopoverContent>
    </Popover>
  );
}

/** A role: its pal on the rail, its name, what it is for, then its model and its limit on one line. */
function RoleLine(props: { role: (typeof ROLES)[number]; start: () => PickValue; data: PickerData; busy: boolean; clip: PalClip; delay: number }): JSX.Element {
  const key = props.role.key;
  const choice = () => models()[key] ?? props.start();
  const harness = () => choice().harness ?? null;
  // The pals arrive as the sheet opens, the second a beat after the first.
  const delay = untrack(() => props.delay);
  const [here, setHere] = createSignal(delay === 0 || still(), { ownedWrite: true });
  if (!untrack(here)) {
    const t = setTimeout(() => setHere(true), delay);
    onCleanup(() => clearTimeout(t));
  }
  let pal: HTMLSpanElement | undefined;
  // Its halo has just changed: the pal looks up at it once.
  let was: string | null | undefined;
  createEffect(harness, (h) => {
    if (was !== undefined && h !== was && h) {
      const cv = pal?.querySelector(".pps-cv") as (Element & { __handle?: { poke?: (id?: string) => unknown } }) | null;
      cv?.__handle?.poke?.("click_curious");
    }
    was = h;
  });
  const lid = `np-${key}-n`;
  return (
    <li class="np-role" data-role={key}>
      {/* Its height is held before it mounts (the Workhorse comes in late), so the sheet never moves when it does. */}
      <span class="np-pal" aria-hidden="true" style={{ "min-height": `${palSize(harness())}px` }} ref={(el) => (pal = el)}>
        <Show when={here()}>
          <RoleBotAvatar role={key} seed={key === "hive" ? hiveSeed("hive", draftId()) : null} harness={harness()} size={palSize(harness())} live clip={props.clip} />
        </Show>
      </span>
      <div class="np-role-b" role="group" aria-labelledby={lid}>
        <b class="np-role-n" id={lid}>
          {props.role.name}
        </b>
        <p class="np-role-h">{iso(props.role.help)}</p>
        <div class="np-role-c">
          <ModelPicker
            rows={props.data.baseRows}
            ready={props.data.ready}
            index={props.data.index}
            favs={props.data.favs}
            iconOf={props.data.iconOf}
            value={choice()}
            none={t("project.w.chooseModel")}
            allowSource={sourcesOn()}
            disabled={props.busy}
            label={(v, r) => `${t("project.new.modelFor", { role: props.role.name })} ${joinFacts([v.model ? (r ? (r.name ?? r.model) : v.model) : t("project.w.chooseModel"), v.model && v.effort ? v.effort : "", v.model ? speedWord(v.speed) : ""].filter(Boolean))}`}
            onChange={(v) => setModels((prev) => ({ ...prev, [key]: v }))}
          />
          <AtOnceStepper label={props.role.name} value={limits()[key]} disabled={props.busy} onChange={(n) => setLimits((prev) => ({ ...prev, [key]: n }))} />
        </div>
      </div>
    </li>
  );
}

/**
 * Who starts on it: drawn while the sheet is open, folded to one line that says their model. Its pickers share the screen's catalogue (`thread/pickerData.ts`),
 * as every other picker does: worked out only once a picker reads it, and a shut chip reads its row through `index`.
 */
function Team(props: { start: () => PickValue; busy: boolean }): JSX.Element {
  const data = usePickerData(useModel());
  // Named as each role's own chip names it.
  const line = () =>
    teamLine(
      ROLES.map((r) => {
        const v = models()[r.key] ?? props.start();
        const row = rowIn(data.index(), v);
        const on = shownHarness(data.index(), v);
        return { role: r.name, model: v.model ? chipFaceOf(row, v).name : "", harness: row?.harnessName || (on ? harnessName(on) : "") };
      }),
      t("project.w.chooseModel"),
    );
  return (
    <section class="np-team" aria-labelledby="np-team-h">
      <Fold
        class="np-fold"
        open={teamOpen()}
        onOpenChange={setTeamOpen}
        summary={
          <>
            <span class="np-h" id="np-team-h">
              {t("project.new.team")}
            </span>
            <span class="np-sum">
              <For each={line()}>{(x) => <span class="np-sum-i">{x}</span>}</For>
            </span>
          </>
        }
      >
        <ul class="np-roles">
          <For each={ROLES}>{(r, i) => <RoleLine role={r} start={props.start} data={data} busy={props.busy} clip={r.key === "hive" ? hiveClip() : "spawn"} delay={i() === 0 ? 0 : 160} />}</For>
        </ul>
      </Fold>
    </section>
  );
}

/**
 * Sends `project.create`: whether the hub took it, and why not in plain words when it did not. A reason in a developer's
 * words (a command's name, an id, a variant) is said as "Not created" alone, never as nothing: a refusal always shows.
 */
async function createOn(args: Record<string, unknown>): Promise<{ ok: boolean; why: string }> {
  try {
    const a = await send("project.create", args).answer;
    if (a.ok) return { ok: true, why: "" };
    return { ok: false, why: plainWords(str((a as { reason?: unknown }).reason), t("project.new.notCreatedShort")) };
  } catch {
    // Never reached the hub, or its answer was lost: said, not left busy.
    return { ok: false, why: t("project.new.notCreatedShort") };
  }
}

/** The sheet, mounted once with the shell; what it holds is made new each time it opens (`openNewProject`). */
export function NewProjectSheet(): JSX.Element {
  const start = useStart();
  const listed = useSettings();
  // A hub that makes a project's setup discussion takes its id (`project.create`'s `setup_thread`); an older one does not.
  const setsUp = () => takes(listed() ?? [], "project.create", "setup_thread");
  let createBtn: HTMLButtonElement | undefined;
  let ring: RingHandle | null = null;
  /** A capsule is its icon until another kind is chosen, and the ring is what it is chosen from. */
  const capsuled = () => crafted() && !icon() && !lettered();
  const ringed = drawnWhile(() => isOpen() && capsuled());
  const face = () => (capsuled() ? capsuleIcon(taken()) : icon());
  const chosen = (v: Row | null) => {
    const c = capsuleOf(v);
    setLettered(crafted() && !v);
    setIcon(c ? null : v);
    if (!c) return;
    setTaken(c);
    setPicked(true);
    ring?.pick(c);
  };
  const valid = () => !!name().trim();
  const close = () => setOpen(false);
  const create = async () => {
    if (!valid() || busy()) return;
    const id = draftId();
    // The button pressed waits with the focus kept (K21), whatever pressed it: a click, or Enter in the name.
    createBtn?.focus();
    setFault(null);
    setBusyFor(id);
    setHivePlays({ draft: id, clip: "thinking" });
    const want: Record<string, number> = {};
    for (const r of ROLES) {
      const n = limits()[r.key];
      if (n) want[r.key] = n;
    }
    if (Object.keys(want).length) pending.set(id, want);
    const hive = sentModel(models().hive ?? start());
    const workhorse = sentModel(models().workhorse ?? start());
    const setup = setsUp() ? untrack(setupId) : "";
    const made = untrack(face);
    const { ok, why: said } = await createOn({ id, name: name().trim(), ...(made ? { icon: made } : {}), ...(setup ? { setup_thread: setup } : {}), ...(hive ? { hive } : {}), ...(workhorse ? { workhorse } : {}) });
    if (untrack(busyFor) === id) setBusyFor(null);
    // Left while it was out: the wait is abandoned. The project is in the rail if the hub took it, and its limits
    // still go; nothing navigates, and a refusal is the left draft's own, never shown on another.
    const here = untrack(isOpen) && untrack(draftId) === id;
    if (!ok) {
      pending.delete(id);
      // Said only on the draft it was for, while that draft is the one open: a late answer to one left behind touches
      // nothing the open sheet shows (not its refusal line, not its Hive at work).
      if (!here) return;
      setFault({ draft: id, why: said });
      setHivePlays({ draft: id, clip: "error" });
      queueMicrotask(() => createBtn?.focus());
      return;
    }
    if (!here) return;
    setArriving(id);
    // Its capsule stays where it is while the sheet goes from under it, and comes to rest at the head of its setup
    // discussion; with none, on the rail.
    const at = untrack(ringed) ? (ring?.at() ?? null) : null;
    if (ring && at) {
      const finish = ring.finish();
      const print = untrack(name).trim();
      ring.hide(true);
      leaving(id);
      const landed = () => leaving(null);
      if (setup) sendCapsule({ finish, print, from: at, to: () => setupPlace(id), secs: 0.8, patience: 3, landed });
      else sendCapsule({ finish, print, from: at, to: () => homePlace(id), landed });
    }
    close();
    // Into its Project setup discussion; with none, its New discussion.
    if (setup) {
      go({ project: id, screen: { kind: "thread", id: setup } });
      return;
    }
    go({ project: id, screen: { kind: "new" } });
  };
  const agent = () => {
    const typed = name().trim();
    close();
    discussBrief(newProject(typed));
  };
  return (
    <Sheet
      open={isOpen()}
      title={t("project.new.title")}
      wide
      class="np-sh"
      onClose={close}
      // The name has the focus on the desktop and the tablet; on the phone the sheet's own box does, so the keys do
      // not cover who starts on it.
      initialFocus={phone() ? "content" : ".np-name"}
      foot={
        <>
          <button type="button" class="u-btn np-agent" disabled={busy()} onClick={agent}>
            <Ic i="i-compose" class="u-ic" />
            <span>{t("project.new.withAgent")}</span>
          </button>
          <button
            ref={(el) => (createBtn = el)}
            type="submit"
            form="np-form"
            class="u-btn pri np-create"
            disabled={!valid() && !busy()}
            aria-busy={busy() ? "true" : undefined}
            aria-disabled={busy() ? "true" : undefined}
            onClick={(e) => busy() && e.preventDefault()}
          >
            <span>{busy() ? t("project.new.creating") : t("project.new.create")}</span>
          </button>
        </>
      }
    >
      <form
        id="np-form"
        class="np-form"
        novalidate
        data-busy={busy() ? "" : undefined}
        aria-busy={busy() ? "true" : undefined}
        // Enter in a limit takes the number typed (the stepper's own commit), never Create: only the name's Enter makes it.
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.target as Element | null)?.closest?.(".nst")) e.preventDefault();
        }}
        onSubmit={(e) => {
          e.preventDefault();
          void create();
        }}
      >
        <Show when={ringed()}>
          <RingStage shortens name={name()} start={picked() ? taken() : null} disabled={busy()} ref={(h) => (ring = h)} onPick={(f) => setTaken(f.id as CapsuleId)} />
        </Show>
        <div class="np-id">
          <IconChoice busy={busy()} icon={face()} onChange={chosen} />
          <input
            class="u-input np-name"
            type="text"
            value={name()}
            placeholder={t("project.new.name")}
            aria-label={t("project.new.name")}
            required
            enterkeyhint="done"
            autocomplete="off"
            autocapitalize="sentences"
            autocorrect="off"
            spellcheck="false"
            disabled={busy()}
            onInput={(e) => setName(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key !== "Enter" || composing(e)) return;
              e.preventDefault();
              void create();
            }}
          />
        </div>
        <Team start={start} busy={busy()} />
        <Show when={why()}>
          <p class="u-note fault np-why" role="alert">
            <Ic i="i-fault" class="u-ic" />
            <span>{refusal(why())}</span>
          </p>
        </Show>
      </form>
    </Sheet>
  );
}

/** The sheet and the limits' wait, together: what the shell mounts once. */
export function NewProjectHost(): JSX.Element {
  useLimitsOnArrival();
  onSettled(() => {
    // For the tests only: the draft as the sheet holds it.
    const g = globalThis as { __PILL_TEST__?: boolean; __pillNewProject?: unknown };
    if (g.__PILL_TEST__) g.__pillNewProject = { open: openNewProject, draft: () => ({ id: draftId(), setup: setupId(), name: name(), icon: icon(), capsule: taken(), models: models(), limits: limits() }), pending: () => [...pending.keys()] };
  });
  return <NewProjectSheet />;
}
