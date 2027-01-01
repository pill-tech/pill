// Working assets on the Deliverable Surface (NI-W7): a render's sub-asset (an SFX stem, a B-roll clip, a voice take, a
// 3D frame) is a deliverable of its own role, `working_asset`, kept off the Deliverables menu and the thread's cards. Opened,
// it says so in the surface's banner region, with the Deliverable it was made for. A Deliverable with working assets of
// its own lists them in one strip there, folded: `Working assets (N)`, each with Preview. The agent chooses when one
// becomes a Deliverable (`deliverable_promote`); the member is offered no Promote. Words are the locked glossary's,
// never an id.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { hasFeature } from "../features";
import { link, read } from "../sync";
import { Ic } from "../ui";
import { isCadImage } from "./adapters/routing";
import { onDeliverableChanged } from "./deliverableBus";
import type { DeliverableRecord } from "./types";
import "../i18n/catalogs/en/deliverables";
import { t as tr } from "../i18n/t";

// ------------------------------------------------------------------------------------------------------- data

const isModel = (type: string): boolean => type.startsWith("model/") || /gltf|glb|fbx|usd|obj|blend/.test(type);

/** A deliverable's kind in one word, from its media type: Audio, Video, Image, 3D model, DXF or DWG, else its subtype. */
export function mediaWord(mediaType: string | null | undefined): string {
  const t = String(mediaType ?? "").toLowerCase();
  if (t.startsWith("audio/")) return tr("deliverables.kind.audio");
  if (t.startsWith("video/")) return tr("deliverables.kind.video");
  if (isCadImage(t)) return t.includes("dxf") ? "DXF" : "DWG";
  if (t.startsWith("image/")) return tr("deliverables.kind.image");
  if (isModel(t)) return tr("deliverables.kind.model");
  const sub = t.split("/")[1]?.split(/[+;]/)[0] ?? "";
  // Bytes with no kind said (`application/octet-stream`), or one only a machine reads (`x-…`): a File.
  return sub && sub !== "octet-stream" && !sub.startsWith("x-") ? sub.toUpperCase() : tr("deliverables.file");
}

/** The icon a working asset's row carries, by its kind. */
export function mediaIcon(mediaType: string | null | undefined): string {
  const t = String(mediaType ?? "").toLowerCase();
  if (t.startsWith("audio/")) return "i-speak";
  if (t.startsWith("video/")) return "i-play";
  if (isCadImage(t)) return "i-doc";
  if (t.startsWith("image/")) return "i-image";
  if (isModel(t)) return "i-mesh";
  return "i-doc";
}

/**
 * Whether an id names a deliverable the hub keeps: never the app's own (`file:`, `att:`, `local:` — a file opened from
 * Files, a kept attachment, a local draft), which are never sent to the hub (`DeliverableView`).
 */
export const hubDeliverable = (id: string | null | undefined): string | null => (id && !/^(file|att|local):/.test(id) ? id : null);

/** `Working assets (3)`. */
export const stripWords = (n: number): string => tr("deliverables.assets.count", { n: String(n) });

/** A deliverable's name by its id, read once (a parent a working asset names). Nothing while it is not read. */
export function useDeliverableName(id: () => string | null | undefined): Accessor<string> {
  const [name, setName] = createSignal("", { ownedWrite: true });
  let asked = 0;
  // A memo: an effect runs again each time what it follows does (the surface Expanded, put back), the same id or not.
  const named = createMemo(() => hubDeliverable(id()));
  createEffect(
    named,
    (d) => {
      const n = ++asked;
      setName("");
      if (!d) return;
      void read<{ deliverable?: { name?: string } }>("deliverables.get", { deliverable: d }).then(
        (got) => void (n === asked && setName(String(got?.deliverable?.name ?? ""))),
        () => undefined,
      );
    },
  );
  return name;
}

/**
 * Whether the hub shows metered renders and their working assets (`feat:media_renders` in its welcome). A memo: the
 * line's status moves often, and what follows this runs again only as the answer itself turns.
 */
export const useMediaRenders = (): Accessor<boolean> => createMemo(() => hasFeature("media_renders"));

/**
 * A Deliverable's own working assets, read as it opens, as the line comes back and as it is said changed
 * (`deliverableBus.ts`): an agent that promotes one of them while it stays open says so of it (`promotedParents`). None,
 * and no read, while the hub does not show renders (`useMediaRenders`).
 */
