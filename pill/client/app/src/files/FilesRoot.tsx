// The Files root (spec 7.6; slice F2): what a machine holds, in one order on both frames. The machine picker (only with
// more than one machine), "Locations", "Recent" (the six newest files), "From threads", "Projects".
//
// Desktop: one column of at most 1200px (the kit's wide column), centred in a wider pane. Phone: the screen's name in
// the bar with no large title, the search field (a 44px pill that opens Go to file), then the same sections; "From
// threads" is rows like every other list's, a thread's title over what its folder holds; rows are 44px, 56px with a
// second line (ruling 28).
//
// States: the root loading is five skeleton lines (never a spinner, never "no locations" before the first answer); a
// machine offline keeps what was read; a hub without the reads shows Home alone and no "Recent"; a machine from before
// them says it needs an update; a failed read is the failure line with "Try again".

import { For, Show, createEffect, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { List, Row, Sec } from "../kit/Row";
import { Empty, Fail, Note, Skeleton } from "../kit/States";
import { Select } from "../Select";
import { filesOnNode } from "./filesReads";
import { Ic } from "../ui";
import { Locations } from "./Locations";
import type { useVolumes } from "./Locations";
import { MidPath } from "./MidPath";
import { changed, iconOf, rootRecent, threadCardLine, volumeAt } from "./explorer";
import type { RecentAnswer, RecentFile, RecentThread, Volume } from "./explorer";
import "../i18n/catalogs/en/files";
import "../i18n/catalogs/en/filesScreen";
import { t as tr } from "../i18n/t";
import { noteAfter } from "../i18n/join";

export interface RootMachine {
  id: string;
  name: string;
  online: boolean;
}

export function FilesRoot(props: {
  node: string;
  machine: string;
  macos?: string;
  machines: readonly RootMachine[];
  online: boolean;
  phone: boolean;
  volumes: ReturnType<typeof useVolumes>;
  projects: ReadonlyArray<{ label: string; project: string; path: string; title: string }>;
  onMachine: (id: string) => void;
  onOpen: (path: string, file?: boolean) => void;
  onGoTo: () => void;
}): JSX.Element {
  // "Recent" and "From threads": read once the machine's locations have answered (a hub without the reads has none).
  const [recent, setRecent] = createSignal<RecentAnswer | null>(null);
  const [recentFailed, setRecentFailed] = createSignal("");
  let asked = "";
  const readRecent = async (node: string) => {
    const got = await filesOnNode.recent(node, props.machine);
    if (node !== props.node) return;
    if (!got) return void (setRecent(null), setRecentFailed(""));
    if (!got.ok) return void setRecentFailed(got.trouble.kind === "failed" ? got.trouble.title : "");
    setRecentFailed("");
    setRecent(got.answer);
  };
  createEffect(
    () => `${props.node}\u0000${props.volumes.loaded() ? 1 : 0}\u0000${props.online ? 1 : 0}`,
    () => {
      const node = props.node;
      if (!node || !props.volumes.loaded() || !props.online || asked === node) return;
      asked = node;
      setRecent(null);
      void readRecent(node);
    },
  );
  const vols = (): readonly Volume[] => props.volumes.answer()?.volumes ?? [];
  const placeOf = (path: string) => volumeAt(path, vols())?.name ?? "";
  const files = (): RecentFile[] => rootRecent(recent());
  const threads = (): RecentThread[] => recent()?.threads ?? [];
  const trouble = () => props.volumes.trouble();
  const check = (_v?: Volume) => props.volumes.check();

  return (
    <div class="fx-root">
      <Show when={props.phone}>
        <button type="button" class="fx-find-pill" onClick={() => props.onGoTo()}>
          <Ic i="i-search" class="u-ic" />
          <span>{tr("filesScreen.goToFile")}</span>
        </button>
      </Show>
      <Show when={props.machines.length > 1}>
        <div class="fx-machine">
          <Select
            aria-label={tr("filesScreen.root.machine")}
            value={props.node}
            options={props.machines.map((m) => ({ value: m.id, name: m.online ? m.name : tr("filesScreen.root.nameOffline", { name: m.name }) }))}
            onChange={(v) => v && v !== props.node && props.onMachine(v)}
          />
        </div>
      </Show>
      <Show
        when={props.online || props.volumes.answer()}
        fallback={<Empty icon="i-laptop" title={tr("files.read.machineOffline", { who: props.machine })} text={tr("files.offline.root")} />}
      >
        <Sec title={tr("filesScreen.locations")} id="fx-locs-h" class="fx-sec">
          <Show when={!props.online}>
            <Note icon="i-laptop">{tr("filesScreen.readBefore", { machine: props.machine })}</Note>
          </Show>
          <Show when={trouble()?.kind === "older_machine"}>
            <Note>{noteAfter(trouble()!.title, trouble()!.sentence)}</Note>
          </Show>
          <Show
            when={props.volumes.answer()}
            fallback={
              <Show when={trouble() && trouble()!.kind !== "older_machine" && trouble()!.kind !== "older_hub"} fallback={<Skeleton lines={5} />}>
                <Show when={trouble()!.kind === "offline"} fallback={<Fail text={trouble()!.title} onRetry={() => void check()} />}>
                  <Empty icon="i-laptop" title={trouble()!.title} text={trouble()!.sentence} />
                </Show>
              </Show>
            }
          >
            {(answer) => (
              <>
                <Show when={trouble()?.kind === "failed"}>
                  <Fail text={trouble()!.title} onRetry={() => void check()} />
                </Show>
                <Locations answer={answer()} machine={props.machine} macos={props.macos} phone={props.phone} fresh={props.volumes.state().fresh} onOpen={(v) => props.onOpen(v.path)} onCheck={check} />
              </>
            )}
          </Show>
        </Sec>
        <Show when={recentFailed()}>
          <Sec title={tr("filesScreen.root.recent")} id="fx-recent-h" class="fx-sec">
            <Fail text={recentFailed()} onRetry={() => void readRecent(props.node)} />
          </Sec>
        </Show>
        <Show when={files().length > 0}>
          <Sec title={tr("filesScreen.root.recent")} id="fx-recent-h" class="fx-sec">
            <List label={tr("filesScreen.root.recentFiles")} class="fx-far">
              <For each={files()} keyed={(f: RecentFile) => f.path}>
                {(f) => (
                  <li>
                    <Row
                      icon={iconOf({ name: f().name, kind: f().kind })}
                      name={<span class="one" title={f().name}>{f().name}</span>}
                      second={<FarLine where={placeOf(f().path)} path={f().parent} />}
                      trail={<span class="fx-when">{changed(f().modified)}</span>}
                      onClick={() => props.onOpen(f().path, f().kind !== "folder")}
                    />
                  </li>
                )}
              </For>
            </List>
          </Sec>
        </Show>
        <Show when={threads().length > 0}>
          <Sec title={tr("filesScreen.root.fromThreads")} id="fx-threads-h" class="fx-sec">
            <Show
              when={props.phone}
              fallback={
                <ul class="fx-cards" aria-label={tr("filesScreen.root.fromThreads")}>
                  <For each={threads()} keyed={(t: RecentThread) => t.thread_id}>
                    {(t) => (
                      <li>
                        <button type="button" class="fx-card" onClick={() => props.onOpen(t().folder)}>
                          <Ic i="i-bubble" class="u-ic" />
                          <span class="fx-card-n">{(t().thread_title ?? "").trim() || tr("files.recent.thread")}</span>
                          <span class="fx-card-s">{threadCardLine(t())}</span>
                        </button>
                      </li>
                    )}
                  </For>
                </ul>
              }
            >
              <List label={tr("filesScreen.root.fromThreads")} class="fx-far">
                <For each={threads()} keyed={(t: RecentThread) => t.thread_id}>
                  {(t) => (
                    <li>
                      <Row icon="i-bubble" name={(t().thread_title ?? "").trim() || tr("files.recent.thread")} second={threadCardLine(t())} chevron onClick={() => props.onOpen(t().folder)} />
                    </li>
                  )}
                </For>
              </List>
            </Show>
          </Sec>
        </Show>
        <Show when={props.projects.length > 0}>
          <Sec title={tr("filesScreen.root.projects")} id="fx-projects-h" class="fx-sec">
            <List label={tr("filesScreen.root.projectFolders")} class="fx-far">
              <For each={props.projects} keyed={(p: { path: string }) => p.path}>
                {(p) => (
                  <li>
                    <Row icon="i-folder" name={p().label} second={<FarLine where={p().project} path={p().path} plain />} chevron={props.phone} label={p().title} onClick={() => props.onOpen(p().path)} />
                  </li>
                )}
              </For>
            </List>
          </Sec>
        </Show>
      </Show>
    </div>
  );
}

/**
 * A row's second line for a file somewhere else: where it is from (a place, or a thread by its title, cut at 60% of
 * the line while a path sits beside it), then the path, cut in the middle.
 */
export function FarLine(props: { where?: string; path?: string; plain?: boolean }): JSX.Element {
  return (
    <span class="fx-far-s">
      <Show when={props.where}>
        <span class="fx-where-n" data-alone={props.path ? undefined : "true"}>
          {props.where}
        </span>
      </Show>
      <Show when={props.path}>{(p) => <MidPath path={p()} class={props.plain ? undefined : "fx-mono"} />}</Show>
    </span>
  );
}
