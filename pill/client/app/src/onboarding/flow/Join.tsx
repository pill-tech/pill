// Connecting to another device's Pill: its pairing link pasted, approved there, and Pill opens on it. One address, its
// states drawn in place. The pairing is the sign-in page's own (`home/usePairing.ts`); what is this screen's is what is
// found before anything is sent, the question where something here would stop, and the capsules, whose cap says how far
// it is. Nothing here changes until the other device has approved, and nothing after it is left.
//
// The link is a secret: in the field and in memory alone, and gone from both with the screen.

import { Match, Show, Switch, createEffect, createMemo, createSignal, onCleanup, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { deviceName, dropDevice, linkSpent, madeBy, nearOnly, saidApart, saidOf } from "../../home/pair";
import type { Config, OwnFault } from "../../home/pair";
import { PairAt, RelayConfirm, linkIn } from "../../home/SignIn";
import { secretAddress } from "../../home/relayLink";
import { usePairing } from "../../home/usePairing";
import { offerUnpaired } from "../../i18n/store";
import { Sweep } from "../../kit/Making";
import { after, less } from "../../craft/clock";
import { capital, thisWord } from "../../shell/workspace";
import { openOnboarding } from "../parts";
import { approval } from "./approved";
import { Pane } from "./parts";
import { wide } from "./Room";
import type { JoinHost } from "./here";
import { LANDS } from "./take";
import type { Link as Cap, Take } from "./take";
import { t } from "../../i18n/t";
import "../../i18n/catalogs/en/panels";
import "../../i18n/catalogs/en/onboarding";

/** Landed and shut, it is looked at this long before Pill opens. */
const HELD_MS = 900;
/** The cap going on, once the other one is in its place. */
const SHUT_MS = 350;
/** Its words are all in by now: what comes after comes as its state changes. */
const IN_MS = 1000;
/** As long as is read on a capsule. */
const MOST = 22;

/** This device's name as its capsule has it: the one the other device will show, or what kind of thing it is. */
export function printed(name = deviceName()): string {
  return name.length > MOST ? capital(thisWord()) : name;
}

/** An address of a kind that can be asked: a name with a dot or a port in it, whatever else was typed is not one. */
const isAddress = (text: string): boolean => !/\s/.test(text) && /[.:]/.test(text) && !/^[a-z][a-z0-9+-]*:(?!\/\/)(?!\d)/i.test(text);

/** `onLanded`: whether it is approved and on its way to the other Pill, from which nothing here is left any more. */
export function Join(props: { take: Take; host: JoinHost; onLanded: (landed: boolean) => void }): JSX.Element {
  const [text, setText] = createSignal("", { ownedWrite: true });
  const [asking, setAsking] = createSignal(false, { ownedWrite: true });
  /** The link last tried, as it stood in the field. */
  let tried = "";
  let input: HTMLInputElement | undefined;
  let press: ((e: MouseEvent) => void) | undefined;
  const timers: ReturnType<typeof setTimeout>[] = [];
  const later = (ms: number) => new Promise<void>((r) => void timers.push(setTimeout(r, less() ? 0 : ms)));

  // Approved: kept again by Try again, never paired again; let go of, signed out where it was made.
  const yes = approval<Config, OwnFault>({
    open: (got) => props.host.open(got),
    drop: (got) => void dropDevice(got).catch(() => {}),
    failed: (why) => p.fail(why),
    broke: "notSaved",
  });
  /** With no pairing under way the other Pill's word on the app's languages is over (no hub is behind this screen's own). */
  const ownWords = () => offerUnpaired(false);
  const p = usePairing({
    failed: ownWords,
    paired: (config) => {
      yes.hold(config);
      // Spent, and a secret.
      setText("");
      tried = "";
      void later(LANDS * 1000 + SHUT_MS + HELD_MS).then(yes.open);
    },
  });
  onCleanup(() => {
    timers.forEach(clearTimeout);
    setText("");
    tried = "";
    props.onLanded(false);
    yes.leave();
    ownWords();
  });

  const at = () => p.stage().at;
  const relay = () => {
    const s = p.stage();
    return s.at === "confirm" ? s.relay : null;
  };
  const until = () => {
    const s = p.stage();
    return s.at === "waiting" ? s.expiresAt : 0;
  };
  const fault = () => p.fault();
  /** Approved, and what comes after it did not go through: said apart, with no link asked for and no field. */
  const unsaved = () => {
    const why = fault();
    return why === "notSaved" || why === "notLeft" ? saidApart(why) : null;
  };
  const busy = () => at() === "connecting";
  const form = createMemo(() => at() === "rest" || busy() || (at() === "fault" && !unsaved()));

  /** What is asked for is looked at first, and nothing is sent for one that could not work. */
  const connect = (sure = false) => {
    // (answered, the question is still read as open until this is flushed)
    if (busy() || (!sure && asking())) return;
    const said = text().trim();
    if (!said) return;
    // The same link again, after no answer: what was asked of the person about it has been answered.
    if (said === tried && p.again()) return;
    const link = secretAddress(said) ? null : linkIn(said);
    if (link) {
      if (madeBy(link.link, props.host.keys())) return p.fail("ownLink");
      if (nearOnly(link.link, link.at)) return p.fail("nearOnly");
    } else if (secretAddress(said) || said.includes("#") || !isAddress(said)) return p.fail("invalid");
    if (!sure && link && props.host.ask()) return void setAsking(true);
    tried = link ? said : "";
    if (link) p.start(link.link, link.at);
    else p.look(said);
  };
  /** Called off: the link was spent as it waited, so none is left in the field. */
  const off = (e?: MouseEvent) => {
    if (!p.cancel(e)) return;
    ownWords();
    setText("");
    requestAnimationFrame(() => {
      const on = document.activeElement;
      if (!on || on === document.body || !on.isConnected || on.classList.contains("onb")) input?.focus({ preventScroll: true });
    });
  };
  const back = () => openOnboarding("welcome");

  // The capsules, by how far it is.
  const cap = createMemo((): Cap => (at() === "connecting" ? "near" : at() === "waiting" || unsaved() ? "held" : at() === "paired" ? "on" : "off"));
  createEffect(cap, (link) => props.take.know({ ...props.take.facts, link, device: printed() }));
  onCleanup(() => props.take.know({ ...props.take.facts, link: "off" }));
  createEffect(() => at() === "paired", (landed) => void props.onLanded(landed));

  // A fault: what is spent goes from the field, and the keyboard is back in it.
  createEffect(fault, (why) => {
    if (!why) return;
    if (linkSpent(why)) setText("");
    if (form()) requestAnimationFrame(() => input?.focus({ preventScroll: true }));
  });
  // Tried, however it was asked for, the field is looked at and not typed in: it shows where the link goes, not the
  // secret at its end, where the caret was.
  createEffect(busy, (now) => {
    if (!now || !input) return;
    input.setSelectionRange(0, 0);
    input.scrollLeft = 0;
  });
  // Each new stage takes the focus to its heading, as a move does, and so does the form when Cancel brings it back from
  // `waiting` or `confirm`. Called off while it connects, the form was there all along: no stage is new, and the field has
  // the focus again (`off`). Never for its words alone: they change with the language too, which the other Pill's word
  // turns while it is being reached.
  let first = true;
  const stage = createMemo(() => (at() === "confirm" || at() === "waiting" || at() === "paired" ? at() : unsaved() ? fault() : "form"));
  const heading = createMemo(() => (at() === "confirm" ? t("panels.relay.check") : at() === "waiting" ? t("onboarding.join.approve") : at() === "paired" ? t("onboarding.join.connected") : unsaved() ? unsaved()!.head : t("onboarding.join.title")));
  createEffect(stage, (now) => {
    const opened = first;
    first = false;
    if (opened || now === "confirm") return;
    requestAnimationFrame(() => (at() === "fault" && form() ? input : document.getElementById("onb-h"))?.focus({ preventScroll: true }));
  });

  const [coming, setComing] = createSignal(true, { ownedWrite: true });
  onSettled(() => after(IN_MS, () => setComing(false)));
  onSettled(() => {
    // Escape calls off what is under way, else goes back; never the guide itself. The question over it has its own.
    const keys = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || asking() || document.querySelector(".u-confirm")) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      if (at() === "paired") return;
      if (at() === "rest" || at() === "fault") back();
      else off();
    };
    // Pasted anywhere on the screen, it goes in the field. It never connects by itself.
    const paste = (e: ClipboardEvent) => {
      if (e.target === input || !form() || busy() || asking()) return;
      const said = e.clipboardData?.getData("text/plain").trim();
      if (!said) return;
      e.preventDefault();
      type(said);
      input?.focus({ preventScroll: true });
    };
    window.addEventListener("keydown", keys, true);
    document.addEventListener("paste", paste);
    return () => {
      window.removeEventListener("keydown", keys, true);
      document.removeEventListener("paste", paste);
    };
  });
  const type = (said: string) => {
    setText(said);
    if (at() === "fault") p.cancel();
  };

  const Quiet = (q: { word: string; on: (e: MouseEvent) => void }) => (
    <button type="button" class="onb-btn q" onClick={(e) => q.on(e)}>
      {q.word}
    </button>
  );
  return (
    <Pane
      coming={coming()}
      h={heading()}
      lede={
        <Switch>
          <Match when={form()}>{t("onboarding.join.lede")}</Match>
          <Match when={at() === "confirm"}>
            <span id="rc-d">{t("panels.relay.lead")}</span>
          </Match>
          <Match when={at() === "waiting"}>
            {t("panels.pairing.showsAs")} <b class="ofl-b">{deviceName()}</b>
          </Match>
          <Match when={at() === "paired"}>{t("onboarding.join.opening")}</Match>
          <Match when={unsaved()}>{(said) => said().rest}</Match>
        </Switch>
      }
      acts={
        <>
          <Show when={form()}>
            {/* One button from here to its answer, so the hand and the keyboard stay on it. */}
            <button
              type="submit"
              form="ofl-join"
              class="onb-btn pri"
              aria-disabled={busy() || !text().trim() ? "true" : undefined}
              aria-busy={busy() ? "true" : undefined}
            >
              {busy() ? t("onboarding.join.connecting") : fault() === "unreachable" ? t("common.tryAgain") : t("onboarding.join.connect")}
            </button>
            <Show when={busy()} fallback={<Show when={wide()}><Quiet word={t("common.back")} on={back} /></Show>}>
              <Quiet word={t("common.cancel")} on={off} />
            </Show>
          </Show>
          <Show when={unsaved()}>
            <button type="button" class="onb-btn pri" onClick={() => (p.resume(), void yes.open())}>
              {t("common.tryAgain")}
            </button>
            <Show when={wide()}>
              <Quiet word={t("common.back")} on={back} />
            </Show>
          </Show>
          <Show when={at() === "confirm"}>
            <button type="button" class="onb-btn pri" aria-describedby="rc-d rc-r" onClick={(e) => press?.(e)}>
              {t("onboarding.join.connect")}
            </button>
            <Quiet word={t("common.cancel")} on={off} />
          </Show>
          <Show when={at() === "waiting"}>
            <Quiet word={t("common.cancel")} on={off} />
          </Show>
        </>
      }
    >
      <Show when={form()}>
        <PairAt class="ofl-at" />
        <form
          id="ofl-join"
          class="ofl-name ofl-link"
          onSubmit={(e) => {
            e.preventDefault();
            connect();
          }}
        >
          <input
            ref={(el) => (input = el)}
            type="text"
            dir="ltr"
            inputmode="url"
            enterkeyhint="go"
            value={text()}
            placeholder={t("onboarding.join.paste")}
            aria-label={t("onboarding.join.link")}
            autocomplete="off"
            autocapitalize="off"
            autocorrect="off"
            spellcheck="false"
            readonly={busy()}
            aria-invalid={fault() ? "true" : undefined}
            aria-describedby={fault() ? "ofl-join-s" : undefined}
            onInput={(e) => type(e.currentTarget.value)}
          />
        </form>
        <div class={{ "ofl-say": true, "onb-fault": !!fault() }}>
          <Show when={busy()}>
            <Sweep class="ofl-sweep" />
          </Show>
          <Show when={fault()} keyed>
            {(why) => (
              <span id="ofl-join-s" role="alert">
                {saidOf(why)}
              </span>
            )}
          </Show>
        </div>
      </Show>
      <Show when={relay()}>
        {(r) => (
          <div class="ofl-relay">
            <RelayConfirm relay={r()} onConnect={() => p.confirm()} onCancel={off} hold={(go) => (press = go)} />
          </div>
        )}
      </Show>
      <Show when={at() === "waiting"}>
        <Left until={until()} />
        <Sweep class="ofl-sweep" />
      </Show>
      <Show when={at() === "paired"}>
        <Sweep class="ofl-sweep" />
      </Show>
      <Show when={props.host.ask()} keyed>
        {(Ask) => <Ask open={asking()} onOk={() => (setAsking(false), connect(true))} onCancel={() => setAsking(false)} />}
      </Show>
    </Pane>
  );
}

/** How long the other device still has: seen, never read out each second. */
function Left(props: { until: number }): JSX.Element {
  const [now, setNow] = createSignal(Date.now(), { ownedWrite: true });
  const tick = setInterval(() => setNow(Date.now()), 1000);
  onCleanup(() => clearInterval(tick));
  const words = () => {
    const s = Math.max(0, Math.ceil((props.until - now()) / 1000));
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  };
  return (
    <Show when={props.until > 0}>
      <p class="ofl-left" aria-hidden="true">
        {t("onboarding.join.expires")} <span class="num">{words()}</span>
      </p>
    </Show>
  );
}
