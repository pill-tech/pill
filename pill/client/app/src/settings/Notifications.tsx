// Settings, Notifications (Mobile M5): one page for what notifies the member, on every device of theirs, at
// `#/settings/notifications`; a device's own choices at `…/devices/<device>` and a project's at `…/projects/<project>`.
// The ledger's flat rows only (`LPage`, `LSection`, `LRows`, `LRow`, `LSwitch`, `LChoice`). Every switch and choice
// shows what was chosen at once and keeps it while the hub answers (the copy draws it ahead, `@pill/sync` predict.ts);
// a refusal puts it back and says so.

import { For, Show, createMemo, createRoot, createSignal, runWithOwner } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { useModel } from "../model";
import { hasFeature } from "../features";
import { send, status, useRow, useRows } from "../sync";
import { ASSISTANT_NAME, str } from "../ui";
import { getPlatform } from "../platform";
import type { PermissionState } from "../platform";
import { plainWords } from "../shell/refusals";
import { toast } from "../kit/Toast";
import { Btn } from "../kit/Button";
import { LChoice, LSwitch, uid } from "./Form";
import type { Wrote } from "./Form";
import { LActs, LEmpty, LPage, LRow, LRows, LSection } from "./DetailParts";
import { selfDevice } from "./Devices";
import { projectCanNotify } from "./projectPage";
import type { SettingsGo } from "./Devices";
import {
  ASSISTANT,
  assistantSoundName,
  assistantThroughName,
  badgeSources,
  categoriesFor,
  PRESETS,
  PREVIEWS,
  PROJECT_CATEGORIES,
  SOUNDS,
  PILL_UPDATES,
  UPDATES,
  categorySoundPatch,
  deviceZone,
  fromTri,
  minuteOptions,
  notificationsSays,
  overrideKept,
  overridePatch,
  overrideSays,
  permissionWords,
  prefsOf,
  presetOf,
  presetPatch,
  pushWords,
  quietPatch,
  soundOf,
  triOf,
  withDeviceChoice,
  withDeviceSound,
  withOverride,
} from "./notificationsModel";
import type { BadgeSource, Override, Preset, Prefs, Preview, Quiet, Sound } from "./notificationsModel";
import "../design/notifications.css";

/** Sends a command and says how it went: `true`, or the hub's refusal in plain words. */
async function wrote(name: string, args: Record<string, unknown>): Promise<Wrote> {
  try {
    const a = await send(name, args).answer;
    if (a.ok) return true;
    if (a.rejected?.why === "expect") return "Changed elsewhere. Try again.";
    return plainWords(str((a as { reason?: unknown }).reason), "Not saved") || "Not saved";
  } catch {
    return "Couldn't reach your hub. Try again.";
  }
}
const setPrefs = (patch: Record<string, unknown>) => wrote("member.set_notification_prefs", patch);

/** The signed-in member's own row (never another member's): undefined until it has come. */
function useMe(): () => Row | undefined {
  const mine = useRow("member", () => status()?.member ?? null);
  return () => mine() ?? undefined;
}

/** The member's own devices, signed in still: another member's are none of theirs to set (as `Devices.tsx` keeps them). */
function ownDevices(devices: Row[]): Row[] {
  const me = status()?.member;
  if (!me) return [];
  return devices.filter((d) => !d.revoked && (!str(d.member) || str(d.member) === me));
}

/** The hub takes the choices of updates (`updates`, `updates_in_app`): one from before them refuses a patch with either. */
const updatesOffered = (): boolean => hasFeature("update_controls_v2");
/** The categories this hub takes, the assistant's by its name. */
const categoriesHere = (assistant: string) => categoriesFor(assistant).filter((c) => c.key !== UPDATES || updatesOffered());

/** The assistant's own name, as Home's In-app card says it: the workspace's `assistant_name`, else the app's default. */
const assistantNameOf = (ws: Row | null | undefined): string => str(ws?.assistant_name).trim() || ASSISTANT_NAME;

