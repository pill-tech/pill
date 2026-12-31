// Settings, Notifications (Mobile M5): one page for what notifies the member, on every device of theirs, at
// `#/settings/notifications`; a device's own choices at `…/devices/<device>` and a project's at `…/projects/<project>`.
// In-app toasts and pushes (the system's own) are tuned apart, for the member and for each device: a Push | In-app
// switcher over the categories, and each way's own switch.
// On a hub that does not offer that (`notification_channels`: a Stable one, or one from before it) there is one list and
// no switcher, and only what every hub reads is written (`channelsApart`).
// The ledger's flat rows only (`LPage`, `LSection`, `LRows`, `LRow`, `LSwitch`, `LChoice`). Every switch and choice
// shows what was chosen at once and keeps it while the hub answers (the copy draws it ahead, `@pill/sync` predict.ts);
// a refusal puts it back and says so.

import { For, Show, createMemo, createRoot, createSignal, runWithOwner } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { hasFeature, hasFeatureIn } from "../features";
import { useModel } from "../model";
import { send, status, the, useRow, useRows } from "../sync";
import { ASSISTANT_NAME, str } from "../ui";
import { getPlatform } from "../platform";
import type { PermissionState } from "../platform";
import { refreshPushRegistration } from "../shell/pushRegistration";
import { plainWords } from "../shell/refusals";
import { toast } from "../kit/Toast";
import { Btn } from "../kit/Button";
import { Seg } from "../kit/Field";
import { LChoice, LSwitch, LWords, uid } from "./Form";
import type { Wrote } from "./Form";
import { LActs, LEmpty, LPage, LRow, LRows, LSection } from "./DetailParts";
import { deviceLineOf, selfDevice, sortDevices } from "./deviceState";
import { useSecond } from "./Overlay";
import { channelsApart, offersKnown, prefsHere } from "./channelsApart";
import { projectCanNotify } from "./projectPage";
import type { SettingsGo } from "./Devices";
import {
  ASSISTANT,
  CHANNELS,
  CHANNEL_HINTS,
  CHANNEL_LINES,
  assistantSoundName,
  assistantThroughName,
  badgeSources,
  categoriesFor,
  PILL_UPDATES,
  UPDATES,
  PRESETS,
  PREVIEWS,
  PROJECT_CATEGORIES,
  SOUNDS,
  categoryOnFor,
  categorySoundPatch,
  channelOnFor,
  channelSwitchPatch,
  deviceCategory,
  memberCategoryPatch,
  minuteOptions,
  notificationsSays,
  overrideKept,
  overridePatch,
  overrideSays,
  permissionWords,
  onCount,
  presetOf,
  presetPatch,
  projectCategoryOn,
  pushWords,
  quietPatch,
  registrationOff,
  soundOf,
  withDeviceChoice,
  withChannel,
  withDeviceSound,
  withOverride,
} from "./notificationsModel";
import type { BadgeSource, ChannelKey, Override, Preset, Prefs, Preview, Quiet, Sound } from "./notificationsModel";
import { notFound } from "./shared";
import { said } from "./findWords";
import "../i18n/catalogs/en/fleet";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import "../design/notifications.css";

/** Sends a command and says how it went: `true`, or the hub's refusal in plain words. */
async function wrote(name: string, args: Record<string, unknown>): Promise<Wrote> {
  try {
    const a = await send(name, args).answer;
    if (a.ok) return true;
    if (a.rejected?.why === "expect") return t("settingsInline.settings.changedElsewhereTryAgain");
    return plainWords(str((a as { reason?: unknown }).reason), t("settingsInline.settings.notSaved")) || t("settingsInline.settings.notSaved");
  } catch {
    return t("settingsInline.settings.couldntReachHubTryAgain");
  }
}
const setPrefs = (patch: Record<string, unknown>) => wrote("member.set_notification_prefs", patch);

