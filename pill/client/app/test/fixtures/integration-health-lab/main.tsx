// The integration health lab's page (test/integration-health-lab.mjs): one surface in one state, as its address says,
// drawn by the real components inside the markup of the screen they live in.
//
//   ?surface= inbox (a sign-in ask's page in Inbox), card (its card in a thread), detail (Settings → Integrations →
//     an integration's page) or profile (a profile's page)
//   &state= a `ProfileAuthState` (ok, expired, permission_revoked, missing_binary, unreachable, locked, unchecked)
//   &integration= its catalog id (uber: a browser session, eligible for Assistant auto re-sign-in; imessage: a
//     machine's permission; notion: a hosted MCP server; jira: one held back from the catalog since it was connected)
//   &machine= gone: the machine that keeps it is no longer one of the member's, another is; alone: as gone, and that
//     other one is not connected, so none can keep it
//   &answer= open, resolved (the record's own, `through: "integration_health"`) or no
//   &error= long: a check's error that says more than its line, so Last error has Details
//   &target= profile, or connection (a sign-in ask from before the integrations)
//   &reauth= all (or 1: the whole integration's standing approval), some (one profile's alone), or ignored (approvals
//     the hub does not honour for the assistant: ended, a role's, a project's);  &mode= ink or paper
//
// `window.__ihLab` says what it drew once it is drawn. `__ih.beat(at)` is a machine's heartbeat: a new health row, with a
// later `beat_at`; `__ih.heard` is the beat the page last read.

import { render } from "@solidjs/web";
import { Show, createSignal } from "solid-js";
import "virtual:ih-lab-css";
import sprite from "../../../src/design/sprite.svg?raw";
import { ConnectHeading, ConnectPart } from "../../../src/asks/ConnectPart";
import { IntegrationDetail } from "../../../src/settings/integrations/Detail";
import { ProfilePage } from "../../../src/settings/integrations/Profile";
import { autoReauthGate } from "../../../src/settings/integrations/catalog";
import { Page } from "../../../src/kit";
import { Ic } from "../../../src/ui";

const q = new URLSearchParams(location.search);
const surface = q.get("surface") ?? "inbox";
const state = q.get("state") ?? "expired";
const integration = q.get("integration") ?? "uber";
const answer = q.get("answer") ?? "open";
const machine = q.get("machine") ? { id: "nod_new", name: "Mini" } : { id: "nod_mac", name: "Studio" };
const up = q.get("machine") !== "alone";
const target = q.get("target") ?? "profile";
const reauth = q.get("reauth") === "1" ? "all" : (q.get("reauth") ?? "");
const mode = q.get("mode") === "paper" ? "paper" : "ink";
const phone = innerWidth <= 600;

document.documentElement.dataset.mode = mode;
// The app locks its document to one screen for iOS: the lab draws the whole column, never cut at one screen.
Object.assign(document.documentElement.style, { height: "auto", overflow: "visible" });
Object.assign(document.body.style, { position: "static", inset: "auto", height: "auto", overflow: "visible" });
const rootEl = document.getElementById("root");
if (rootEl) Object.assign(rootEl.style, { height: "auto", overflow: "visible" });
if (phone) document.documentElement.dataset.uAt = "phone";

const NOW = Date.now();
const NAME: Record<string, string> = { uber: "Uber", imessage: "iMessage", notion: "Notion", github: "GitHub", jira: "Jira" };
const ERROR: Record<string, string> = {
  expired: "errSecAuthFailed: the sign-in in Keychain was rejected",
  permission_revoked: "Not authorized to send Apple events to Messages (-1743)",
  missing_binary: `${integration} is not installed on this machine`,
  unreachable: "HTTP 503 from m.uber.com after 2 checks",
};
const LONG = `The check could not open the account page. ${"It was sent back to the sign-in page each time it tried. ".repeat(6)}`.trim();
const error = q.get("error") === "long" ? LONG : ERROR[state];
const PROFILE = {
  id: "ipr_work",
  integration_id: integration,
  name: "Work",
  slug: "work",
  account_label: integration === "imessage" ? "Studio" : "sam@northfield.example",
  node_id: integration === "notion" ? undefined : "nod_mac",
  capability_tier: "standard",
  auth_state: state,
  last_tested_at: NOW - 4 * 60_000,
  health_last_ok_at: state === "ok" ? NOW - 4 * 60_000 : NOW - 3 * 3_600_000,
  health_consecutive_failures: state === "ok" ? 0 : 2,
  ...(error ? { last_health_error: error, health_incident_epoch: 1, health_incident_at: NOW - 40 * 60_000 } : {}),
};
const LEGACY = { id: "con_mail", name: "Work mail", state: { state: "sign_in" }, backend: { type: "cli" }, last_checked: NOW - 12 * 60_000, last_reason: "auth: token expired" };
const answered =
  answer === "resolved"
    ? { value: { kind: "given" }, through: "integration_health", at: NOW - 60_000 }
    : answer === "no"
      ? { value: { kind: "no" }, through: "web", at: NOW - 60_000 }
      : undefined;