// What the list of areas and the bar read with no page of the area open: made once, outside any page.
let look: (() => { prefs: Prefs; devices: Row[]; projects: Row[]; assistant: string }) | null = null;
function lookNow() {
  look ??= runWithOwner(null, () =>
    createRoot(() => {
      const me = useMe();
      const devices = useRows("device", () => ({ kind: "device" }));
      const projects = useRows("project", () => ({ kind: "project" }));
      const ws = useRows("workspace", () => ({ kind: "workspace" }));
      return createMemo(() => ({ prefs: prefsOf(me(), deviceZone()), devices: devices(), projects: projects(), assistant: assistantNameOf(ws()[0]) }));
    }),
  )!;
  return look();
}

/** The bar's name for a page of the area: Notifications, a device's name, a project's name, or Not found. */
export function notificationsTitle(path: string[]): string {
  if (!path.length) return "Notifications";
  if (path.length !== 2) return "Not found";
  if (path[0] === "devices") return str(ownDevices(lookNow().devices).find((d) => d.id === path[1])?.name) || "Not found";
  if (path[0] === "projects") return str(lookNow().projects.find((p) => p.id === path[1] && p.state !== "archived")?.name) || "Not found";
  return "Not found";
}

/** What Notifications says on the list of areas: Off, Paused, Quiet hours or On. */
export const notificationsSaysNow = (): string => notificationsSays(lookNow().prefs);

/** What the search of Settings finds in the area. */
export function notificationsIndex(): Array<{ words: string; name: string; path: string[] }> {
  return [
    { name: "Notifications", path: [], words: "notify alerts push badge sounds" },
    { name: "Quiet hours", path: [], words: "do not disturb night sleep schedule" },
    { name: "Send a test", path: [], words: "test notification check" },
    { name: "Badge count", path: [], words: "badge app icon count unread messaging" },
    { name: "Lock-screen previews", path: [], words: "lock screen preview private privacy hide message" },
    // The assistant's own row is found by its name and by "assistant" alike.
    ...(updatesOffered() ? [{ name: "In-app alerts", path: [], words: "pill updates new release version toast banner in-app" }] : []),
    ...categoriesHere(lookNow().assistant).map((c) => ({ name: c.name, path: [], words: c.key === ASSISTANT ? `notify assistant ${c.name} messages ${c.line}` : `notify ${c.line}` })),
    ...ownDevices(lookNow().devices).map((d) => ({ name: str(d.name), path: ["devices", str(d.id)], words: "device notifications push" })),
  ];
}

/** The pages of the area by their path: the area itself, a device's, a project's; any other path is not a page. */
export function NotificationsArea(props: { path: string[]; go: SettingsGo }): JSX.Element {
  const page = () => (props.path.length === 0 ? "index" : props.path.length === 2 && (props.path[0] === "devices" || props.path[0] === "projects") ? props.path.join("/") : "none");
  return (
    <Show when={page() !== "index" ? page() : ""} keyed fallback={<NotificationsPage go={props.go} />}>
      {(k) =>
        k === "none" ? (
          <LPage>
            <LEmpty text="This page isn't here." action={{ label: "Open Notifications", onPress: () => props.go("notifications", []) }} />
          </LPage>
        ) : props.path[0] === "devices" ? (
          <DevicePage id={props.path[1]!} go={props.go} />
        ) : (
          <ProjectPage id={props.path[1]!} go={props.go} />
        )
      }
    </Show>
  );
}

// ------------------------------------------------------------------ the page

const TRI = [
  { value: "default", name: "Default" },
  { value: "on", name: "On" },
  { value: "off", name: "Off" },
];

/** This device's OS permission, asked again on demand. */
function usePermission() {
  const [state, setState] = createSignal<PermissionState | null>(null);
  void getPlatform()
    .push.permission(false)
    .then(setState, () => setState("denied"));
  const ask = async () => setState(await getPlatform().push.permission(true));
  return { state, ask };
}

