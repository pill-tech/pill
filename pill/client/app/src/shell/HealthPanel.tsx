// The health mark's panel, as the sidebar's foot and the phone's More open it: apart from the sidebar, which comes with
// the first screen, as nothing of it is drawn before its mark is pressed (`Sidebar.tsx`, `useHealthSummary`, says what
// the mark does).

import { For, Show, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import "../i18n/catalogs/en/shell";
import { localeNow } from "../i18n/current";
import { t } from "../i18n/t";
import { useModel } from "../model";
import { discussBrief, go as goTo, settingsAt } from "../route";
import type { Place } from "../route";
import { hubConfig, status, useRow, useRowsLoaded } from "../sync";
import { viaWords } from "../hubConfig";
import { plainVersion } from "../fleet/words";
import { lineMs, lowBandwidthRead } from "../lowBandwidth";
import { getPlatform } from "../platform";
import { Ic, Pg, harnessName, str } from "../ui";
import { placeState } from "../settings/placesWords";
import { inHandNow, rollingOut } from "./Sidebar";
import { mayRestart, pressRestart } from "./Update";
import { checkFacts, checkName, checkRef, checkWord } from "./checks";
import { standingLine } from "./desktopStanding";
import { diagnosisOf, fixBrief, forAgent } from "./fix";
import type { Diagnosis } from "./fix";
import { lagWords, memoryWords } from "./lag";
import { leaveOther } from "./leave";
import { hubLines, linkWordSaid, lowBandwidthFacts, lowBandwidthNote, showSignInAgain, signInAgain, signsItselfIn } from "./link";
import type { LinkWord, SyncProgress } from "./link";
import { plainWords } from "./refusals";
import { desktopMode } from "./workspace";

// What it opens stands under its default parent, as from anywhere in the sidebar.
const go = (to: Place): void => goTo(to, { under: null });

const hhmm = (at: number) => new Date(at).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });

const PLACE_WORDS = { up: "shell.health.up", updating: "shell.health.updating", reconnecting: "shell.health.reconnecting" } as const;

/** A machine's state in a word or two, as Health and Settings' Places both say it. */
export function placeWords(x: Row): string {
  const state = placeState(x);
  if (state !== "offline") return t(PLACE_WORDS[state]);
  return x.away_since ? t("shell.health.offlineSince", { time: hhmm(Number(x.away_since)) }) : t("common.offline");
}

/** Opens a new Home thread whose brief is the fix: its title on the chip, the full prompt folded under it. */
function openFix(d: Diagnosis): void {
  discussBrief(fixBrief(d));
}

function FixButton(props: { subject: string; diagnosis: () => Diagnosis; onFix: (d: Diagnosis) => void }): JSX.Element {
  return (
    <button type="button" class="ib hfx" aria-label={t("shell.fix.named", { name: props.subject })} title={t("shell.fix.named", { name: props.subject })} onClick={() => props.onFix(forAgent(props.diagnosis))}>
      <Ic i="i-wrench" />
    </button>
  );
}

/**
 * One check that is not well: named from its row (a channel's name, a git account's forge and login), never by its
 * key. Its Fix says the same in its title and facts; the hub's own prompt goes to the agent folded, as it is.
 */
function CheckItem(props: { c: Row; onFix: (d: Diagnosis) => void }): JSX.Element {
  const ref = () => checkRef(props.c.of);
  const row = useRow(ref().kind, () => (ref().kind && ref().key ? ref().key : null));
  const name = () => checkName(props.c.of, row());
  const word = () => checkWord(props.c.state);
  return (
    <li class="hl bad hfl">
      <span class="n">{name()}</span>
      <span class="v">{word()}</span>
      <FixButton
        subject={name()}
        onFix={props.onFix}
        diagnosis={() => {
          const d = diagnosisOf(props.c.diagnostic, {
            title: t("shell.fix.title.state", { name: name(), state: localeNow() === "en" ? word().toLowerCase() : word() }),
            facts: [[t("shell.fix.since"), props.c.since ? hhmm(Number(props.c.since)) : ""]],
            look: t("shell.fix.look.check", { name: name() }),
          });
          const facts = checkFacts(d.facts);
          return { ...d, title: t("shell.fix.title.state", { name: name(), state: localeNow() === "en" ? word().toLowerCase() : word() }), facts: facts.length ? facts : [[t("shell.fix.state"), word()]] };
        }}
      />
    </li>
  );
}

