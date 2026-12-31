// The hub's notice of a new device, drawn as the device rather than a sentence about it: what it is called and what it
// runs, how it stands, who paired it and since when, and the way to Settings' Devices. One card for both of a notice's
// screens (Notice Focus, its sheet), and one line for its row in either list, as a notice's file has. All of it is read
// off the device's own row, kept live, through `seenDevice`: whoever paired it chose its name, its system and what it runs
// in. While that row is not here, the notice's own words stand in its place.

import { Show, createMemo } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { hasFeature } from "../features";
import { isMobileDevice } from "../home/pair";
import { go, settingsAt } from "../route";
import { deviceActivityOf, runsOf } from "../settings/deviceState";
import { selfDevice } from "../shell/leave";
import { useRow, useRowsIn } from "../sync";
import { dayClock, fullTime, isoTime } from "../times";
import { Facts, Row as KitRow } from "../kit/Row";
import type { Fact } from "../kit/Row";
import { Ic, str } from "../ui";
import { canSignOut, dismissBlockWords } from "./SignOutNewDevice";
import { noticePreviewParts } from "./mobileInbox";
import { namedAsNow, newDeviceOf, newDeviceState, seenDevice, seenName } from "./newDevice";
import type { NewDeviceBlock } from "./newDevice";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/fleet";
import "../i18n/catalogs/en/inbox";
import "./new-device.css";

/** Whether the hub says who is on the line and when each was last active (`deviceState.ts`, `kept`). */
const activityKept = (): boolean => hasFeature("device_last_active");

/** The device a notice tells of, safe to show (`seenDevice`); null for any other notice, and while its row is not here. */
export function useNewDevice(notice: () => Row | null | undefined): () => Row | null {
  const id = () => newDeviceOf(notice());
  const row = useRow("device", id);
  return createMemo(() => {
    const d = row();
    return d && str(d.id) === id() ? seenDevice(d) : null;
  });
}

/** What a device is called: "Unnamed device" where nothing of its name would be seen. */
const calledOf = (d: Row): string => str(d.name) || t("inbox.notice.unnamedDevice");
/** Its mark, as Settings draws one just paired: a phone or a tablet, else a computer. */
const iconOf = (d: Row): "i-phone" | "i-laptop" => (isMobileDevice(d) ? "i-phone" : "i-laptop");

/** Its row's one line in a list, in place of the notice's sentence: its mark, its name, and what it runs or how it stands. */
export function newDeviceLine(d: Row): { icon: string; name: string; meta: string } {
  const state = newDeviceState(d, selfDevice(), activityKept());
  const meta = state === "signed-out" ? t("inbox.notice.deviceSignedOut") : state === "here" ? t("fleet.deviceState.device") : runsOf(d);
  return { icon: iconOf(d), name: calledOf(d), meta };
}

/**
 * The card. `on`: what it stands on, a page (Notice Focus) or a sheet, so it is a step of tone off either. `onLeave`: before
 * its way to Settings is taken (a sheet closes).
 */
export function NewDeviceCard(props: { notice: Row; device: Row; on: "page" | "sheet"; onLeave?: () => void }): JSX.Element {
  const d = () => props.device;
  const state = () => newDeviceState(d(), selfDevice(), activityKept());
  const stateWords = () => {
    const s = state();
    if (s === "signed-out") return t("inbox.notice.deviceSignedOut");
    if (s === "here") return t("fleet.deviceState.device");
    return s === "active" ? t("fleet.deviceState.activeNow") : t("inbox.notice.deviceSignedIn");
  };
  const member = useRow("member", () => str(d().member) || null);
  const pairedBy = () => seenName(str(member()?.name));
  const at = () => Number(props.notice.at ?? 0) || null;
  // How many are signed in, as Settings counts them: known once every device is here.
  const { rows: devices, loaded } = useRowsIn("device", () => ({ kind: "device" }));
  const signedIn = () => devices().filter((x) => x.revoked !== true).length;
  const facts = createMemo((): Fact[] => {
    const all: Fact[] = [];
    const who = pairedBy();
    if (who)
      all.push({
        k: t("inbox.notice.pairedBy"),
        v: (
          <span class="ndv-who">
            <span class="ndv-av" aria-hidden="true">
              {[...who][0]!.toUpperCase()}
            </span>
            <bdi>{who}</bdi>
          </span>
        ),
      });
    if (at())
      all.push({
        k: t("inbox.notice.firstSignedIn"),
        v: (
          // Its day always said, today's too: read weeks on, and beside the head's own "Just now" or "14:03".
          <time class="num" datetime={isoTime(at())} title={fullTime(at())}>
            <bdi>{dayClock(at(), 0)}</bdi>
          </time>
        ),
      });
    // On the line now, its state says so; else when it last was, where the hub kept it.
    const last = state() === "signed-in" || state() === "signed-out" ? deviceActivityOf(d(), false, Date.now(), activityKept()) : null;
    if (last?.text)
      all.push({
        k: t("inbox.notice.lastActive"),
        v: (
          <span class="num" title={last.title || undefined}>
            <bdi>{last.text}</bdi>
          </span>
        ),
      });
    return all;
  });
  return (
    <section class={`ndv ${props.on === "sheet" ? "u-on-float" : "u-on-panel"}`} data-device={str(d().id)} data-state={state()} aria-label={calledOf(d())}>
      <div class="ndv-h">
        <span class="ndv-i" aria-hidden="true">
          <Ic i={iconOf(d())} class="u-ic" />
        </span>
        <span class="ndv-w">
          <b class="ndv-n">
            <bdi>{calledOf(d())}</bdi>
          </b>
          <Show when={runsOf(d())}>
            {(runs) => (
              <span class="ndv-s">
                <bdi>{runs()}</bdi>
              </span>
            )}
          </Show>
        </span>
        <span class="u-chip ndv-st">{stateWords()}</span>
      </div>
      <Facts facts={facts()} />
      <KitRow
        class="ndv-all"
        name={t("inbox.notice.devices")}
        trail={<Show when={loaded()}>{t("inbox.notice.devicesSignedIn", { n: signedIn() })}</Show>}
        chevron
        onClick={() => {
          props.onLeave?.();
          go(settingsAt("devices"), { via: "jump" });
        }}
      />
    </section>
  );
}

/**
 * Under the card, or the notice's own words: why this screen may not dismiss it (`block`), told apart by a surface of its
 * own; else, where the device can be signed out from here, what to do about one that is not known. `device`: null while the
 * card is not drawn, whose place the notice's words hold, that among them. Renamed since it signed in, it is said by the
 * notice's own words, which name it as it was: a device never takes the name it came in by out of its notice.
 */
export function NewDeviceNote(props: { notice: Row; device: Row | null; block: NewDeviceBlock | null; past: boolean }): JSX.Element {
  const renamed = () => {
    const d = props.device;
    const said = noticePreviewParts(str(props.notice.text)).preview;
    return d && said && !namedAsNow(said, d) ? said : "";
  };
  const advice = () => renamed() || (!props.past && !props.block && canSignOut(props.device) ? t("inbox.notice.unknownDevice") : "");
  return (
    <>
      <Show when={advice()}>
        {(words) => (
          <p class="ndv-note">
            <Ic i="i-shield" class="u-ic" />
            <bdi>{words()}</bdi>
          </p>
        )}
      </Show>
      <Show when={props.block}>
        {(why) => (
          <p class="ndv-note ndv-kept">
            <Ic i="i-lock" class="u-ic" />
            <span>{dismissBlockWords(why())}</span>
          </p>
        )}
      </Show>
    </>
  );
}