function NotificationsPage(props: { go: SettingsGo }): JSX.Element {
  const m = useModel();
  const me = useMe();
  // The assistant by its own name, as Home's In-app card names it (the owner's note).
  const assistant = () => assistantNameOf(m.workspace());
  const prefs = createMemo(() => prefsOf(me(), deviceZone()));
  const devices = useRows("device", () => ({ kind: "device", order: [{ field: "name" }] }));
  const self = createMemo(selfDevice);
  const shownDevices = createMemo(() => {
    const list = ownDevices(devices());
    return [...list].sort((a, b) => Number(b.id === self()) - Number(a.id === self()) || str(a.name).localeCompare(str(b.name)));
  });
  const projects = () => m.projects().filter((p) => p.state !== "archived");
  const permission = usePermission();
  const [testing, setTesting] = createSignal(false);
  const test = async () => {
    setTesting(true);
    const w = await wrote("notifications.test", {});
    setTesting(false);
    if (w === true) toast("Test sent to your devices");
    else toast({ text: typeof w === "string" ? w : "Not sent", tone: "fault" });
  };
  const quiet = () => prefs().quiet;
  const setQuiet = (change: Partial<Quiet>) => {
    const patch = quietPatch({ ...quiet(), ...change });
    return patch ? setPrefs(patch) : "Start and end can't be the same time.";
  };
  const projectSays = (p: Row) => (projectCanNotify(p) ? overrideSays(prefs().projects[str(p.id)]) : "Off");
  // Updates has a section of its own, with its in-app switch.
  const listed = () => categoriesFor(assistant()).filter((c) => c.key !== UPDATES);
  return (
    <LPage>
      <LSection name="Delivery">
        <LRows>
          <LSwitch name="Allow notifications" line="On every device you're signed in on." checked={prefs().enabled} disabled={!me()} onChange={(on) => setPrefs({ enabled: on })} />
          <Show when={permission.state()}>
            {(st) => (
              <LRow
                name="On this device"
                line={st() === "denied" ? "Turn them on in your device's settings." : undefined}
                value={permissionWords(st())}
                end={
                  st() === "prompt" ? (
                    <Btn class="nt-allow" onClick={() => void permission.ask()}>
                      Allow
                    </Btn>
                  ) : undefined
                }
              />
            )}
          </Show>
          <LSwitch
            name="Quiet while you're active"
            line="Other devices stay quiet while you use one."
            checked={prefs().suppressElsewhere}
            disabled={!me() || !prefs().enabled}
            onChange={(on) => setPrefs({ suppress_when_focused_elsewhere: on })}
          />
        </LRows>
        <LActs>
          <Btn class="nt-test" disabled={testing() || !prefs().enabled} onClick={() => void test()}>
            {testing() ? "Sending" : "Send a test"}
          </Btn>
        </LActs>
      </LSection>
      <LSection name="What notifies you">
        <LRows>
          <For each={listed()}>
            {(c) => (
              <>
                <LSwitch
                  name={c.name}
                  line={c.line || undefined}
                  checked={prefs().categories[c.key] === true}
                  disabled={!me() || !prefs().enabled}
                  onChange={(on) => setPrefs({ categories: { [c.key]: on } })}
                />
                {/* The assistant's messages carry a sound of their own, chosen right under their switch. */}
                <Show when={c.key === ASSISTANT && prefs().categories[c.key] === true}>
                  <LChoice seg name={assistantSoundName(assistant())} value={soundOf(prefs(), ASSISTANT)} options={SOUNDS} disabled={!me() || !prefs().enabled} onChange={(v) => setPrefs(categorySoundPatch(ASSISTANT, v as Sound, prefs().sound))} />
                </Show>
              </>
            )}
          </For>
        </LRows>
      </LSection>
      <Show when={updatesOffered()}>
        <LSection name={PILL_UPDATES}>
          <LRows>
            <LSwitch name="In-app alerts" checked={prefs().updatesInApp} disabled={!me()} onChange={(on) => setPrefs({ updates_in_app: on })} />
            <LSwitch
              name="Push notifications"
              checked={prefs().categories[UPDATES] === true}
              disabled={!me() || !prefs().enabled}
              onChange={(on) => setPrefs({ categories: { [UPDATES]: on } })}
            />
          </LRows>
        </LSection>
      </Show>
      <LSection name="Badge and previews">
        <LRows>
          <LChoice name="Badge count" value={prefs().badgeSource} options={badgeSources(assistant())} disabled={!me()} onChange={(v) => setPrefs({ badge_source: v as BadgeSource })} />
          <LChoice seg name="Lock-screen previews" value={prefs().preview} options={PREVIEWS} disabled={!me() || !prefs().enabled} onChange={(v) => setPrefs({ preview_privacy: v as Preview })} />
        </LRows>
      </LSection>
      <LSection name="Quiet hours">
        <LRows>
          <LSwitch name="Quiet hours" line={quiet().timezone ? `In ${quiet().timezone.replace(/_/g, " ")}` : undefined} checked={quiet().enabled} disabled={!me() || !prefs().enabled} onChange={(on) => setQuiet({ enabled: on })} />
          <Show when={quiet().enabled}>
            <LChoice name="From" value={String(quiet().start)} options={minuteOptions(quiet().start)} disabled={!prefs().enabled} onChange={(v) => setQuiet({ start: Number(v) })} />
            <LChoice name="Until" value={String(quiet().end)} options={minuteOptions(quiet().end)} disabled={!prefs().enabled} onChange={(v) => setQuiet({ end: Number(v) })} />
            <LSwitch name="Let blocking asks through" checked={quiet().allowBlocking} disabled={!prefs().enabled} onChange={(on) => setQuiet({ allowBlocking: on })} />
            <LSwitch name={assistantThroughName(assistant())} checked={quiet().allowAssistant} disabled={!prefs().enabled} onChange={(on) => setQuiet({ allowAssistant: on })} />
          </Show>
        </LRows>
      </LSection>
      <LSection name="Devices">
        <Show when={shownDevices().length} fallback={<LEmpty text="No devices yet" />}>
          <LRows>
            <For each={shownDevices()}>
              {(d) => (
                <LRow
                  name={str(d.name) || "Device"}
                  line={d.id === self() ? "This device" : undefined}
                  value={overrideSays(prefs().devices[str(d.id)], prefs().categories[UPDATES])}
                  detailKey={`notify-device:${str(d.id)}`}
                  onOpen={() => props.go("notifications", ["devices", str(d.id)])}
                />
              )}
            </For>
          </LRows>
        </Show>
      </LSection>
      <LSection name="Projects">
        <Show when={projects().length} fallback={<LEmpty text="No projects yet" />}>
          <LRows>
            <For each={projects()}>
              {(p) => <LRow name={str(p.name)} value={projectSays(p)} detailKey={`notify-project:${str(p.id)}`} onOpen={() => props.go("notifications", ["projects", str(p.id)])} />}
            </For>
          </LRows>
        </Show>
      </LSection>
    </LPage>
  );
}

