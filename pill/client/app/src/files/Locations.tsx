// The root's "Locations" (spec 7.6; slice F2) and the volumes poll both Files and Go to file share.
//
// The poll (8.1, the client rules): `files.volumes` with `fresh: false` every 3 seconds while Files or Go to file is
// open, one request at a time, never while the page is hidden or the machine is offline. Every answer replaces the
// kept list. An answer whose `volumes_rev` is another one than the last starts the diff (by `id`, then by `path`): a
// new drive arrives within one poll, fades in, and a toast and the live region say "{name} connected"; focus does not
// move. A hub or machine without the read gives Home alone and is not asked again on a timer, until "Check again".
// One poll per machine, however many screens watch it.
//
// A location is a row with the anatomy of the shared permission row (ruling 18): its icon by kind, the name, a second
// line (`{kind}, {free} free of {total}`; Home's path), and, only when it is not ready, the state word with "Check
// again". Not ready on the desktop, it is the permission row itself (`Trouble.tsx`), so it reads as Settings' File
// access reads it. On the phone a location is one row whether it is ready or not: the name, one line (what it is, or
// the word for what stands in the way) and a chevron; the sentence, the steps and "Check again" are on the screen the
// row opens.

import { For, Show, createEffect, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Row } from "../kit/Row";
import { StateWord } from "../kit/Health";
import { toast } from "../kit/Toast";
import { placeIcon } from "../kit/permission";
import type { Machine } from "../kit/permission";
import { filesOnNode } from "./filesReads";
import { DriveTrouble } from "./Trouble";
import { diffVolumes, guardedHome, locationLine, stateWord, volumeNews, volumesMoved, volumesPoller } from "./explorer";
import type { FilesTrouble, Volume, VolumesAnswer } from "./explorer";
import "../i18n/catalogs/en/files";
import "../i18n/catalogs/en/filesScreen";
import { t } from "../i18n/t";

/** What a machine's poll knows: the last answer (kept while a later read fails), why the last read failed, the drives that just arrived. */
export interface NodeVolumes {
  answer: VolumesAnswer | null;
  trouble: FilesTrouble | null;
  /** A read has answered (or failed) once: until then nothing says "no locations". */
  loaded: boolean;
  /** Drives that connected in the last answer: their rows fade in. */
  fresh: readonly string[];
  /** Drives that went in the last answer that moved. */
  gone: readonly Volume[];
}

const EMPTY: NodeVolumes = { answer: null, trouble: null, loaded: false, fresh: [], gone: [] };
const FRESH_MS = 1_200;

const [store, setStore] = createSignal<Readonly<Record<string, NodeVolumes>>>({}, { ownedWrite: true });
// What the store holds, written at once: under Solid 2 a set is not read back until it settles.
let now: Record<string, NodeVolumes> = {};
const put = (node: string, next: Partial<NodeVolumes>) => {
  now = { ...now, [node]: { ...(now[node] ?? EMPTY), ...next } };
  setStore(now);
};

interface Watch {
  count: number;
  machine: () => string;
  online: () => boolean;
  /** A hub or machine without the read: not asked again on a timer. */
  halted: boolean;
  poller: ReturnType<typeof volumesPoller>;
  freshTimer: ReturnType<typeof setTimeout> | null;
}
const watches = new Map<string, Watch>();

async function readVolumes(node: string, w: Watch, fresh: boolean): Promise<VolumesAnswer | null> {
  const got = await filesOnNode.volumes(node, w.machine(), { fresh });
  if (!watches.has(node) && !fresh) return null;
  const was = now[node] ?? EMPTY;
  if (!got.ok) {
    // What was read stays readable: the last answer is kept beside the failure.
    put(node, { trouble: got.trouble, loaded: true });
    return null;
  }
  const answer = got.answer;
  w.halted = !!answer.fallback;
  let fresh_: readonly string[] = was.fresh;
  let gone: readonly Volume[] = was.gone;
  if (was.answer && !was.answer.fallback && !answer.fallback && volumesMoved(was.answer.volumes_rev, answer.volumes_rev)) {
    const diff = diffVolumes(was.answer.volumes, answer.volumes);
    fresh_ = diff.connected.map((v) => v.id);
    gone = diff.disconnected;
    // The toast is the app's one polite live region: it says it, and the focus stays where it is.
    for (const words of volumeNews(diff)) toast(words);
    if (w.freshTimer) clearTimeout(w.freshTimer);
    if (fresh_.length) w.freshTimer = setTimeout(() => put(node, { fresh: [] }), FRESH_MS);
  }
  put(node, { answer, trouble: "trouble" in got && got.trouble ? got.trouble : null, loaded: true, fresh: fresh_, gone });
  return answer;
}