/** The health mark's panel: the hub, each machine, each harness, each check and memory, each said in a word or two. Each one that is wrong has a Fix. `onLeave`: something in it opens elsewhere, and what holds it closes. */
export function HealthPanel(props: { h: Row | null | undefined; line: LinkWord; sync?: SyncProgress; onLeave: () => void }): JSX.Element {
  const model = useModel();
  const fix = (d: Diagnosis) => (props.onLeave(), openFix(d));
  // The way the line is on now, in words (plain text: no dot, no mark): while it is open, catching up or not.
  const via = () => (status()?.line === "open" ? viaWords(status(), hubConfig()) : null);
  const recall = () => (props.h?.recall ?? {}) as Row;
  const harnesses = () => (props.h?.harnesses as Row[] | undefined) ?? [];
  const places = () => ((props.h?.places as Row[] | undefined) ?? []).filter((x) => str(x.kind) !== "hub");
  const checks = () => ((props.h?.checks as Row[] | undefined) ?? []).filter((x) => str(x.state) && str(x.state) !== "good");
  const mem = () => memoryWords(recall());
  // The desktop app's own update, once it has it in hand; and the threads its restart would stop.
  const standing = createMemo(() => inHandNow(model.workspace()));
  const me = useRow("member", () => status()?.member ?? null);
  const running = useRowsLoaded("thread", () => (standing()?.canRestart ? { kind: "thread", where: { state: "running" } } : null));
  // Letting go of the other device can take a few seconds: said on the button, which takes no second press.
  const [leaving, setLeaving] = createSignal(false);
  const again = () => {
    if (desktopMode() !== "connected") return void signInAgain(undefined, undefined, getPlatform());
    if (leaving()) return;
    setLeaving(true);
    void leaveOther();
  };
  return (
    <>
      <section class="hs" aria-label={t("common.hub")}>
        <ul>
          <li class={props.line === "Offline" || props.line === "Signed out" ? "hl bad" : "hl"} data-line={props.line}>
            <span class="n">{t("common.hub")}</span>
            <span class="v">{linkWordSaid(props.line)}</span>
            <For each={hubLines(props.line, props.sync)}>{(said) => <span class="hsy num">{said}</span>}</For>
            <Show when={showSignInAgain(props.line, signsItselfIn())}>
              <button type="button" class="btn hsi" aria-disabled={leaving() ? "true" : undefined} aria-busy={leaving() ? "true" : undefined} onClick={again}>
                {leaving() ? t("shell.health.disconnecting") : t("shell.health.signInAgain")}
              </button>
            </Show>
          </li>
          <Show when={via()}>
            <li class="hl">
              <span class="n">{t("shell.health.connection")}</span>
              <span class="v">{via()}</span>
            </li>
          </Show>
          <Show when={lowBandwidthNote(lowBandwidthRead())}>
            {(said) => (
              <li class="hl hfl" data-low-bandwidth="">
                <span class="n">{said()}</span>
                <span class="v num">{lowBandwidthFacts(lowBandwidthRead().mode, lineMs())}</span>
                <button type="button" class="btn hup" aria-label={t("shell.health.changeLowBandwidth")} onClick={() => (props.onLeave(), go(settingsAt("devices", "connections")))}>
                  {t("common.change")}
                </button>
              </li>
            )}
          </Show>
          <Show when={status()?.hubKeyChanged}>
            <li class="hl bad">
              <span class="n">{t("shell.health.hubKey")}</span>
              <span class="v">{t("shell.health.changed")}</span>
              <button type="button" class="btn hsi" onClick={() => (props.onLeave(), go(settingsAt("devices", "connections")))}>
                {t("common.review")}
              </button>
            </li>
          </Show>
          <Show when={rollingOut(model.workspace())}>
            {(r) => (
              <li class="hl hfl" data-updating="">
                <span class="n">Pill</span>
                <span class="v num">{plainVersion(r().target_version) ? t("shell.health.updatingTo", { version: plainVersion(r().target_version) }) : t("shell.health.updating")}</span>
                <button type="button" class="btn hup" aria-label={t("shell.health.viewUpdate")} onClick={() => (props.onLeave(), go(settingsAt("updates")))}>
                  {t("common.view.verb")}
                </button>
              </li>
            )}
          </Show>
          {/* The desktop app's own, downloading or waiting for its restart: put in from here, by who may. */}
          <Show when={rollingOut(model.workspace()) ? null : standing()}>
            {(s) => (
              <li class="hl hfl" data-desktop-update={s().state.phase}>
                <span class="n">Pill</span>
                <span class="v num">{standingLine(s())}</span>
                <Show
                  when={mayRestart(s(), me())}
                  fallback={
                    <button type="button" class="btn hup" aria-label={t("shell.health.viewUpdate")} onClick={() => (props.onLeave(), go(settingsAt("updates")))}>
                      {t("common.view.verb")}
                    </button>
                  }
                >
                  <button type="button" class="btn hup" data-restart onClick={() => (void pressRestart(s().at, running), props.onLeave())}>
                    {t("shell.update.restart")}
                  </button>
                </Show>
              </li>
            )}
          </Show>
        </ul>
      </section>
      <Show when={places().length}>
        <section class="hs" aria-label={t("common.machines")}>
          <h3>{t("common.machines")}</h3>
          <ul>
            <For each={places()}>
              {(x) => (
                <li class={placeState(x) === "offline" ? "hl bad hfl" : "hl"} data-updating={placeState(x) === "updating" ? "" : undefined} data-reconnecting={placeState(x) === "reconnecting" ? "" : undefined}>
                  <span class="n">{str(x.name)}</span>
                  <span class="v">{placeWords(x)}</span>
                  <Show when={placeState(x) === "offline"}>
                    <FixButton
                      subject={str(x.name) || t("shell.fix.thisMachine")}
                      onFix={fix}
                      diagnosis={() =>
                        diagnosisOf(x.diagnostic, {
                          title: t("shell.fix.title.offline", { name: str(x.name) || t("shell.fix.aMachine") }),
                          facts: [[t("shell.fix.offlineSince"), x.away_since ? hhmm(Number(x.away_since)) : ""]],
                          look: t("shell.fix.look.machine", { name: str(x.name) || t("shell.fix.thatMachine") }),
                        })
                      }
                    />
                  </Show>
                </li>
              )}
            </For>
          </ul>
        </section>
      </Show>
      <Show when={harnesses().length}>
        <section class="hs" aria-label={t("common.harnesses")}>
          <h3>{t("common.harnesses")}</h3>
          <ul>
            <For each={harnesses()}>
              {(x) => (
                <li class={x.working ? "hl" : "hl bad hfl"}>
                  <span class="n">
                    <Pg harness={str(x.name)} />
                    {harnessName(str(x.name))}
                  </span>
                  <span class="v">{x.working ? t("shell.health.working") : t("shell.health.notWorking")}</span>
                  <Show when={!x.working}>
                    <FixButton
                      subject={harnessName(str(x.name))}
                      onFix={fix}
                      diagnosis={() =>
                        diagnosisOf(x.diagnostic, {
                          title: t("shell.fix.title.notWorking", { name: harnessName(str(x.name)) }),
                          facts: [[t("shell.fix.why"), plainWords(x.why, "")]],
                          look: t("shell.fix.look.harness", { name: harnessName(str(x.name)) }),
                        })
                      }
                    />
                  </Show>
                  <Show when={!x.working && plainWords(x.why, "")}>{(why) => <span class="hwy">{why()}</span>}</Show>
                </li>
              )}
            </For>
          </ul>
        </section>
      </Show>
      <Show when={checks().length}>
        <section class="hs" aria-label={t("shell.health.checks")}>
          <h3>{t("shell.health.checks")}</h3>
          <ul>
            <For each={checks()}>{(c) => <CheckItem c={c} onFix={fix} />}</For>
          </ul>
        </section>
      </Show>
      <Show when={recall().known}>
        <section class="hs" aria-label={t("common.memory")}>
          <ul>
            <li class={mem().bad ? "hl bad hfl" : "hl"} data-recall={str(recall().state) || undefined}>
              <span class="n">{t("common.memory")}</span>
              <span class="v num">{mem().word}</span>
              <Show when={mem().bad}>
                <FixButton
                  subject={t("common.memory")}
                  onFix={fix}
                  diagnosis={() =>
                    diagnosisOf(recall().diagnostic, {
                      title: recall().answering === false ? t("shell.fix.title.memorySilent") : t("shell.fix.title.memoryBehind", { time: lagWords(Number(recall().behind_s ?? 0)) }),
                      facts: [
                        [t("shell.fix.behind"), lagWords(Number(recall().behind_s ?? 0))],
                        [t("common.waiting"), String(Number(recall().pending ?? 0))],
                        [t("shell.fix.notRead"), String(Number(recall().failed ?? 0))],
                        [t("shell.fix.error"), plainWords(recall().error, "")],
                      ],
                      look: t("shell.fix.look.memory"),
                    })
                  }
                />
              </Show>
            </li>
          </ul>
        </section>
      </Show>
    </>
  );
}