/**
 * `setPrefs` for a patch that may name a way (`in_app`, `push`): sent only to a hub that offers them apart. Any other,
 * which would weigh the choice for nothing or refuse it, is sent nothing.
 */
async function setApart(patch: Record<string, unknown>): Promise<Wrote> {
  return hasFeatureIn(the().status, "notification_channels") ? setPrefs(patch) : t("settingsInline.settings.notSavedTryAgain");
}
/** The hub takes the choices of updates (`updates`, `updates_in_app`): one from before them refuses a patch with either. */
const updatesOffered = (): boolean => hasFeature("update_controls_v2");
/** The categories this hub takes, the assistant's by its name. */
const categoriesHere = (assistant: string) => categoriesFor(assistant).filter((c) => c.key !== UPDATES || updatesOffered());
/** Whether the member has a release found pushed to them: what a device that chose nothing for it follows. */
const updatesPushed = (p: Prefs): boolean => categoryOnFor(p, null, null, "push", UPDATES);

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
      return createMemo(() => ({ prefs: prefsHere(me()), devices: devices(), projects: projects(), assistant: assistantNameOf(ws()[0]) }));
    }),
  )!;
  return look();
}

/** The bar's name for a page of the area: Notifications, a device's name, a project's name, or Not found. */
export function notificationsTitle(path: string[]): string {
  if (!path.length) return t("settings.updates.notifications");
  if (path.length !== 2) return notFound();
  if (path[0] === "devices") return str(ownDevices(lookNow().devices).find((d) => d.id === path[1])?.name) || notFound();
  if (path[0] === "projects") return str(lookNow().projects.find((p) => p.id === path[1] && p.state !== "archived")?.name) || notFound();
  return notFound();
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
            <LEmpty text={t("settings.notifications.pageIsntHere")} action={{ label: t("settings.notifications.openNotifications"), onPress: () => props.go("notifications", []) }} />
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

/**
 * The Push | In-app switcher over a list of categories: how many of them (`all`) the way tuned has on ("2 of 9 on", or
 * Off), what that way is, and the two ways. The choice names the way itself, so the words beside it never do.
 */
function ChannelSwitch(props: { value: ChannelKey; onChange: (v: ChannelKey) => void; off: boolean; on: number; all: number }): JSX.Element {
  return (
    <li>
      <div class="us-row nt-segrow nt-ch">
        <LWords name={props.off ? t("settingsInline.advancedWords.off") : t("settings.notifications.countOn", { on: props.on, all: props.all })} line={CHANNEL_HINTS[props.value]} />
        <span class="us-row-e">
          <Seg label={t("settings.notifications.channel")} class="nt-ch-seg" value={props.value} options={CHANNELS} onChange={props.onChange} />
        </span>
      </div>
    </li>
  );
}

/** This device's OS permission, asked again on demand. */
function usePermission() {
  const [state, setState] = createSignal<PermissionState | null>(null);
  void getPlatform()
    .push.permission(false)
    .then(setState, () => setState("denied"));
  const ask = async () => {
    const now = await getPlatform().push.permission(true);
    setState(now);
    if (now === "granted") refreshPushRegistration();
  };
  return { state, ask };
}

function NotificationsPage(props: { go: SettingsGo }): JSX.Element {
  const m = useModel();
  const me = useMe();
  // The assistant by its own name, as Home's In-app card names it (the owner's note).
  const assistant = () => assistantNameOf(m.workspace());
  const prefs = createMemo(() => prefsHere(me()));
  const devices = useRows("device", () => ({ kind: "device", order: [{ field: "name" }] }));
  const self = createMemo(selfDevice);
  // In the order Devices lists them, and told apart as they are there.
  const activityKept = () => hasFeature("device_last_active");
  const shownDevices = createMemo(() => sortDevices(ownDevices(devices()), self(), activityKept()));
  const now = useSecond();
  const projects = () => m.projects().filter((p) => p.state !== "archived");
  const permission = usePermission();
  const [testing, setTesting] = createSignal(false);
  const test = async () => {
    setTesting(true);
    const w = await wrote("notifications.test", {});
    setTesting(false);
    if (w === true) toast(t("settings.notifications.testSentDevices"));
    else toast({ text: typeof w === "string" ? w : t("settings.notifications.notSent"), tone: "fault" });
  };
  const quiet = () => prefs().quiet;
  const setQuiet = (change: Partial<Quiet>) => {
    const patch = quietPatch({ ...quiet(), ...change });
    return patch ? setPrefs(patch) : t("settings.updates.startEndCantSameTime");
  };
  const projectSays = (p: Row) => (projectCanNotify(p) ? overrideSays(prefs().projects[str(p.id)]) : t("settingsInline.advancedWords.off"));
  const deviceSays = (d: Row) => overrideSays(prefs().devices[str(d.id)], updatesPushed(prefs()), d.push as Row | null | undefined, channelsApart()) || t("fleet.notificationsModel.standard");
  // Updates has a section of its own, with its in-app switch.
  const listed = () => categoriesFor(assistant()).filter((c) => c.key !== UPDATES);
  // The way tuned under What notifies you: Push first, as the record's defaults were.
  const [tuning, setTuning] = createSignal<ChannelKey>("push");
  const apart = createMemo(channelsApart);
  // The one list both ways share is a push's as it reads (the record's defaults as before).
  const ch = (): ChannelKey => (apart() ? tuning() : "push");
  const chOn = () => channelOnFor(prefs(), null, ch());
  const pushOn = () => channelOnFor(prefs(), null, "push");
  // A choice of the member's own for the way tuned, or for both where the hub does not tune them apart.
  const setCategory = (way: ChannelKey, key: string, on: boolean) => (apart() ? setApart : setPrefs)(memberCategoryPatch(apart(), way, key, on));
  const selfRow = createMemo(() => shownDevices().find((d) => d.id === self()));
  return (
    <LPage>
      <LSection find="Delivery" name={t("settings.notifications.delivery")} class="nt-list">
        <LRows>
          <LSwitch find="Allow notifications" name={t("settings.notifications.allowNotifications")} line={t("settings.notifications.everyDeviceYoureSigned")} checked={prefs().enabled} disabled={!me()} onChange={(on) => setPrefs({ enabled: on })} />
          <Show when={apart()}>
            <LSwitch find="In-app notifications" name={t("settings.notifications.inAppNotifications")} line={CHANNEL_LINES.in_app} checked={channelOnFor(prefs(), null, "in_app")} disabled={!me() || !prefs().enabled} onChange={(on) => setApart(channelSwitchPatch("in_app", on))} />
            <LSwitch find="Push notifications" name={t("settings.notifications.pushNotifications")} line={CHANNEL_LINES.push} checked={pushOn()} disabled={!me() || !prefs().enabled} onChange={(on) => setApart(channelSwitchPatch("push", on))} />
          </Show>
          <Show when={selfRow()}>
            {(d) => (
              <LRow
                find="On this device" name={t("settings.notifications.device")}
                line={str(d().name) || undefined}
                value={deviceSays(d())}
                detailKey={`notify-device:${str(d().id)}`}
                onOpen={() => props.go("notifications", ["devices", str(d().id)])}
              />
            )}
          </Show>
          <Show when={permission.state()}>
            {(st) => (
              <LRow
                find="System permission" name={t("settings.notifications.systemPermission")}
                line={st() === "denied" ? t("settings.notifications.turnThemDevicesSettings") : undefined}
                value={permissionWords(st())}
                end={
                  st() === "prompt" ? (
                    <Btn class="nt-allow" onClick={() => void permission.ask()}>
                      {t("settingsInline.places.allow3")}
                    </Btn>
                  ) : undefined
                }
              />
            )}
          </Show>
          <LSwitch
            find="Quiet while you're active" name={t("settings.notifications.quietWhileYoureActive")}
            line={t("settings.notifications.otherDevicesStayQuietWhile")}
            checked={prefs().suppressElsewhere}
            disabled={!me() || !prefs().enabled}
            onChange={(on) => setPrefs({ suppress_when_focused_elsewhere: on })}
          />
        </LRows>
        <LActs>
          <Btn class="nt-test" disabled={testing() || !prefs().enabled} onClick={() => void test()}>
            {testing() ? t("settings.notifications.sending") : t("settings.notifications.sendTest")}
          </Btn>
        </LActs>
      </LSection>
      <LSection find="What notifies you" name={t("settings.notifications.whatNotifies")} class="nt-list">
        <LRows>
          <Show when={apart()}>
            <ChannelSwitch value={ch()} onChange={setTuning} off={!prefs().enabled || !chOn()} on={onCount(prefs(), null, ch(), listed())} all={listed().length} />
          </Show>
          <For each={listed()}>
            {(c) => (
              <>
                <LSwitch
                  name={c.name}
                  line={c.line || undefined}
                  checked={categoryOnFor(prefs(), null, null, ch(), c.key)}
                  disabled={!me() || !prefs().enabled || !chOn()}
                  onChange={(on) => setCategory(ch(), c.key, on)}
                />
                {/* The assistant's messages carry a sound of their own, chosen right under their switch (a push's). */}
                <Show when={c.key === ASSISTANT && ch() === "push" && categoryOnFor(prefs(), null, null, "push", c.key)}>
                  <LChoice seg name={assistantSoundName(assistant())} value={soundOf(prefs(), ASSISTANT)} options={SOUNDS} disabled={!me() || !prefs().enabled || !chOn()} onChange={(v) => setPrefs(categorySoundPatch(ASSISTANT, v as Sound, prefs().sound))} />
                </Show>
              </>
            )}
          </For>
        </LRows>
      </LSection>
      <Show when={updatesOffered()}>
        <LSection find={PILL_UPDATES} name={said(PILL_UPDATES)} class="nt-list">
          <LRows>
            <LSwitch find="In-app alerts" name={t("settings.notifications.appAlerts")} checked={prefs().updatesInApp} disabled={!me()} onChange={(on) => setPrefs({ updates_in_app: on })} />
            <LSwitch
              find="Push notifications" name={t("settings.notifications.pushNotifications")}
              checked={updatesPushed(prefs())}
              disabled={!me() || !prefs().enabled || !pushOn()}
              onChange={(on) => setCategory("push", UPDATES, on)}
            />
          </LRows>
        </LSection>
      </Show>
      <LSection find="Devices" name={t("settingsInline.devices.devices2")}>
        <Show when={shownDevices().length} fallback={<LEmpty text={t("settings.devices.noDevicesYet")} />}>
          <LRows>
            <For each={shownDevices()} keyed={(d) => str(d.id)}>
              {(d) => (
                <LRow
                  find={str(d().name) || "Device"} name={str(d().name) || t("settings.devices.device2")}
                  line={deviceLineOf(d(), d().id === self(), now(), activityKept()) || undefined}
                  value={deviceSays(d())}
                  detailKey={`notify-device:${str(d().id)}`}
                  onOpen={() => props.go("notifications", ["devices", str(d().id)])}
                />
              )}
            </For>
          </LRows>
        </Show>
      </LSection>
      <LSection find="Badge and previews" name={t("settings.notifications.badgePreviews")} class="nt-list">
        <LRows>
          <LChoice find="Badge count" name={t("settings.notifications.badgeCount")} value={prefs().badgeSource} options={badgeSources(assistant())} disabled={!me()} onChange={(v) => setPrefs({ badge_source: v as BadgeSource })} />
          <LChoice seg find="Lock-screen previews" name={t("settings.notifications.lockScreenPreviews")} value={prefs().preview} options={PREVIEWS} disabled={!me() || !prefs().enabled} onChange={(v) => setPrefs({ preview_privacy: v as Preview })} />
        </LRows>
      </LSection>
      <LSection find="Quiet hours" name={t("settings.notifications.quietHours")} class="nt-list">
        <LRows>
          <LSwitch find="Quiet hours" name={t("settings.notifications.quietHours")} line={quiet().timezone ? t("settings.notifications.in", { timezone: quiet().timezone.replace(/_/g, " ") }) : undefined} checked={quiet().enabled} disabled={!me() || !prefs().enabled} onChange={(on) => setQuiet({ enabled: on })} />
          <Show when={quiet().enabled}>
            <LChoice find="From" name={t("settings.updates.from")} value={String(quiet().start)} options={minuteOptions(quiet().start)} disabled={!prefs().enabled} onChange={(v) => setQuiet({ start: Number(v) })} />
            <LChoice find="Until" name={t("settings.updates.until")} value={String(quiet().end)} options={minuteOptions(quiet().end)} disabled={!prefs().enabled} onChange={(v) => setQuiet({ end: Number(v) })} />
            <LSwitch find="Let blocking asks through" name={t("settings.notifications.letBlockingAsksThrough")} checked={quiet().allowBlocking} disabled={!prefs().enabled} onChange={(on) => setQuiet({ allowBlocking: on })} />
            <LSwitch name={assistantThroughName(assistant())} checked={quiet().allowAssistant} disabled={!prefs().enabled} onChange={(on) => setQuiet({ allowAssistant: on })} />
          </Show>
        </LRows>
      </LSection>
      <LSection find="Projects" name={t("settingsInline.settings.projects")}>
        <Show when={projects().length} fallback={<LEmpty text={t("settings.notifications.noProjectsYet")} />}>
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

/** Lets a project's saved choices go, saying so if the hub refuses (a device's go with its preset, Standard). */
const resetOverride = (field: "project_overrides", id: string) =>
  void setPrefs({ [field]: { [id]: null } }).then((w) => w !== true && toast({ text: typeof w === "string" ? w : t("settingsInline.settings.notSaved"), tone: "fault" }));

/**
 * A device's page or a project's with Allow notifications off: nothing reaches the member whatever is chosen there (the
 * hub weighs that switch first), so none of its switches is drawn, to read On and let nothing through: the one that
 * holds everything back is here instead, the member's own, and turned on brings back what was chosen here.
 */
function AllOff(): JSX.Element {
  const allow = async (on: boolean): Promise<Wrote> => {
    const w = await setPrefs({ enabled: on });
    // The switch is gone with the press: the page's name takes the keyboard, unless something else has it.
    if (w === true && document.activeElement === document.body) document.getElementById("us-t")?.focus({ preventScroll: true });
    return w;
  };
  return (
    <LSection find="On every device" name={t("settings.notifications.everyDevice")}>
      <LRows>
        <LSwitch find="Allow notifications" name={t("settings.notifications.allowNotifications")} checked={false} onChange={allow} />
      </LRows>
    </LSection>
  );
}

/**
 * The choices one project makes for itself: on or off, then each category (never Home's own In-app assistant). Each
 * switch shows what reaches the member from the project now; a press saves that choice as the project's own.
 */
function Overrides(props: { field: "project_overrides"; id: string; over: Override | undefined; prefs: Prefs; what: string; disabled?: boolean }): JSX.Element {
  const save = (next: Override) => setPrefs(overridePatch(props.field, props.id, next));
  const set = (key: string | null, on: boolean) => save(withOverride(props.over, key, on));
  return (
    <>
      <LSection name={props.what}>
        <LRows>
          <LSwitch find="Notifications" name={t("settings.updates.notifications")} checked={props.over?.enabled ?? props.prefs.enabled} disabled={props.disabled} onChange={(on) => set(null, on)} />
        </LRows>
      </LSection>
      <Show when={props.over?.enabled !== false}>
        <LSection find="What notifies you" name={t("settings.notifications.whatNotifies")} class="nt-list">
          <LRows>
            <For each={PROJECT_CATEGORIES}>
              {(c) => (
                <LSwitch
                  name={c.name}
                  checked={projectCategoryOn(props.prefs, props.id, c.key)}
                  disabled={props.disabled}
                  onChange={(on) => set(c.key, on)}
                />
              )}
            </For>
          </LRows>
        </LSection>
      </Show>
    </>
  );
}

/**
 * A device's one-tap presets: Standard (its choices let go), Messaging mode, Quiet, Off. The one its choices are now is
 * pressed; choices of its own read Custom beside the section's name, never as one more thing to press. A press sets
 * them whole, drawn at once.
 */
function Presets(props: { id: string; over: Override | undefined; memberUpdates: boolean; legacyOff?: boolean; disabled?: boolean }): JSX.Element {
  const id = uid("nt-pre");
  const [busy, setBusy] = createSignal<Preset | null>(null);
  const saved = () => presetOf(props.over, props.memberUpdates);
  const now = () => busy() ?? saved();
  const pick = async (p: Preset) => {
    // The preset already chosen, pressed again, still switches a registration's own push back on (Off reaches nothing either way).
    if (busy() || (p === saved() && !(p !== "off" && props.legacyOff))) return;
    setBusy(p);
    // A registration switched off on its own (before the two ways were apart) is switched back on first, so a preset
    // that reaches the device is never drawn over pushes still off; refused, nothing else is written.
    const on = p !== "off" && props.legacyOff ? await wrote("device.set_push_meta", { device: props.id, enabled: true }) : true;
    const w = on === true ? await setPrefs(presetPatch(props.id, p, updatesOffered())) : on;
    setBusy(null);
    if (w !== true) toast({ text: typeof w === "string" ? w : t("settingsInline.settings.notSaved"), tone: "fault" });
  };
  return (
    <LSection
      find="Preset" name={t("settings.notifications.preset")}
      id={id}
      class="nt-presets"
      note={
        <Show when={now() === null}>
          <span class="u-chip nt-custom">{t("settingsInline.settings.custom2")}</span>
        </Show>
      }
    >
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
          </div>
        </li>
      </LRows>
    </LSection>
  );
}

/**
 * A device's own page: its preset; each way it is reached (in-app, push) with its own switch; a push's badge, lock
 * screen and sound; the categories for the way tuned; and its push registration. Every switch and choice shows what
 * the device does now (the member's own until it chooses); a press saves it as the device's. The preset Standard is
 * the way back to none. On a hub that does not tune the two ways apart: its registration's own Push switch (with one
 * registered), and one list of categories for both.
 */
function DevicePage(props: { id: string; go: SettingsGo }): JSX.Element {
  const m = useModel();
  const me = useMe();
  const prefs = createMemo(() => prefsHere(me()));
  const devices = useRows("device", () => ({ kind: "device" }));
  const device = createMemo(() => ownDevices(devices()).find((d) => d.id === props.id));
  const self = createMemo(selfDevice);
  const isSelf = () => props.id === self();
  const assistant = () => assistantNameOf(m.workspace());
  const push = () => (device()?.push as Row | null | undefined) ?? null;
  const over = () => prefs().devices[props.id];
  const apart = createMemo(channelsApart);
  // Nothing on the page is pressed before the hub has said what it offers, and its choices are never sent then.
  const ready = () => !!me() && offersKnown();
  const save = async (next: Override): Promise<Wrote> => (offersKnown() ? (apart() ? setApart : setPrefs)(overridePatch("device_overrides", props.id, next)) : t("settingsInline.settings.notSavedTryAgain"));
  // The device's switch off (Off): nothing below matters, only the presets and the way back.
  const off = () => !prefs().enabled || over()?.enabled === false;
  // A registration switched off on its own (set before the two ways were apart) reads as Push off.
  const legacyOff = () => registrationOff(push());
  // It holds every push back, so a choice over it saying on (a stale one, another client's) never reads On.
  const pushOn = () => !legacyOff() && channelOnFor(prefs(), props.id, "push");
  const chOn = (ch: ChannelKey) => !off() && (ch === "push" ? pushOn() : channelOnFor(prefs(), props.id, "in_app"));
  const setChannel = async (ch: ChannelKey, on: boolean): Promise<Wrote> => {
    if (!apart()) return wrote("device.set_push_meta", { device: props.id, enabled: on });
    // One Push control: on turns the registration's own switch back on too, first, so the choices never read on ahead
    // of it; refused, they are left as they were.
    if (ch === "push" && on && legacyOff()) {
      const meta = await wrote("device.set_push_meta", { device: props.id, enabled: true });
      // The hub came back not tuning the ways apart: its own switch is all there is.
      if (meta !== true || !apart()) return meta;
    }
    return save(withChannel(over(), ch, null, on));
  };
  const [picked, setPicked] = createSignal<ChannelKey | null>(null);
  // The way tuned: the one picked, else Push while it reaches the device, else In-app.
  const ch = (): ChannelKey => (apart() ? (picked() ?? (chOn("push") || !chOn("in_app") ? "push" : "in_app")) : "push");
  // A release is pushed alone: the open app says one by a switch of its own (`updates_in_app`).
  const listed = () => categoriesHere(assistant()).filter((c) => c.key !== UPDATES || ch() === "push");
  // Whether the list tuned lets anything through. The one list both ways share reaches the app too, whatever its Push switch is.
  const listOn = () => !apart() || chOn(ch());
  const [clearing, setClearing] = createSignal(false);
  const clear = async () => {
    setClearing(true);
    const w = await wrote("device.set_push_meta", { device: props.id, clear: true });
    setClearing(false);
    if (w !== true) toast({ text: typeof w === "string" ? w : t("settings.notifications.notCleared"), tone: "fault" });
  };
  return (
    <Show when={device()} fallback={<LEmpty text={t("settings.devices.deviceIsntSignedAnyMore")} />}>
      <LPage>
        <Show when={prefs().enabled} fallback={<AllOff />}>
          <Presets id={props.id} over={over()} memberUpdates={updatesPushed(prefs())} legacyOff={apart() && legacyOff()} disabled={!ready()} />
        </Show>
        <Show when={!off()}>
          <LSection name={isSelf() ? t("settings.notifications.device") : t("settings.notifications.on", { name: str(device()?.name) || t("settings.devices.device3") })} class="nt-list">
            <LRows>
              <Show when={apart()}>
                <LSwitch find="In-app notifications" name={t("settings.notifications.inAppNotifications")} checked={chOn("in_app")} disabled={!ready()} onChange={(on) => setChannel("in_app", on)} />
              </Show>
              <Show when={apart() || push()?.provider}>
                <LSwitch find="Push notifications" name={t("settings.notifications.pushNotifications")} checked={chOn("push")} disabled={!ready()} onChange={(on) => setChannel("push", on)} />
              </Show>
              <Show when={!apart() || chOn("push")}>
                <LChoice
                  find="Badge count" name={t("settings.notifications.badgeCount")}
                  value={over()?.badgeSource ?? prefs().badgeSource}
                  options={badgeSources(assistant())}
                  disabled={!ready()}
                  onChange={(v) => save(withDeviceChoice(over(), "badgeSource", v as BadgeSource))}
                />
                <LChoice find="Lock-screen previews" name={t("settings.notifications.lockScreenPreviews")} value={over()?.preview ?? prefs().preview} options={PREVIEWS} disabled={!ready()} onChange={(v) => save(withDeviceChoice(over(), "preview", v as Preview))} />
                <LChoice find="Sound" name={t("settings.notifications.sound")} value={over()?.sound ?? prefs().sound} options={SOUNDS} disabled={!ready()} onChange={(v) => save(withDeviceChoice(over(), "sound", v as Sound))} />
              </Show>
            </LRows>
          </LSection>
          <Show when={!apart() || chOn("push") || chOn("in_app")}>
            <LSection find="What notifies you" name={t("settings.notifications.whatNotifies")} class="nt-list">
              <LRows>
                <Show when={apart()}>
                  <ChannelSwitch value={ch()} onChange={setPicked} off={!chOn(ch())} on={onCount(prefs(), props.id, ch(), listed())} all={listed().length} />
                </Show>
                <For each={listed()}>
                  {(c) => (
                    <>
                      <LSwitch
                        name={c.name}
                        checked={categoryOnFor(prefs(), props.id, null, ch(), c.key)}
                        disabled={!ready() || !listOn()}
                        onChange={(on) => save(deviceCategory(apart(), over(), ch(), c.key, on))}
                      />
                      <Show when={ch() === "push" && c.key === ASSISTANT && categoryOnFor(prefs(), props.id, null, "push", c.key)}>
                        <LChoice
                          name={assistantSoundName(assistant())}
                          value={over()?.sounds?.[ASSISTANT] ?? over()?.sound ?? soundOf(prefs(), ASSISTANT)}
                          options={SOUNDS}
                          disabled={!ready() || !listOn()}
                          onChange={(v) => save(withDeviceSound(over(), ASSISTANT, v as Sound))}
                        />
                      </Show>
                    </>
                  )}
                </For>
              </LRows>
            </LSection>
          </Show>
        </Show>
        <LSection find="Push registration" name={t("settings.notifications.pushRegistration")}>
          <LRows>
            <LRow find="Provider" name={t("settingsInline.places.provider")} value={push()?.provider ? (push()!.provider === "apns" ? "Apple Push" : "Firebase") : pushWords(push())} />
          </LRows>
          {/* Not for this device: it registers again each time it opens. Off above lets its pushes go. */}
          <Show when={push()?.provider && !isSelf()}>
            <LActs>
              <Btn class="nt-clear" disabled={clearing()} onClick={() => void clear()}>
                {clearing() ? t("settings.notifications.clearing") : t("settings.notifications.clearPushRegistration")}
              </Btn>
            </LActs>
          </Show>
        </LSection>
      </LPage>
    </Show>
  );
}

function ProjectPage(props: { id: string; go: SettingsGo }): JSX.Element {
  const m = useModel();
  const me = useMe();
  const prefs = createMemo(() => prefsHere(me()));
  const project = createMemo(() => m.projects().find((p) => p.id === props.id && p.state !== "archived"));
  const canNotify = () => projectCanNotify(project());
  // Off for the project: its own choices would change nothing, so none is shown (as Project settings hides Allow agent
  // pings); only a way to clear saved ones.
  return (
    <Show when={project()} fallback={<LEmpty text={t("settings.notifications.projectGone")} />}>
      <LPage>
        <Show
          when={canNotify()}
          fallback={
            <>
              <LSection find="Off for this project" name={t("settings.notifications.offProject")}>
                <LEmpty text={t("settings.notifications.projectCantNotifyQuestionsStill")} action={{ label: t("settings.notifications.openProjectSettings"), onPress: () => props.go("projects", [props.id]) }} />
              </LSection>
              <Show when={overrideKept(prefs().projects[props.id])}>
                <LActs>
                  <Btn class="nt-reset" disabled={!me()} onClick={() => resetOverride("project_overrides", props.id)}>
                    {t("settings.notifications.clearSavedOverrides")}
                  </Btn>
                </LActs>
              </Show>
            </>
          }
        >
          <Show when={prefs().enabled} fallback={<AllOff />}>
            <Overrides field="project_overrides" id={props.id} over={prefs().projects[props.id]} prefs={prefs()} what={t("settings.notifications.project")} disabled={!me()} />
          </Show>
        </Show>
      </LPage>
    </Show>
  );
}
