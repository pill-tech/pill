// The sign-in part of an ask (`PartSpec::Connect`; IH-2): the owner's assistant asks the member to sign an integration's
// profile in again once a health check found it signed out (or no longer allowed), or, from before the integrations,
// to sign a connection or an account in. One component for the ask's own page in Inbox and for its card (in a thread,
// and wherever the card is drawn), open and answered alike, as `ComputerUsePart.tsx` and `SpendApprovalPart.tsx` are.
//
// Its facts are a key-value ledger and its state a chip, in Settings' own words: no sentence for a state, no status
// dot, no mid-dot. Open, its one action (`connectFix`) signs the profile in again (or allows, or pairs it again) right
// here, over the page; opens the integration where its tool is installed again; tests a profile that is signed in by
// now; or opens a connection's own page. Not now answers no. The record answers it by itself once a check passes
// (`through: "integration_health"`), drawn as Signed in and Verified.
//
// The sheet is drawn by a `<SetupHost />` (SetupSheet.tsx): only the first host on the page draws, so the part mounts
// one of its own once its action is pressed. Wherever it is drawn (the ask's page, a thread, a screen that has no
// host of its own, P2-1), the sheet then opens; where a thread's host is there first, that one draws it.

import { For, Show, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { useRow } from "../sync";
import { Btn, Chip, toast } from "../kit";
import { Ic, str } from "../ui";
import { plainWords } from "../shell/refusals";
import { connectionOf, integrationRows, testProfiles, useCatalog, useMachines } from "../settings/integrations/api";
import { authStateOf, authTone, checkedAt, checkedSays, healthError, healthErrorDetails, hostedByHub, machineName, namedEntry, profileMachine, settingsPathOf, stateWordFor } from "../settings/integrations/catalog";
import { openIntegrations, openSetup } from "../settings/integrations/launch";
import { IntegrationIcon, WhyDetails } from "../settings/integrations/parts";
import { SetupHost } from "../settings/integrations/SetupSheet";
import { connHealth } from "../settings/connections";
import { answerFelt } from "./answerFelt";
import { expectRev } from "./expect";
import { refusedAsRewritten, release } from "./held";
import { ANSWER_EARLIER, REWRITTEN, isInactiveRefusal, isRewrittenRefusal } from "./refusal";
import { CONNECT_PART_HEADING, affectedOf, answeredHeading, connectAnswer, connectFix, connectHeading, connectTargetOf, opensSheet } from "./connect";
import type { ConnectAction } from "./connect";
import type { BeforeSend, EnsureActive } from "./AskCard";
import "../design/connect-part.css";
import "../design/integrations.css";

export { CONNECT_PART_HEADING, drawsAsConnect, isConnectPart } from "./connect";

let drawn = 0;

export interface ConnectPartProps {
  ask: Row;
  part: Row;
  /** Inside a card (a thread's, the Inbox's): its own row's way out (Open thread, Dismiss) beside the actions. */
  inline?: boolean;
  /** The part's heading level; false when the page draws it already. */
  heading?: "h3" | "h4" | false;
  /** Answerable here now: the member's, open, nothing settling. Not: its facts alone. */
  live: boolean;
  /** What ends the card's row (Open thread, Dismiss). */
  trail?: JSX.Element;
  /** The ask's hold: false keeps a press from sending (an update to look at, a press too soon). */
  beforeSend?: BeforeSend;
  /** The parts this one waits on, answered first where they are not yet (`EnsureActive`): why not, or null. */
  ensureActive?: EnsureActive;
}

type Tone = "ok" | "fault" | "quiet";

/**
 * What a sign-in part names and where it stands now, read once for the part and for its heading on the ask's page:
 * its target, the integration's entry, the profile's row or the connection's, its name, its state and its one action.
 */
export function useConnect(part: () => Row) {
  const target = createMemo(() => connectTargetOf(part().spec), { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) });

  // A profile: its integration from the catalog (one held back since it was connected too), the profile from the
  // record's rows.
  const catalog = useCatalog();
  const rows = integrationRows();
  const integration = () => {
    const t = target();
    return t.kind === "profile" ? t.integration : "";
  };
  const entry = createMemo(() => (integration() ? namedEntry(catalog(), integration()) : undefined));
  const profile = createMemo(() => {
    const t = target();
    return t.kind === "profile" ? rows.profiles().find((p) => p.id === t.profile) : undefined;
  });
  // A connection from before the integrations: its own row.
  const connRow = useRow("connection", () => {
    const t = target();
    return t.kind === "connection" ? t.connection : null;
  });

  /**
   * The name it goes by: the integration's, the connection's, else the account's words. Nothing while its row or the
   * catalog is still on its way (M4), never a generic word for a moment.
   */
  const name = () => {
    const t = target();
    if (t.kind === "profile") return entry()?.name ?? "";
    if (t.kind === "connection") return connRow() === undefined ? "" : str(connRow()?.name) || t.account || "Connection";
    return t.account;
  };
  /** Its state now, as one word and a tone; "" while its rows are still on their way. */
  const status = createMemo((): { word: string; tone: Tone; state: string } => {
    const t = target();
    if (t.kind === "profile") {
      const p = profile();
      if (!p) return rows.profilesLoaded() ? { word: "Removed", tone: "quiet", state: "" } : { word: "", tone: "quiet", state: "" };
      const st = authStateOf(p);
      // Settings' own word for how it signs in (M1): Not allowed, Not paired, Locked, else Signed out.
      return { word: stateWordFor(str(entry()?.auth), st), tone: authTone(st), state: st };
    }
    if (t.kind === "connection") {
      const c = connRow();
      if (!c) return { word: "", tone: "quiet", state: "" };
      const h = connHealth(c);
      return { word: h.word, tone: h.bad ? "fault" : !h.notYet ? "ok" : "quiet", state: str((c.state as Row | undefined)?.state ?? c.state) };
    }
    // An account named in words alone: nothing here knows its state, so none is said.
    return { word: "", tone: "quiet", state: "" };
  });

  const fix = (): ConnectAction => {
    const t = target();
    if (t.kind === "profile" && !profile()) return "";
    const a = connectFix(t, status().state, entry()?.auth ?? "");
    // One held back has no page to open: it is tested again, which passes once its tool is back.
    const e = entry();
    return a === "Open integration" && e && !settingsPathOf(e).length ? "Test connection" : a;
  };
  /** Its heading, as its action names it. Answered, it no longer follows the profile's state (`answeredHeading`). */
  const heading = () => (part().answer ? answeredHeading(target(), entry()?.auth ?? "") : connectHeading(fix()));
  return { target, integration, entry, profile, connRow, rows, name, status, fix, heading };
}