// ------------------------------------------------------------------ overrides

/** Lets a saved override go, saying so if the hub refuses. */
const resetOverride = (field: "device_overrides" | "project_overrides", id: string) =>
  void setPrefs({ [field]: { [id]: null } }).then((w) => w !== true && toast({ text: typeof w === "string" ? w : "Not saved", tone: "fault" }));

/** "Default (On)": the three ways' first, saying what the member's own choice is, so they read plainly. */
const tri = (inherit: boolean) => TRI.map((o) => (o.value === "default" ? { value: "default", name: inherit ? "Default (On)" : "Default (Off)" } : o));
/** A choice of a device's that may follow the member's: "Default (Inbox + Pill-E)", then each of its own. */
const followOr = <T extends string>(list: ReadonlyArray<{ value: T; name: string }>, member: T) => [{ value: "default", name: `Default (${list.find((o) => o.value === member)?.name ?? ""})` }, ...list];

/**
 * The choices one device or one project makes for itself: on or off, then each category (a project never Home's own
 * In-app assistant); a device also its sound, the assistant's sound, its badge and its lock screen. And a way back to
 * none.
 */
function Overrides(props: { field: "device_overrides" | "project_overrides"; id: string; over: Override | undefined; prefs: Prefs; what: string; assistant: string; disabled?: boolean }): JSX.Element {
  const device = () => props.field === "device_overrides";
  const save = (next: Override) => setPrefs(overridePatch(props.field, props.id, next));
  const set = (key: string | null, v: string) => save(withOverride(props.over, key, fromTri(v)));
  const categories = () => (device() ? categoriesHere(props.assistant) : PROJECT_CATEGORIES);
  return (
    <>
      <LSection name={props.what}>
        <LRows>
          <LChoice name="Notifications" value={triOf(props.over?.enabled)} options={tri(props.prefs.enabled)} disabled={props.disabled} onChange={(v) => set(null, v)} />
          <Show when={device()}>
            <LChoice
              name="Badge count"
              value={props.over?.badgeSource ?? "default"}
              options={followOr(badgeSources(props.assistant), props.prefs.badgeSource)}
              disabled={props.disabled}
              onChange={(v) => save(withDeviceChoice(props.over, "badgeSource", v === "default" ? undefined : (v as BadgeSource)))}
            />
            <LChoice
              name="Lock-screen previews"
              value={props.over?.preview ?? "default"}
              options={followOr(PREVIEWS, props.prefs.preview)}
              disabled={props.disabled}
              onChange={(v) => save(withDeviceChoice(props.over, "preview", v === "default" ? undefined : (v as Preview)))}
            />
            <LChoice
              name="Sound"
              value={props.over?.sound ?? "follow"}
              options={[{ value: "follow", name: `Default (${SOUNDS.find((o) => o.value === props.prefs.sound)?.name ?? ""})` }, ...SOUNDS]}
              disabled={props.disabled}
              onChange={(v) => save(withDeviceChoice(props.over, "sound", v === "follow" ? undefined : (v as Sound)))}
            />
          </Show>
        </LRows>
      </LSection>
      <Show when={props.over?.enabled !== false}>
        <LSection name="What notifies you">
          <LRows>
            <For each={categories()}>
              {(c) => (
                <>
                  <LChoice name={c.name} value={triOf(props.over?.categories[c.key])} options={tri(props.prefs.categories[c.key] === true)} disabled={props.disabled} onChange={(v) => set(c.key, v)} />
                  <Show when={device() && c.key === ASSISTANT && (props.over?.categories[c.key] ?? props.prefs.categories[c.key]) !== false}>
                    <LChoice
                      name={assistantSoundName(props.assistant)}
                      value={props.over?.sounds?.[ASSISTANT] ?? "follow"}
                      options={[{ value: "follow", name: `Default (${SOUNDS.find((o) => o.value === (props.over?.sound ?? soundOf(props.prefs, ASSISTANT)))?.name ?? ""})` }, ...SOUNDS]}
                      disabled={props.disabled}
                      onChange={(v) => save(withDeviceSound(props.over, ASSISTANT, v === "follow" ? undefined : (v as Sound)))}
                    />
                  </Show>
                </>
              )}
            </For>
          </LRows>
        </LSection>
      </Show>
      <Show when={overrideKept(props.over)}>
        <LActs>
          <Btn class="nt-reset" disabled={props.disabled} onClick={() => resetOverride(props.field, props.id)}>
            Reset to default
          </Btn>
        </LActs>
      </Show>
    </>
  );
}

