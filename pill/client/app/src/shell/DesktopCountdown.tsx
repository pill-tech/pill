// The desktop app restarts by itself into an update that was asked for, half a minute after it is ready
// (`pill/desktop/src/update.rs`): said on every screen of the hub it runs, and called off from any of them by whoever may.
// The app alone counts, and restarts whether or not a screen is open to say so; here the seconds are only read off the
// moment it said (`restart_at`).
//
// Who may call it off sees a window over the page: Cancel, or Restart now. It comes up by itself, so never under a hand
// that types or presses (`whatsNewHeld`): until then, and once it was put away (Escape, a press outside, a pull down),
// a toast says the same, with its Cancel. Neither of those calls anything off: only Cancel does. Anyone else is told by
// the toast alone.

import { Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import "../i18n/catalogs/en/shell";
import { t } from "../i18n/t";
import { plainVersion } from "../fleet/words";
import { Btn, Sheet } from "../kit";
import { dismissToast, isToastOpen, toast, updateToast } from "../kit/Toast";
import { useModel } from "../model";
import { lineOpenedAt, status, useRow, useRowsLoaded } from "../sync";
import { announce } from "./Announcer";
import { COUNTDOWN_MS, HEARD_EVERY_MS, comesAt, quietWatch } from "./desktopCountdownClock";
import { countsDown, standingOf } from "./desktopStanding";
import type { DesktopStanding } from "./desktopStanding";
import { cancelDesktopRestart, desktopStanding, desktopUpdate, maySteer, restartDesktop } from "./Update";
import { whatsNewHeld } from "./whatsNewState";
import { desktopMode } from "./workspace";
import "./DesktopCountdown.css";

export const COUNTDOWN_TOAST = "app-update-countdown";
/** How often the seconds are read off the clock: often enough that none is skipped. */
const LOOK_MS = 250;
/** How long a Restart now that went ahead is given to take Pill with it, before it and Cancel can be pressed again. */
const GOES_MS = 10_000;

const [left, setLeft] = createSignal<number | null>(null, { ownedWrite: true });
/** Whose restart the seconds are of: this window's own app's, or that of the one that runs this hub. */
const [whose, setWhose] = createSignal<DesktopStanding["at"]>("hub", { ownedWrite: true });
/** The whole seconds until the app at `at` restarts by itself; null while it does not. 0: any moment. */
export const restartSeconds = (at: DesktopStanding["at"]): number | null => (whose() === at ? left() : null);
/** "Restarting in 24s", then "Restarting" once it is due. */
export const restartingWords = (s: number): string => (s > 0 ? t("shell.update.restartingInSeconds", { s }) : t("shell.update.restarting"));
/** The same where nothing beside it says what restarts: on another screen, the desktop app, never this one's own. */
const countdownWords = (at: DesktopStanding["at"], s: number): string => (at === "hub" && s > 0 ? t("shell.update.desktopRestartsInSeconds", { s }) : restartingWords(s));

/** Mounted once, in the app's frame. `paused`: the frame is out of reach (the first sync's screen, the App lock). */
export function DesktopCountdownHost(props: { paused: () => boolean }): JSX.Element {
  const m = useModel();
  const me = useRow("member", () => status()?.member ?? null);
  const standing = createMemo(() => {
    // This window's own app goes first: connected to another computer's hub, that hub's app may count down beside it.
    const s = [standingOf(desktopUpdate(), true, null), desktopStanding(m.workspace())].find(countsDown);
    return s && !(s.at === "hub" && status()?.updating) ? s : null;
  });
  /** Which countdown it is: the moment it ends, as the app said it. 0: none. */
  const which = createMemo(() => standing()?.state.restart_at ?? 0);
  const version = createMemo(() => plainVersion(standing()?.state.version));
  const may = createMemo(() => maySteer(standing(), me() as Row | null | undefined));

  // Its end by this device's clock, and from where it was first seen here. `quiet`: since when the hub, caught up with on
  // the line there is, has said that none is to come. A page put away, a device that slept or a line that dropped may
  // have missed one begin: from then on it is heard afresh. Only an update there is can count down.
  const [span, setSpan] = createSignal<{ from: number; to: number } | null>(null, { ownedWrite: true });
  const quiet = quietWatch();
  const caughtUp = () => status()?.sync?.phase === "ready";
  createEffect(
    () => ({ heard: !!m.workspace() && caughtUp(), none: which() === 0 && !!desktopStanding(m.workspace()) }),
    ({ heard, none }) => {
      if (!heard) quiet.lost();
      if (!heard || !none) return;
      const hears = () => quiet.hears(Date.now());
      hears();
      const every = setInterval(hears, HEARD_EVERY_MS);
      return () => clearInterval(every);
    },
  );
  const shown = () => quiet.again(Date.now());
  document.addEventListener("visibilitychange", shown);
  onCleanup(() => document.removeEventListener("visibilitychange", shown));
  createEffect(
    which,
    (at) => {
      const s = untrack(standing);
      if (!at || !s) {
        setSpan(null);
        setLeft(null);
        return;
      }
      setWhose(s.at);
      const from = Date.now();
      const to = comesAt(s, from, quiet.begins(from, lineOpenedAt()));
      quiet.lost();
      setSpan({ from, to });
      const look = () => setLeft(Math.max(0, Math.ceil((to - Date.now()) / 1000)));
      look();
      const every = setInterval(look, LOOK_MS);
      return () => clearInterval(every);
    },
  );

  /** The one called off, or put away, here. */
  const [calledOff, setCalledOff] = createSignal(0, { ownedWrite: true });
  const [putAway, setPutAway] = createSignal(0, { ownedWrite: true });
  const [toastAway, setToastAway] = createSignal(0, { ownedWrite: true });
  const [up, setUp] = createSignal(0, { ownedWrite: true });
  const told = () => which() !== 0 && which() !== calledOff() && !props.paused();
  const open = createMemo(() => told() && may() && up() === which() && putAway() !== which());
  createEffect(
    // Looked at again with each second: a hand that is busy now is not for long.
    () => ({ at: told() && may() && up() !== which() && putAway() !== which() ? which() : 0, second: left() }),
    ({ at }) => void (at && whatsNewHeld() === null && setUp(at)),
  );

  // One of the two at a time: once Restart now is pressed the app checks the build and goes, and a Cancel is too late.
  const [going, setGoing] = createSignal(false, { ownedWrite: true });
  const [cancelling, setCancelling] = createSignal(false, { ownedWrite: true });
  const cancel = async () => {
    const s = untrack(standing);
    if (!s || untrack(going) || untrack(cancelling)) return;
    setCancelling(true);
    // Said to be off only once it is: with no line the countdown stands, and why it was not cancelled is said beside it.
    if (await cancelDesktopRestart(s)) setCalledOff(s.state.restart_at!);
    setCancelling(false);
  };
  const restartNow = async () => {
    const s = untrack(standing);
    if (!s || untrack(going) || untrack(cancelling)) return;
    setGoing(true);
    // Gone ahead, it stays so while the app goes. Still counting after that, the press was lost on its way.
    if (await restartDesktop(s.at)) await new Promise((done) => setTimeout(done, GOES_MS));
    setGoing(false);
  };
  createEffect(which, (at) => void (at || setGoing(false)));

  // The threads it stops: those of the hub that app runs. Another device's hub goes on without this one.
  const running = useRowsLoaded("thread", () => {
    const s = standing();
    return s && (s.at === "hub" || desktopMode() === "local") ? { kind: "thread", where: { state: "running" } } : null;
  });
  const interrupts = () => running.rows().length;

  let said = 0;
  let drawnMay: boolean | null = null;
  createEffect(
    () => ({ at: told() ? which() : 0, words: t("shell.update.restartingToInstall", { version: version() }) }),
    ({ at, words }) => {
      if (!at || at === said) return;
      said = at;
      announce(words);
    },
  );
  createEffect(
    () => ({ at: told() && !open() && toastAway() !== which() ? which() : 0, s: left(), version: version(), may: may(), on: whose() }),
    ({ at, s, version, may, on }) => {
      if (!at || s === null) return dismissToast(COUNTDOWN_TOAST);
      const subtitle = countdownWords(on, s);
      if (isToastOpen(COUNTDOWN_TOAST) && drawnMay === may) return void updateToast(COUNTDOWN_TOAST, { subtitle });
      drawnMay = may;
      toast({
        id: COUNTDOWN_TOAST,
        text: t("shell.update.restartingToInstall", { version }),
        subtitle,
        icon: "i-dl",
        duration: 0,
        silent: true,
        data: { update: "countdown" },
        action: may ? { label: t("common.cancel"), keepOpen: true, run: () => void cancel() } : undefined,
        onDismiss: () => setToastAway(at),
      });
    },
  );
  onCleanup(() => (dismissToast(COUNTDOWN_TOAST), setLeft(null)));

  return (
    <Sheet
      open={open()}
      title={t("shell.update.restartingToInstall", { version: version() })}
      class="dcd"
      // Cancel and Restart now are the only two: no third way out in the corner.
      canClose={() => false}
      // Neither button: a key meant for something else, as this comes up by itself, presses nothing.
      initialFocus=".dcd-b"
      describedBy="dcd-in"
      onClose={() => setPutAway(which())}
      // Another screen of the app opened under it is no answer.
      onAway={() => {}}
      foot={
        <>
          <Btn class="dcd-no" aria-disabled={going() ? "true" : undefined} aria-busy={cancelling() ? "true" : undefined} onClick={() => void cancel()}>
            {t("common.cancel")}
          </Btn>
          {/* Pressed by the app's word alone: the seconds are this device's own reading, and its clock may be ahead. */}
          <Btn kind="pri" class="dcd-go" aria-disabled={going() || cancelling() ? "true" : undefined} aria-busy={going() ? "true" : undefined} onClick={() => void restartNow()}>
            {t(going() ? "shell.update.restarting" : "shell.update.restartNow")}
          </Btn>
        </>
      }
    >
      <div class="dcd-b" tabindex="-1">
        <p class="dcd-r" id="dcd-in">
          <span>{t(left() === 0 ? "shell.update.restarting" : whose() === "hub" ? "shell.update.desktopRestartsIn" : "shell.update.restartingIn")}</span>
          <b class="num" data-seconds>
            {left() ? t("shell.update.seconds", { s: left()! }) : ""}
          </b>
        </p>
        <Show when={span()}>{(s) => <CountdownBar from={s().from} to={s().to} left={left() ?? 0} />}</Show>
        <Show when={interrupts()}>
          <p class="dcd-r">
            <span>{t("shell.update.interrupts")}</span>
            <b data-interrupts>{t(interrupts() === 1 ? "shell.update.runningThreads.one" : "shell.update.runningThreads.many", { n: interrupts() })}</b>
          </p>
        </Show>
      </div>
    </Sheet>
  );
}

/** What is left of it, running out evenly; a step a second where motion is not wanted. */
function CountdownBar(props: { from: number; to: number; left: number }): JSX.Element {
  // Where it stands as it is drawn: from then on the style sheet moves it, never a script each frame.
  const { whole, gone } = untrack(() => {
    const whole = Math.max(COUNTDOWN_MS, props.to - props.from);
    return { whole, gone: whole - Math.max(0, props.to - Date.now()) };
  });
  return (
    <span class="dcd-p" aria-hidden="true">
      <span style={{ "--dcd-all": `${whole}ms`, "--dcd-gone": `${-gone}ms`, "--dcd-left": String(Math.min(1, (props.left * 1000) / whole)) }} />
    </span>
  );
}