/** The heading of a sign-in part on the ask's page, as its action names it (Allow again, Test connection, Sign in again). */
export function ConnectHeading(props: { part: Row }): JSX.Element {
  const c = useConnect(() => props.part);
  return <>{c.heading()}</>;
}

export function ConnectPart(props: ConnectPartProps): JSX.Element {
  const id = `cnp-${++drawn}`;
  const askId = () => str(props.ask.id);
  const pid = () => str(props.part.id);
  const { target, integration, entry, profile, connRow, rows, name, status, fix, heading } = useConnect(() => props.part);
  const answer = () => props.part.answer as Row | undefined;
  const machines = useMachines();
  /**
   * Its machine, named only where that is what stands in the way: its tool is gone from it, or it is gone itself.
   * Answered, nothing is. One word, kept: the machines' list is made anew at each beat of their health, and read
   * straight off it the facts were drawn again, which shut an open Details.
   */
  const machine = createMemo((): string => {
    if (answer()) return "";
    const e = entry();
    const at = e && !hostedByHub(e) ? profileMachine(connectionOf(rows.connections(), e.id), profile()) : "";
    if (!at || !machines.loaded()) return "";
    return status().state === "missing_binary" || !machines().some((m) => m.id === at) ? machineName(machines(), at) : "";
  });
  const facts = createMemo((): Array<[string, string, string?]> => {
    const t = target();
    const out: Array<[string, string, string?]> = [];
    const p = profile();
    if (t.kind === "profile") {
      if (p?.name) out.push(["Profile", p.name]);
      if (p?.account_label) out.push(["Account", p.account_label]);
      if (p && machine()) out.push(["Machine", machine()]);
      if (p) out.push(["Last checked", checkedSays(checkedAt(p))]);
      const err = p ? healthError(p) : "";
      // What the check said in full, folded under Details beside its plain line (Wave 2C).
      if (err) out.push(["Last error", err, p ? healthErrorDetails(p) : ""]);
    } else if (t.kind === "connection") {
      if (t.account) out.push(["Account", t.account]);
      const c = connRow();
      const at = typeof c?.last_checked === "number" ? c.last_checked : 0;
      if (c) out.push(["Last checked", checkedSays(at)]);
    } else if (t.account) out.push(["Account", t.account]);
    const scope = affectedOf(props.part.spec);
    if (scope.length) out.push(["Affects", scope.join(", ")]);
    return out;
  });

  // Its own host for the sheet, mounted once the action that opens it is pressed and kept while the part is drawn.
  const [hosting, setHosting] = createSignal(false);
  const [testing, setTesting] = createSignal(false);
  const act = async () => {
    const t = target();
    const a = fix();
    if (t.kind === "connection") return openIntegrations(t.connection);
    if (t.kind !== "profile") return;
    if (opensSheet(a)) {
      setHosting(true);
      return openSetup({ integration: t.integration, again: t.profile });
    }
    if (a === "Open integration") return openIntegrations(t.integration, profile()?.slug || t.profile);
    if (a === "Test connection") {
      const e = entry();
      const p = profile();
      if (!e || !p || testing()) return;
      setTesting(true);
      setWhy("");
      const failed = await testProfiles(e, connectionOf(rows.connections(), e.id), [p]);
      setTesting(false);
      if (failed.length) setWhy(plainWords(failed[0]!.reason, "Test failed") || "Test failed");
      else toast("Test passed");
    }
  };

  // ── Not now: the one answer given here, in one `ask.answer` of its own ──
  const [busy, setBusy] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const notNow = async (e: Event) => {
    if (busy()) return;
    if (props.beforeSend && !props.beforeSend(e)) return;
    setBusy(true);
    setWhy("");
    const [ask, part] = [askId(), pid()];
    try {
      const first = await props.ensureActive?.({ kind: "no" });
      if (first) return void setWhy(first);
      const a = await answerFelt(ask, part, { kind: "no" }, expectRev(ask, part));
      const reason = str((a as { reason?: unknown }).reason);
      if (a.ok) release(ask, part);
      else if (isRewrittenRefusal(reason)) {
        // Rewritten since it was read: the refusal is the look, and the next Not now goes with the revision drawn now.
        refusedAsRewritten(ask, part, REWRITTEN);
        setWhy(REWRITTEN);
      } else if (isInactiveRefusal(reason)) setWhy(ANSWER_EARLIER);
      else setWhy(plainWords(reason, "Not sent"));
    } catch {
      setWhy("Not sent");
    } finally {
      setBusy(false);
    }
  };

  const done = () => connectAnswer(answer());

  const H = (p: { children: JSX.Element }) =>
    props.heading === "h3" ? (
      <h3 class="cnp-h" id={`${id}-h`}>
        {p.children}
      </h3>
    ) : (
      <h4 class="cnp-h" id={`${id}-h`}>
        {p.children}
      </h4>
    );

  return (
    <section
      class={{ cnp: true, "cnp-inl": !!props.inline }}
      id={id}
      data-part={pid()}
      data-kind="connect"
      data-target={target().kind}
      data-state={status().state || undefined}
      aria-labelledby={props.heading ? `${id}-h` : undefined}
      aria-label={props.heading ? undefined : heading()}
    >
      <Show when={props.heading}>
        <H>{heading()}</H>
      </Show>
      <div class="cnp-who">
        <Show when={integration()}>
          <IntegrationIcon id={integration()} size={28} />
        </Show>
        <strong class="cnp-name">{name()}</strong>
        <Show when={!answer() && status().word}>
          <Chip class={`cnp-st cnp-st-${status().tone}`}>{status().word}</Chip>
        </Show>
      </div>
      <Show when={facts().length}>
        <dl class="cnp-kv">
          <For each={facts()}>
            {([k, v, more]) => (
              <div>
                <dt>{k}</dt>
                <dd class={k === "Last error" ? "cnp-err" : undefined}>
                  {v}
                  <WhyDetails details={more} />
                </dd>
              </div>
            )}
          </For>
        </dl>
      </Show>
      <Show
        when={!answer()}
        fallback={
          // One check signal (V1): the mark leads the line, and Verified is a word beside what happened, never a second
          // check of its own.
          <p class="cnp-done">
            <Ic i={done().no ? "i-minus" : "i-check"} class="ic s" />
            <Chip class={done().no ? "cnp-st" : "cnp-st cnp-st-ok"}>{done().word}</Chip>
            <Show when={done().verified}>
              <Chip class="cnp-st cnp-st-ok">Verified</Chip>
            </Show>
          </p>
        }
      >
        <Show when={props.live || props.trail}>
          <div class="cnp-acts">
            <Show when={props.live}>
              <Show when={fix()}>
                <Btn kind="pri" aria-haspopup={opensSheet(fix()) ? "dialog" : undefined} aria-busy={testing() ? "true" : undefined} disabled={testing()} onClick={() => void act()}>
                  {testing() ? "Testing" : fix()}
                </Btn>
              </Show>
              <button type="button" class="u-btn" data-hold="" aria-busy={busy() ? "true" : undefined} aria-disabled={busy() ? "true" : undefined} onClick={(e) => void notNow(e)}>
                <span>Not now</span>
              </button>
            </Show>
            {props.trail}
          </div>
        </Show>
        <Show when={why()}>
          <p class="cnp-why" role="alert">
            {why()}
          </p>
        </Show>
      </Show>
      <Show when={hosting()}>
        <SetupHost />
      </Show>
    </section>
  );
}