/**
 * A device's one-tap presets: Standard (its choices let go), Messaging mode, Quiet. The one its choices are now is
 * pressed; choices of its own read Custom. A press sets them whole, drawn at once.
 */
function Presets(props: { id: string; over: Override | undefined; memberUpdates: boolean; disabled?: boolean }): JSX.Element {
  const id = uid("nt-pre");
  const [busy, setBusy] = createSignal<Preset | null>(null);
  const saved = () => presetOf(props.over, props.memberUpdates);
  const now = () => busy() ?? saved();
  const pick = async (p: Preset) => {
    if (busy() || p === saved()) return;
    setBusy(p);
    const w = await setPrefs(presetPatch(props.id, p, updatesOffered()));
    setBusy(null);
    if (w !== true) toast({ text: typeof w === "string" ? w : "Not saved", tone: "fault" });
  };
  return (
    <LSection name="Preset" id={id} class="nt-presets">
      <LRows>
        <li>
          <div class="us-row nt-pre" role="group" aria-labelledby={id} aria-busy={busy() ? "true" : undefined}>
            <For each={PRESETS}>
              {(o) => (
                <button type="button" class="u-btn nt-chip" aria-pressed={now() === o.value ? "true" : "false"} disabled={props.disabled} onClick={() => void pick(o.value)}>
                  {o.name}
                </button>
              )}
            </For>
            <Show when={now() === null}>
              <span class="u-chip nt-custom">Custom</span>
            </Show>
          </div>
        </li>
      </LRows>
    </LSection>
  );
}

