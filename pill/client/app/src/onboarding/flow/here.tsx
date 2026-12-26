// Leaving the Pill this screen is on for another device's, from a screen with a hub behind it: what stops here
// when it goes, the question that says so, and the move itself. The connect screen (`Join.tsx`) asks
// these; with no hub behind it (`Choosing.tsx`) there is nothing to leave.

import { Show, createMemo, createSignal } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Facts } from "../../kit/Row";
import { Confirm } from "../../kit/Sheet";
import { channelNameOf, channelReplies } from "../../settings/channelPlugins";
import { useHubSetup } from "../../shell/hub";
import { selfDevice, signOutThisDevice } from "../../shell/leave";
import { holdHub } from "../../shell/link";
import { changed, desktopWorkspace, inUse, thisWord } from "../../shell/workspace";
import type { LocalUse } from "../../shell/workspace";
import { hubConfig, send, status, useListLoaded, useRows, useRowsLoaded } from "../../sync";
import { shownTheme } from "../../theme";
import { str } from "../../ui";
import { dropDevice } from "../../home/pair";
import type { Config, OwnFault } from "../../home/pair";
import type { Setup } from "../live";
import { leftIt, moveTo } from "./approved";

/** What the connect screen needs of where it stands. */
export interface JoinHost {
  /** The keys of the hub behind this screen, whose own links go nowhere new. */
  keys: () => readonly (string | null | undefined)[];
  /** Asked at the press that changes something, where something here stops: null, and it is not. */
  ask: () => ((p: { open: boolean; onOk: () => void; onCancel: () => void }) => JSX.Element) | null;
  /** The device this screen is now: kept, and Pill opened on it. Null, and the page goes; else why not. */
  open: (got: Config) => Promise<OwnFault | null>;
}

const names = (all: readonly string[]): string => [...new Set(all.filter(Boolean))].join(", ");
const count = (n: number, one: string, many: string): string => `${n} ${n === 1 ? one : many}`;

/** What stops here, as the question lists it: a line for each kind there is, none for the rest. */
export function stopsHere(on: { working: number; routines: number; channels: readonly string[]; devices: readonly string[] }): { k: string; v: string }[] {
  const channels = [...new Set(on.channels.filter(Boolean))];
  const devices = on.devices.filter(Boolean);
  return [
    ...(on.working ? [{ k: "Working now", v: count(on.working, "thread stops", "threads stop") }] : []),
    ...(on.routines ? [{ k: "Routines", v: count(on.routines, "pauses", "pause") }] : []),
    ...(channels.length ? [{ k: "Channels", v: `${names(channels)} ${channels.length === 1 ? "stops" : "stop"} replying` }] : []),
    ...(devices.length ? [{ k: "Other devices", v: `${names(devices)} ${new Set(devices).size === 1 ? "disconnects" : "disconnect"}` }] : []),
  ];
}

/** Signed out of the hub this browser is on: true once that hub said so, by its answer or by ending the line. */
async function left(): Promise<boolean> {
  const device = selfDevice();
  if (!device) return false;
  try {
    return await leftIt(send("device.revoke", { device }).answer, () => !!status()?.signedOut);
  } catch {
    // Refused before it was sent.
    return false;
  }
}

export function useHere(s: Setup): JoinHost & { used: Accessor<boolean> } {
  const hub = useHubSetup();
  const threads = useListLoaded(() => ({ kind: "thread", limit: 1 }));
  const projects = useListLoaded(() => ({ kind: "project", limit: 1 }));
  const devices = useRowsLoaded("device", () => ({ kind: "device" }));
  const running = useRows("thread", () => ({ kind: "thread", where: { state: "running" } }));
  const routines = useRows("routine", () => ({ kind: "routine", where: { state: "on" } }));
  const channels = useRows("channel", () => ({ kind: "channel" }));
  const plugins = useRows("plugin", () => ({ kind: "plugin" }));
  const others = createMemo(() => (devices.loaded() ? s.others() : undefined));
  const used = createMemo(() => inUse({ ready: hub.setup().ready, threads: threads()?.length, projects: projects()?.length, others: others()?.length }));
  // One that is off or still being set up stops nothing.
  const channelNames = () =>
    channels().filter(channelReplies).flatMap((c) => {
      const p = plugins().find((x) => x.id === (c.plugin ?? c.kind));
      return p ? [channelNameOf(p)] : [];
    });
  const rows = createMemo(() => stopsHere({ working: running().length, routines: routines().length, channels: channelNames(), devices: (others() ?? []).map((d) => str(d.name)) }));
  const shell = desktopWorkspace();
  const Ask = (p: { open: boolean; onOk: () => void; onCancel: () => void }): JSX.Element => (
    <Confirm
      open={p.open}
      title={`Connect ${thisWord()} to another device?`}
      lead={shell ? `Pill on ${thisWord()} turns off and keeps everything. Switch back any time in Settings.` : "It signs out here. Pair it again to come back."}
      ok="Connect"
      onOk={p.onOk}
      onCancel={p.onCancel}
    >
      <Show when={shell && rows().length}>
        <div class="ofl-stops">
          <Facts facts={rows()} label="What stops" />
        </div>
      </Show>
    </Confirm>
  );
  const open = async (got: Config): Promise<OwnFault | null> => {
    const ws = desktopWorkspace();
    if (ws) {
      const { token, ...entry } = got;
      const local: LocalUse = used() ? "used" : "unused";
      return (await changed(ws.connect({ entry, token, local, theme: shownTheme() }))).ok ? null : "notSaved";
    }
    // Two devices in one browser would keep the one left behind signed in: it moves only once that is over.
    if (!(await left())) return "notLeft";
    await signOutThisDevice({
      told: true,
      reload: (another) =>
        void moveTo(got, another, {
          hold: holdHub,
          drop: dropDevice,
          reload: () => {
            history.replaceState(null, "", location.pathname + location.search);
            location.reload();
          },
        }),
    });
    return null;
  };
  return { used, keys: () => [hubConfig()?.keys.hub, hubConfig()?.keys.e2e, hubConfig()?.hubKey], ask: () => (used() ? Ask : null), open };
}