const ASK = {
  id: "ask_lab",
  title: target === "connection" ? "Sign in to Work mail" : `Sign ${NAME[integration] ?? integration} in again`,
  state: answered ? "answered" : "open",
  brief: { context: target === "connection" ? "The mail check could not read the inbox." : `The ${NAME[integration] ?? integration} check found Work signed out. Personal and Atlas use it.` },
  parts: [
    {
      id: "p1",
      spec:
        target === "connection"
          ? { kind: "connect", connection: "con_mail", account: "work mail" }
          : { kind: "connect", integration_id: integration, integration_profile: "ipr_work", affected_scope: ["Personal", "Atlas"] },
      ...(answered ? { answer: answered } : {}),
    },
  ],
};

const standing = (id: string, gate: string, more: Record<string, unknown> = {}, limits: Record<string, unknown> = {}) => ({
  id,
  state: "active",
  scope: { kind: "workspace" },
  text: `My assistant may sign ${NAME[integration] ?? integration} in again.`,
  kind: { kind: "standing", standing: { gate, limits, per_thing: false, never: [], notice_after_use: true } },
  ...more,
});
const RULES =
  reauth === "all"
    ? [standing("rul_all", autoReauthGate(integration))]
    : reauth === "some"
      ? [standing("rul_work", autoReauthGate(integration, "work"))]
      : reauth === "ignored"
        ? [
            standing("rul_ended", autoReauthGate(integration), {}, { ends_at: NOW - 60_000 }),
            standing("rul_role", autoReauthGate(integration), { role: "rol_lab" }),
            standing("rul_project", autoReauthGate(integration), { scope: { kind: "project", project: "prj_atlas" } }),
          ]
        : [];
const placesAt = (beat_at: number) => ({ places: [{ kind: "node", ...machine, up, beat_at }] });
const [health, setHealth] = createSignal(placesAt(NOW));
const lab = {
  rows: { connection: { con_mail: LEGACY }, ask: { ask_lab: ASK } },
  list: {
    integration_connection: [{ id: "ico_lab", integration_id: integration, default_node_id: integration === "notion" ? undefined : "nod_mac", last_tested_at: NOW - 4 * 60_000 }],
    integration_profile: [PROFILE],
    integration_access: [],
    connection: [LEGACY],
    node: [{ ...machine, os: "macos" }],
    workspace: [{ id: "wsp_lab", local_node: machine.id }],
    project: [{ id: "prj_atlas", name: "Atlas" }],
    rule: RULES,
  },
  heard: 0,
  get health(): ReturnType<typeof placesAt> {
    const h = health();
    lab.heard = h.places[0]!.beat_at;
    return h;
  },
  beat: (at: number) => void setHealth(placesAt(at)),
  sent: [],
  went: [],
};
(globalThis as { __ih?: unknown }).__ih = lab;

const holder = document.createElement("div");
holder.style.display = "none";
holder.innerHTML = sprite;
document.body.prepend(holder);

const Shell = (p: { children: unknown }) => (
  <div class="bd" style={{ height: "auto", overflow: "visible" }}>
    <div class={phone ? "scr pd app r27 phn" : "scr pd app r27"} data-mode={mode} style={{ display: "block", height: "auto", "min-height": "100dvh", overflow: "visible" }}>
      {p.children as never}
    </div>
  </div>
);