function DevicePage(props: { id: string; go: SettingsGo }): JSX.Element {
  const m = useModel();
  const me = useMe();
  const prefs = createMemo(() => prefsOf(me(), deviceZone()));
  const devices = useRows("device", () => ({ kind: "device" }));
  const device = createMemo(() => ownDevices(devices()).find((d) => d.id === props.id));
  const self = createMemo(selfDevice);
  const isSelf = () => props.id === self();
  const push = () => (device()?.push as Row | null | undefined) ?? null;
  const [clearing, setClearing] = createSignal(false);
  const clear = async () => {
    setClearing(true);
    const w = await wrote("device.set_push_meta", { device: props.id, clear: true });
    setClearing(false);
    if (w !== true) toast({ text: typeof w === "string" ? w : "Not cleared", tone: "fault" });
  };
  return (
    <Show when={device()} fallback={<LEmpty text="This device isn't signed in any more." />}>
      <LPage>
        <LSection name="Push">
          <LRows>
            <LRow name="When Pill is closed" value={pushWords(push())} line={push()?.provider ? (push()!.provider === "apns" ? "Apple Push" : "Firebase Cloud Messaging") : "Notifications reach it while Pill is open."} />
            <Show when={push()?.provider}>
              <LSwitch name="Push notifications" checked={push()!.enabled !== false} onChange={(on) => wrote("device.set_push_meta", { device: props.id, enabled: on })} />
            </Show>
          </LRows>
          {/* Not for this device: it registers again each time it opens. "Notifications" set to Off below lets it go. */}
          <Show when={push()?.provider && !isSelf()}>
            <LActs>
              <Btn class="nt-clear" disabled={clearing()} onClick={() => void clear()}>
                {clearing() ? "Clearing" : "Clear push registration"}
              </Btn>
            </LActs>
          </Show>
        </LSection>
        <Presets id={props.id} over={prefs().devices[props.id]} memberUpdates={prefs().categories[UPDATES] === true} disabled={!me()} />
        <Overrides field="device_overrides" id={props.id} over={prefs().devices[props.id]} prefs={prefs()} what={isSelf() ? "On this device" : `On ${str(device()?.name) || "this device"}`} assistant={assistantNameOf(m.workspace())} disabled={!me()} />
      </LPage>
    </Show>
  );
}

function ProjectPage(props: { id: string; go: SettingsGo }): JSX.Element {
  const m = useModel();
  const me = useMe();
  const prefs = createMemo(() => prefsOf(me(), deviceZone()));
  const project = createMemo(() => m.projects().find((p) => p.id === props.id && p.state !== "archived"));
  const canNotify = () => projectCanNotify(project());
  // Off for the project: its overrides would change nothing, so none is shown (as Project settings hides Allow agent
  // pings); only a way to let saved ones go.
  return (
    <Show when={project()} fallback={<LEmpty text="This project is gone." />}>
      <LPage>
        <Show
          when={canNotify()}
          fallback={
            <>
              <LSection name="Off for this project">
                <LEmpty text="This project can't notify you. Questions still appear in your Inbox." action={{ label: "Open project settings", onPress: () => props.go("projects", [props.id]) }} />
              </LSection>
              <Show when={overrideKept(prefs().projects[props.id])}>
                <LActs>
                  <Btn class="nt-reset" disabled={!me()} onClick={() => resetOverride("project_overrides", props.id)}>
                    Reset saved overrides
                  </Btn>
                </LActs>
              </Show>
            </>
          }
        >
          <Overrides field="project_overrides" id={props.id} over={prefs().projects[props.id]} prefs={prefs()} what="In this project" assistant={assistantNameOf(m.workspace())} disabled={!me()} />
        </Show>
      </LPage>
    </Show>
  );
}
