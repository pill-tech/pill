// Settings → Integrations, the sign-in sheet's "Use existing sign-in on Studio" (localAdopt.ts): what was found on the
// machine chosen, over the sheet's own ways in, which stay as they are under it. Nothing is drawn until something is
// found. A press runs the frame's own sign-in (`SetupSheet.tsx`): `Importing`, then `Verifying` while the machine runs
// the integration's live check with the copy, then the sheet's last step; or the fault, with the ways in back.

import { Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Btn, Facts } from "../../kit";
import { hasFeature } from "../../features";
import { localSigninDetect, nodeCapabilities } from "./api";
import { FaultNote } from "./parts";
import { Wait } from "./SetupFields";
import { adoptFacts, adoptLabel, adoptTitle, looks, mayLook } from "./localAdopt";
import type { LocalSignin } from "./localAdopt";
import type { ProfileRow, RawWay } from "./types";
import "../../i18n/catalogs/en/settingsInline";
import { t } from "../../i18n/t";

/** Where a press has got to. */
export type AdoptPhase = "import" | "verify";

export interface LocalAdopt {
  /** What was found on the machine chosen now, while nothing waits. */
  found: () => LocalSignin | null;
  /** A press is on its way: the ways in give way to it. */
  running: () => boolean;
  press: (e?: MouseEvent) => void;
  Panel: () => JSX.Element;
}

let seq = 0;

export function useLocalAdopt(o: {
  integration: string;
  name: string;
  again?: ProfileRow;
  ownWay: string;
  legacyWay?: string;
  /** The machine chosen, and its name. */
  host: () => string;
  hostName: () => string;
  /** Nothing waits and nothing is done: the only time a machine is looked on. */
  idle: () => boolean;
  wayOf: (id: string) => RawWay;
  /** Told of the press that begins it, for when it was made (`Setup.pressed`). */
  pressed: (e?: Event) => void;
  /** The frame's sign-in with it; `missed`, why it was not used. */
  run: (found: LocalSignin, phase: (p: AdoptPhase) => void, missed: (why: string, details: string) => void) => Promise<void>;
}): LocalAdopt {
  const [seen, setSeen] = createSignal<LocalSignin | null>(null, { ownedWrite: true });
  const [phase, setPhase] = createSignal<AdoptPhase | "">("", { ownedWrite: true });
  const [miss, setMiss] = createSignal<{ why: string; details: string } | null>(null, { ownedWrite: true });
  const running = () => phase() !== "";
  const look = looks({ integration: o.integration, show: setSeen, detect: (node) => localSigninDetect({ integration: o.integration, node }) });
  onCleanup(look.stop);
  // Only a machine it may look on, and one it is not looking on already: the machines' own beats never ask again.
  const at = createMemo((): string => {
    const node = o.host();
    return node && mayLook({ integration: o.integration, offered: hasFeature("local_signin_adopt"), machine: nodeCapabilities(node), again: o.again, ownWay: o.ownWay, legacyWay: o.legacyWay }) ? node : "";
  });
  createEffect(at, (node) => {
    setMiss(null);
    void look.look(node);
  });
  // Another sign-in begun: why this one was not used is past.
  createEffect(
    () => !o.idle() && !running(),
    (other) => {
      if (other) setMiss(null);
    },
  );
  const found = () => {
    const f = seen();
    return f && f.node === o.host() && (o.idle() || running()) ? f : null;
  };
  let busy = false;
  const press = (e?: MouseEvent) => {
    const f = found();
    if (!f?.adopts || busy || !o.idle()) return;
    busy = true;
    o.pressed(e);
    setMiss(null);
    setPhase("import");
    void o.run(f, setPhase, (why, details) => setMiss({ why, details })).finally(() => {
      busy = false;
      setPhase("");
    });
  };
  const hid = `um-int-adopt-${++seq}`;
  const Panel = () => (
    <Show when={found()}>
      {(f) => (
        <>
          <section class="um-int-adopt" aria-labelledby={hid}>
            <h3 class="um-int-adopt-h" id={hid}>
              {adoptTitle(o.hostName())}
            </h3>
            <Facts facts={adoptFacts(o.integration, f(), { machine: o.hostName(), way: f().way ? o.wayOf(f().way) : undefined })} />
            <Show when={miss()}>{(m) => <FaultNote text={m().why} details={m().details} />}</Show>
            <Show when={f().adopts}>
              <Show
                when={running()}
                fallback={
                  <Btn class="um-int-adopt-go" onClick={press}>
                    {adoptLabel(o.hostName(), !!miss())}
                  </Btn>
                }
              >
                <Wait label={phase() === "import" ? t("settingsInline.localAdoptPanel.importing") : t("settingsInline.localAdoptPanel.verifying")}>{phase() === "import" ? t("settingsInline.localAdoptPanel.importing") : t("settingsInline.localAdoptPanel.verifying2", { name: o.name })}</Wait>
              </Show>
            </Show>
          </section>
          <Show when={f().adopts && !running()}>
            <p class="um-int-adopt-or">{t("settingsInline.localAdoptPanel.or")}</p>
          </Show>
        </>
      )}
    </Show>
  );
  return { found, running, press, Panel };
}