const part = ASK.parts[0] as Record<string, unknown>;
const live = answer === "open";

/** The ask's page in Inbox (`AskView.tsx`): its title, then the part as its own section, Answer in words under it. */
const InboxPage = () => (
  <div class="main nar akv" data-ask={ASK.id} style={{ "grid-area": "auto", height: "auto", overflow: "visible" }}>
    <Show when={phone}>
      <header class="pgh">
        <button type="button" class="ib akv-bk" aria-label="Back">
          <Ic i="i-back" />
        </button>
        <h1 class="tt who one akv-t">{ASK.title}</h1>
      </header>
    </Show>
    <Show when={!phone}>
      <nav class="akv-nav" aria-label="Back">
        <button type="button" class="lk akv-bk">
          <Ic i="i-back" class="ic s" />
          Inbox
        </button>
      </nav>
    </Show>
    <article class="akv-a" aria-labelledby="lab-h">
      <header class="akv-h">
        <Show when={!phone}>
          <h1 class="tt akv-t" id="lab-h">
            {ASK.title}
          </h1>
        </Show>
        <p class="akv-ctx">{ASK.brief.context}</p>
      </header>
      <div class="akv-parts">
        <section class="akv-pt akq" data-part="p1" aria-labelledby="lab-p1-h">
          <h2 class="akq-h" id="lab-p1-h" tabindex="-1">
            <span class="akv-q">{target === "connection" ? "Sign in to work mail" : <ConnectHeading part={part} />}</span>
          </h2>
          <div class="akq-b">
            <ConnectPart ask={ASK} part={part} heading={false} live={live} />
            <Show when={live}>
              <div class="ask akv-ctl">
                <div class="pt">
                  <div class="acts">
                    <button type="button" class="lk">
                      Answer in words
                    </button>
                  </div>
                </div>
              </div>
            </Show>
          </div>
        </section>
      </div>
    </article>
  </div>
);

const Card = () => (
  <section class="th pane" style={{ "min-height": "100dvh", height: "auto", overflow: "visible" }}>
    <div class="msgs" style={{ height: "auto", overflow: "visible" }}>
      <div class="tl" style={{ "max-width": "768px", "margin-inline": "auto", padding: phone ? "12px 16px" : "16px 24px", display: "grid", gap: "16px" }}>
        <div class="ag">
          <p>Pill told me the Uber check failed twice. I could not sign it in again by myself.</p>
        </div>
        <article class="ask" aria-label={ASK.title}>
          <h3>
            <span>{ASK.title}</span>
          </h3>
          <p class="q wh">Assistant in this thread</p>
          <div class="pt">
            <ConnectPart
              ask={ASK}
              part={part}
              inline
              heading={false}
              live={live}
              trail={
                <span class="ask-trail">
                  <button type="button" class="lk ask-src">
                    <Ic i="i-open" class="ic s" />
                    Open thread
                  </button>
                  <button type="button" class="lk ask-dms">
                    Dismiss
                  </button>
                </span>
              }
            />
          </div>
        </article>
      </div>
    </div>
  </section>
);

const go = () => {};
const Settings = (p: { title: string; children: unknown }) => (
  <div class="main" style={{ "grid-area": "auto", height: "auto", overflow: "visible" }}>
    <Page title={p.title} layout="reading" class="us-page" back={phone ? () => {} : undefined} backLabel="Integrations">
      {p.children as never}
    </Page>
  </div>
);

render(
  () => (
    <Shell>
      {surface === "card" ? (
        <Card />
      ) : surface === "detail" ? (
        <Settings title={NAME[integration] ?? integration}>
          <IntegrationDetail id={integration} go={go} />
        </Settings>
      ) : surface === "profile" ? (
        <Settings title="Work">
          <ProfilePage id={integration} profile="work" go={go} />
        </Settings>
      ) : (
        <InboxPage />
      )}
    </Shell>
  ),
  document.getElementById("root")!,
);
requestAnimationFrame(() => requestAnimationFrame(() => ((window as { __ihLab?: unknown }).__ihLab = { surface, state, integration, answer, target, mode, phone })));