function subscribe(node: string, machine: () => string, online: () => boolean): () => void {
  let w = watches.get(node);
  if (!w) {
    const made: Watch = {
      count: 0,
      machine,
      online,
      halted: false,
      freshTimer: null,
      poller: volumesPoller({
        read: (fresh) => readVolumes(node, made, fresh),
        paused: () => made.halted || !made.online() || (typeof document !== "undefined" && document.hidden),
      }),
    };
    w = made;
    watches.set(node, w);
    w.poller.start();
  }
  w.count++;
  // The newest screen's view of the machine: its name and whether it is online.
  w.machine = machine;
  w.online = online;
  const mine = w;
  return () => {
    mine.count--;
    if (mine.count > 0) return;
    mine.poller.stop();
    if (mine.freshTimer) clearTimeout(mine.freshTimer);
    watches.delete(node);
  };
}

// The page shown again: each machine watched is asked now, not at its next beat.
if (typeof document !== "undefined")
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden) for (const w of watches.values()) w.poller.poke();
  });

/**
 * Watches a machine's volumes while the calling screen is open (the poll above), and reads what is known of them.
 * `check` is "Check again": the same read with `fresh: true`, once any poll out has ended.
 */
export function useVolumes(node: () => string, machine: () => string, online: () => boolean) {
  createEffect(
    () => node(),
    (n) => {
      if (!n) return;
      return subscribe(n, machine, online);
    },
  );
  // The machine back online: asked now.
  createEffect(online, (on) => {
    if (on) watches.get(node())?.poller.poke();
  });
  const state = () => store()[node()] ?? EMPTY;
  return {
    state,
    answer: () => state().answer,
    trouble: () => state().trouble,
    loaded: () => state().loaded,
    async check(): Promise<VolumesAnswer | null> {
      const w = watches.get(node());
      if (!w) return null;
      w.halted = false;
      return (await w.poller.check()) as VolumesAnswer | null;
    },
  };
}

/** The last volumes answer kept for a machine, read once (Go to file's notes, a gone drive's name). */
export const knownVolumes = (node: string): VolumesAnswer | null => now[node]?.answer ?? null;

/** The "Locations" rows. `onCheck` reads again, fresh; the row's pill says "Checking" until it answers. */
export function Locations(props: { answer: VolumesAnswer; machine: string; /** Its macOS by number (`27.3`): which steps allow a drive. */ macos?: string; phone: boolean; fresh: readonly string[]; onOpen: (v: Volume) => void; onCheck: (v: Volume) => unknown }): JSX.Element {
  const m = (): Machine => ({ name: props.machine, os: props.answer.os, macos: props.macos });
  const ready = (v: Volume) => v.status === "ready" || guardedHome(v);
  const isFresh = (v: Volume) => props.fresh.includes(v.id);
  return (
    <ul class="u-list fx-locs" aria-label={t("filesScreen.locations")}>
      <For each={props.answer.volumes} keyed={(v: Volume) => v.id}>
        {(v) => (
          <li class="fx-loc" data-id={v().id} data-state={v().status} data-fresh={isFresh(v()) ? "true" : undefined}>
            <Show
              when={props.phone || ready(v())}
              fallback={<DriveTrouble label={v().name} volumes={[v()]} machine={m()} onCheck={props.onCheck} />}
            >
              <Row
                icon={placeIcon(v().kind)}
                name={v().name}
                second={props.phone && !ready(v()) ? stateWord(v()) : guardedHome(v()) && props.phone ? t("filesScreen.place.someFoldersNeedAccess") : locationLine(v(), props.answer.os)}
                trail={!props.phone && guardedHome(v()) ? <StateWord word={t("files.place.locked")} stands /> : undefined}
                chevron={props.phone}
                label={props.phone && !ready(v()) ? `${v().name}${t("files.list.facts")}${stateWord(v())}` : undefined}
                onClick={() => props.onOpen(v())}
              />
              <Show when={!props.phone && guardedHome(v())}>
                <DriveTrouble label={t("filesScreen.place.lockedFolders", { name: v().name })} volumes={[v()]} machine={m()} onCheck={props.onCheck} class="fx-perm-in" />
              </Show>
            </Show>
          </li>
        )}
      </For>
    </ul>
  );
}