export function useWorkingAssets(parent: () => string | null): Accessor<readonly DeliverableRecord[]> {
  const [list, setList] = createSignal<readonly DeliverableRecord[]>([], { ownedWrite: true });
  const enabled = useMediaRenders();
  // A memo, as `useMediaRenders` is: the same file Expanded and put back is not read again (`#59658`).
  const of = createMemo(() => parent());
  let asked = 0;
  const readNow = async () => {
    const id = untrack(enabled) ? hubDeliverable(untrack(of)) : null;
    const n = ++asked;
    if (!id) return void setList([]);
    try {
      const got = await read<{ deliverables?: DeliverableRecord[] }>("deliverables.list", { parent_deliverable: id, role: "working_asset", limit: 50 });
      if (n !== asked || id !== hubDeliverable(untrack(of))) return;
      setList((got.deliverables ?? []).filter((d) => d.role === "working_asset" && !d.archived));
    } catch {
      // A hub before working assets: none.
    }
  };
  createEffect(
    () => [of(), link(), enabled()] as const,
    ([id], was) => {
      if (was && was[0] !== id) setList([]);
      void readNow();
    },
  );
  // Keyed on the id alone: one listener for as long as the same Deliverable is open.
  const heardOf = createMemo(() => (enabled() ? (hubDeliverable(of()) ?? "") : ""));
  createEffect(heardOf, (id) => {
    if (!id) return;
    return onDeliverableChanged(id, () => void readNow());
  });
  onCleanup(() => void (asked = -1));
  return list;
}

// -------------------------------------------------------------------------------------------------------- views

/** The banner a working asset opens with: what it is and the Deliverable it was made for. */
export function WorkingAssetBanner(props: {
  parentName: string;
  hasParent: boolean;
  onOpenParent?: () => void;
}): JSX.Element {
  return (
    <div class="dlv-banner dlv-wa" role="status">
      <span class="dlv-wa-words">
        <span class="dlv-wa-k">{tr("deliverables.assets.one")}</span>
        <Show when={props.hasParent}>
          <span class="dlv-wa-kv">
            <span class="dlv-wa-l">{tr("deliverables.assets.parent")}</span>
            <Show when={props.onOpenParent} fallback={<span class="dlv-wa-v">{props.parentName || tr("deliverables.deliverable")}</span>}>
              <button type="button" class="dlv-link dlv-wa-v" onClick={() => props.onOpenParent?.()}>
                {props.parentName || tr("deliverables.deliverable")}
              </button>
            </Show>
          </span>
        </Show>
      </span>
    </div>
  );
}

/** A Deliverable's working assets, folded into one line until opened: each with Preview. */
export function WorkingAssetsStrip(props: {
  assets: readonly DeliverableRecord[];
  onPreview: (id: string) => void;
  open?: boolean;
}): JSX.Element {
  const [open, setOpen] = createSignal(untrack(() => !!props.open), { ownedWrite: true });
  return (
    <Show when={props.assets.length > 0}>
      <section class="dlv-banner dlv-was" data-open={open() ? "" : undefined} aria-label={stripWords(props.assets.length)}>
        <button type="button" class="dlv-was-h" aria-expanded={open() ? "true" : "false"} onClick={() => setOpen(!open())}>
          <Ic i="i-chev" class="ic dlv-was-chv" />
          <span>{tr("deliverables.assets.workingAssets")}</span>
          <span class="dlv-was-n">({props.assets.length})</span>
        </button>
        <Show when={open()}>
          <ul class="dlv-was-l">
            <For each={props.assets} keyed={(d) => d.id}>
              {(d) => (
                <li class="dlv-was-r">
                  <Ic i={mediaIcon(d().media_type)} class="ic dlv-was-i" />
                  <span class="dlv-was-t">
                    <span class="dlv-was-name" title={d().name}>
                      {d().name}
                    </span>
                    <span class="dlv-was-kind">{mediaWord(d().media_type)}</span>
                  </span>
                  <span class="dlv-was-a">
                    <button type="button" class="dlv-btn" aria-label={tr("deliverables.assets.previewName", { name: d().name })} onClick={() => props.onPreview(d().id)}>
                      {tr("deliverables.deploy.preview")}
                    </button>
                  </span>
                </li>
              )}
            </For>
          </ul>
        </Show>
      </section>
    </Show>
  );
}
