// Integrations (INTEGRATIONS_UNIFIED_SPEC, Wave B; UNIFIED_SPEC 7.12): the area's addresses, its pages' names, what
// Settings search finds in it and what its row on the list says. The pages are drawn in `integrations/`: the first
// page (`Area.tsx`), Add custom plugin (`AddPlugin.tsx`), one integration, one profile, one plugin, and the sign-in
// sheet, mounted once here. The custom connections made before Wave B (a CLI, an MCP server or a reader) keep their
// page, drawn here as before: how it runs, its health, when to use it, who may use it, and removing it.
//
// Addresses under `#/settings/integrations`: the first page; `/all/<category>` (that category chosen there, in place
// of its own address); `/plugins/add`; `/plugins/<plugin>`; `/<integration>` and `/<integration>/<profile>`; a custom
// connection's `/<connection>`; and the Git pages from before Wave B (`/git/add/<step>`, `/git/<account>` and its
// `/connection`), kept so their addresses still open. The area is one `AreaDef` (`integrationsArea`) that U5-A's shell
// mounts; until Settings 1 the window's Integrations tab hosts it (`IntegrationsPart`), opening an item a legacy way in
// named.

import { Show, createEffect, createMemo, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { useRows, useRowsLoaded } from "../sync";
import { str } from "../ui";
import { Help, Why, uid, useAct } from "./Form";
import { USE_WHEN_MAX, actCommand, backendLabel, cleanUseWhen, connBackend, connHealth, connReads, runsOnLabel, shellWord, useWhenLength, useWhenRefusal, useWhenValue, waitingApproval } from "./connections";
import type { ConnAct } from "./connections";
import { since, useSecond } from "./Overlay";
import { StopsDialog } from "../shell/Stops";
import { AccessSection, LDanger, LPage, LRow, LRows, LSection, SaveBar } from "./DetailParts";
import { GitArea, gitRows, gitTitle, gitWide } from "./Git";
import { HostedSettings, shared, titleOf } from "./areaPage";
import type { AreaDef, AreaProps } from "./areaPage";
import { closeDetail, detail } from "./detail";
import { placesArea } from "./Places";
import { updatesArea } from "./Updates";
import { skillsArea } from "./Skills";
import { IntegrationsRoot, chooseCategory, gitLeft, gitState, waveStates } from "./integrations/Area";
import { AddPlugin } from "./integrations/AddPlugin";
import { IntegrationDetail } from "./integrations/Detail";
import { ProfilePage } from "./integrations/Profile";
import { PluginDetail } from "./integrations/PluginDetail";
import { SetupHost } from "./integrations/SetupSheet";
import { integrationRows, profileBySlug, useCatalog, usePlugins } from "./integrations/api";
import { CATEGORIES, categoryOf, entryOf, others, readyHealth, STATUS_WORD, isUnifiedChild, shownProfileName, unifiedParentOf } from "./integrations/catalog";
import { replaceIntegrations } from "./integrations/launch";
import { TierChip } from "./integrations/parts";
import type { Health } from "./integrations/types";

/**
 * A connection's quick action as a button: sent with `useAct`, so it shows it is busy and says why it was refused. Its
 * connection is an id and its action read as it is, so a row's later changes (a check's time) keep the button, and a
 * refusal it shows stays until the next press. `sends`: the action's sender, made by the caller, which then says its
 * refusal where it belongs (a page head's controls take the button alone); left out, the refusal follows the button.
 */
function ConnButton(props: { connection: string; act: () => ConnAct; sends?: ReturnType<typeof useAct> }): JSX.Element {
  // Each button stands for one kind of action (a Show of its own), so its refusal's words are that action's.
  const { why, busy, act } = props.sends ?? useAct(props.act().kind === "approve" ? "Not approved" : "Not tested");
  const run = () => {
    const [name, args] = actCommand(props.act(), props.connection);
    void act(name, args);
  };
  return (
    <>
      <button type="button" class="btn ton" aria-label={props.act().aria} disabled={busy()} onClick={run}>
        {props.act().label}
      </button>
      <Show when={!props.sends}>
        <Why why={why()} />
      </Show>
    </>
  );
}

/**
 * A health check's argv, worded as `formatProbe` words it, each argument whole on a line (never split at a hyphen) with
 * a plain space between them, so the line copied is the command.
 */
function ProbeWords(props: { argv: string[] }): JSX.Element {
  return <>{props.argv.map((a, i) => [i > 0 ? " " : "", <span class="arg">{shellWord(a, i === 0)}</span>])}</>;
}

/** When a connection was last checked, counting a second at a time on its own: the facts around it stay put. */
function CheckedAt(props: { at: number }): JSX.Element {
  const now = useSecond();
  return <>{props.at > 0 ? since(props.at, now()) : "Not yet"}</>;
}

/** Past this many characters the field counts them, toward the most it takes, while it is being edited. */
const USE_WHEN_COUNT_FROM = 400;

/** The field as tall as its words, so a long rule reads whole: never a line cut through, never a scroll inside it. */
function fitUseWhen(el: HTMLTextAreaElement) {
  el.style.height = "auto";
  el.style.height = `${el.scrollHeight}px`;
}

/**
 * When agents should pick it (or skip it), edited right on its page and saved as words alone, so a checked one keeps
 * its state. Never while a thread's health check waits for approval: saving writes the connection again as the
 * member's, which would approve that check unread, so the field waits for Approve check.
 */
function UseWhenSection(props: { row: Row }): JSX.Element {
  const saved = () => str(props.row.use_when).trim();
  const [draft, setDraft] = createSignal<string | null>(null);
  const [focused, setFocused] = createSignal(false);
  const locked = () => waitingApproval(props.row);
  // Locked, the saved words are shown as they are, readable and untouched.
  const value = () => (locked() ? saved() : (draft() ?? saved()));
  const dirty = () => !locked() && draft() !== null && useWhenValue(draft()!) !== saved();
  const len = () => useWhenLength(value());
  const tooLong = () => len() > USE_WHEN_MAX;
  const can = () => !tooLong() && !locked();
  // The count only while it matters: near the most it takes, and being edited (or past it).
  const counted = () => len() > USE_WHEN_COUNT_FROM && (dirty() || focused() || tooLong());
  const { why, busy, act, setWhy } = useAct("Not saved", useWhenRefusal);
  const ids = { count: uid("uwc"), note: uid("uwn"), head: uid("uwh") };
  const reset = () => {
    setDraft(null);
    setWhy("");
  };
  const save = async () => {
    if (!dirty() || !can() || busy()) return;
    // What is sent, as it was sent: words typed while the hub answers are newer, and stay.
    const sent = useWhenValue(draft() ?? "");
    // Its words alone, and no `expect`: a check landing meanwhile (its time) never refuses them as changed elsewhere.
    const ok = await act("connection.update", { connection: str(props.row.id), use_when: sent });
    // Refused, the edit stays, with why under it; saved, it is done unless more was typed meanwhile.
    if (ok) setDraft((d) => (d !== null && useWhenValue(d) === sent ? null : d));
  };
  const input = (el: HTMLTextAreaElement, composing = false) => {
    const raw = el.value;
    // Mid-composition (an input method's word not yet chosen), the field is left to it.
    const clean = composing ? raw : cleanUseWhen(raw);
    // A pasted line break becomes a space where it was, and the caret stays after it.
    if (clean !== raw) {
      const at = cleanUseWhen(raw.slice(0, el.selectionStart ?? raw.length)).length;
      el.value = clean;
      el.setSelectionRange(at, at);
    }
    setDraft(clean);
    setWhy("");
    fitUseWhen(el);
  };
  const described = () => [locked() ? ids.note : "", counted() ? ids.count : ""].filter(Boolean).join(" ") || undefined;
  // The field, once its ref has run. Its effect and its watch are the section's: a ref callback may neither make an
  // effect (PRIMITIVE_IN_EFFECT_CALLBACK) nor register a cleanup (CLEANUP_IN_FORBIDDEN_SCOPE), and a dev build halts on
  // either.
  let field: HTMLTextAreaElement | undefined;
  let seen: ResizeObserver | undefined;
  // Its words from the record (a save, a reset, a change elsewhere) and a new width each fit it again.
  createEffect(value, () => {
    const el = field;
    if (!el) return;
    fitUseWhen(el);
    requestAnimationFrame(() => fitUseWhen(el));
  });
  onCleanup(() => seen?.disconnect());
  return (
    <LSection
      name="When to use"
      id={ids.head}
      class="dsu"
      note={
        <Help id={`${ids.head}-t`} label="When to use">
          Plain-English guidance for agents on when to pick or skip this integration. Put the deciding words first.
        </Help>
      }
    >
      <form
        class="stf dsf"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <div class="uwf">
          <textarea
            ref={(el) => {
              field = el;
              let width = 0;
              seen?.disconnect();
              seen = new ResizeObserver(() => {
                if (el.clientWidth === width) return;
                width = el.clientWidth;
                fitUseWhen(el);
              });
              seen.observe(el);
            }}
            rows="2"
            dir="auto"
            enterkeyhint="done"
            aria-label="When to use"
            aria-describedby={described()}
            placeholder="Example: Use for staging checks; skip production."
            value={value()}
            disabled={locked()}
            onFocus={() => setFocused(true)}
            onBlur={() => setFocused(false)}
            onInput={(e) => input(e.currentTarget, e.isComposing)}
            onCompositionEnd={(e) => input(e.currentTarget)}
            onKeyDown={(e) => {
              // One line: Enter never breaks it; with Cmd or Ctrl it saves.
              if (e.key !== "Enter" || e.isComposing) return;
              e.preventDefault();
              if ((e.metaKey || e.ctrlKey) && dirty() && can() && !busy()) void save();
            }}
          />
          <Show when={counted()}>
            <span id={ids.count} class={{ uwc: true, over: tooLong() }}>
              {len()} / {USE_WHEN_MAX}
            </span>
          </Show>
        </div>
        <Show when={locked()}>
          <p id={ids.note} class="q uwn">
            Approve the health check before editing.
          </p>
        </Show>
        <SaveBar label="When to use" dirty={dirty()} busy={busy()} can={can()} why={why()} onReset={reset} onSave={() => void save()} />
      </form>
    </LSection>
  );
}

/** The connections the shell titles pages by and counts on the list, read whether or not the area is open (P1-1). */
const connRows = shared(() => {
  const c = useRowsLoaded("connection", () => ({ kind: "connection", order: [{ field: "name" }] }));
  return { connections: c.rows, loaded: c.loaded };
});

/**
 * What waits for the member in Integrations (7.12; spec 2): a custom connection whose health stands in the way or
 * waits for an approval, each Git account that is failing, and (`states`) each built-in connection and plugin in a
 * fault. Its words: "Needs attention" for one, "{n} need attention"; else "N connected" when every row listed is ready, "R of N
 * connected" when some are not ready yet ("0 of N connected" when none is), and "Nothing connected" when none is listed.
 * A row counts as ready only by `readyHealth`: never a built-in Unchecked or not signed in yet, a custom connection In
 * test (`notYet`: under test, waiting for approval, or a state this client does not know), or a Git account not checked
 * yet. `accounts` are the Git accounts no catalog profile has taken over (`gitLeft`), so none is counted twice.
 */
export function integrationsWaiting(connections: Row[], accounts: Row[], states: readonly Health[] = []): { waits: number; says: string } {
  const healths = connections.map((c) => connHealth(c));
  const waiting = healths.filter((l) => l.bad || !!l.approve);
  const failing = accounts.filter((g) => g.state === "failing");
  const faults = states.filter((h) => h.fault);
  const waits = waiting.length + failing.length + faults.length;
  if (waits === 1) return { waits, says: STATUS_WORD.attention };
  if (waits > 1) return { waits, says: `${waits} need attention` };
  const ready = healths.filter(readyHealth).length + accounts.filter((g) => readyHealth(gitState(g))).length + states.filter(readyHealth).length;
  const all = connections.length + accounts.length + states.length;
  return { waits: 0, says: !all ? "Nothing connected" : ready === all ? `${all} connected` : `${ready} of ${all} connected` };
}

/** The rows the area reads, once: the connections, the routines that read them, the machines they run on. */
function useConnections() {
  const { rows: connections, loaded } = useRowsLoaded("connection", () => ({ kind: "connection", order: [{ field: "name" }] }));
  const routines = useRows("routine", () => ({ kind: "routine", order: [{ field: "name" }] }));
  const nodes = useRows("node", () => ({ kind: "node" }));
  const usedBy = (c: Row) => routines().filter((r) => JSON.stringify(r.reads ?? r.does ?? "").includes(str(c.id)));
  const users = (c: Row) => usedBy(c).map((r) => str(r.name)).join(", ") || "No routine";
  const of = (id: string) => connections().find((c) => str(c.id) === id);
  return { connections, loaded, nodes, usedBy, users, of };
}

/** A connection's page: how it stands and what it is, when to use it, who may use it, and removing it. */
function ConnectionPage(props: { id: string; go: AreaProps["go"] }): JSX.Element {
  const k = useConnections();
  return (
    <Show when={k.of(props.id)} fallback={k.loaded() ? <p class="us-none">This integration is no longer here.</p> : null}>
      {(c) => {
        const l = () => connHealth(c());
        const [removing, setRemoving] = createSignal(false);
        const { why, busy, act } = useAct("Not removed");
        const gone = (ok: boolean) => ok && props.go("integrations");
        // Made once, as on its row.
        const fix = <Show when={l().fix}>{(a) => <ConnButton connection={str(c().id)} act={a} />}</Show>;
        // Test now stands on the state's row; a refusal is said on a line of its own under it.
        const testing = useAct("Not tested");
        const test = <Show when={l().test}>{(a) => <ConnButton connection={str(c().id)} act={a} sends={testing} />}</Show>;
        // Its refusal goes with it: once the health no longer offers it (Try now, Approve check), it is not said again.
        createEffect(
          () => !!l().test,
          (on) => {
            if (!on) testing.setWhy("");
          },
        );
        // Approving a thread's check: here alone, beside "Waiting for approval" and above the check it approves.
        const approve = <Show when={l().approve}>{(a) => <ConnButton connection={str(c().id)} act={a} />}</Show>;
        const b = () => connBackend(c());
        return (
          <LPage lead={str(c().summary).trim() || undefined}>
            <LSection name="Integration" id="con-h">
              <LRows>
                <LRow name="Status" line={l().line || undefined} value={l().word} fault={l().bad} end={l().test ? test : undefined} />
                <Show when={l().fix || l().approve}>
                  <li class="us-row-x">{l().fix ? fix : approve}</li>
                </Show>
                <LRow name="Type" value={backendLabel(c())} />
                <Show when={b().type === "cli" ? b() : null}>
                  {(x) => (
                    <>
                      <LRow name="Program" value={(x() as { program: string }).program} />
                      <Show when={(x() as { skill?: string }).skill}>
                        <LRow name="Skill" value={(x() as { skill?: string }).skill} />
                      </Show>
                    </>
                  )}
                </Show>
                <Show when={b().type === "mcp" ? b() : null}>
                  {(x) => (
                    <>
                      <LRow name="Server" value={(x() as { server: string }).server} />
                      <Show when={(x() as { health_tool?: string }).health_tool}>
                        <LRow name="Health tool" value={(x() as { health_tool?: string }).health_tool} />
                      </Show>
                    </>
                  )}
                </Show>
                <Show when={b().type === "reader"}>
                  <LRow name="Reads" line={connReads(c()) || "Nothing declared"} />
                </Show>
                <LRow name="Runs on" value={runsOnLabel(c(), k.nodes())} />
                {/* A tool connected before integrations is never reached from other machines or sandboxes. */}
                <Show when={b().type === "cli"}>
                  <LRow name="Remote access" line="Reconnect under Integrations" value="Host machine only" class="us-row-lvl" />
                </Show>
                <Show when={b().type !== "reader" || Number(c().last_checked ?? 0)}>
                  <LRow name="Last checked" value={<CheckedAt at={Number(c().last_checked ?? 0)} />} />
                </Show>
                <Show when={b().type === "reader" || k.usedBy(c()).length}>
                  <LRow name="Routines" value={k.users(c())} />
                </Show>
                <Show when={str(c().kind).trim()}>
                  <LRow name="Category" value={str(c().kind).trim()} />
                </Show>
                {/* Quoted as the hub's ask showed it: exactly what Approve check approves. */}
                <Show when={b().type === "cli" && (b() as { health_cmd: string[] }).health_cmd.length ? (b() as { health_cmd: string[] }).health_cmd : null}>
                  {(argv) => <LRow name="Health check" line={<code class="cd">{<ProbeWords argv={argv()} />}</code>} />}
                </Show>
              </LRows>
              <Why why={l().test ? testing.why() : ""} />
            </LSection>
            <UseWhenSection row={c()} />
            <AccessSection target={{ kind: "connection", connection: str(c().id) }} row={c()} name={str(c().name)} />
            <LDanger label={`Remove ${str(c().name)}`} disabled={busy()} why={why()} onPress={() => setRemoving(true)} />
            <Show when={removing()}>
              <StopsDialog
                action="remove"
                target={{ kind: "connection", connection: str(c().id) }}
                title={`Remove ${str(c().name)}?`}
                choices={[
                  { label: "Remove", when: "none", run: () => void act("connection.remove", { connection: str(c().id) }).then(gone) },
                  { label: "Remove its routines", when: "any", run: () => void act("connection.remove", { connection: str(c().id), then: "purge" }).then(gone) },
                  { label: "Keep them off", when: "any", run: () => void act("connection.remove", { connection: str(c().id), then: "keep" }).then(gone) },
                ]}
                onClose={() => setRemoving(false)}
              />
            </Show>
          </LPage>
        );
      }}
    </Show>
  );
}

/** `…/all/<category>`: no page of its own. It chooses that category on the first page, in place of its own address. */
function ChooseCategory(props: { id: string }): JSX.Element {
  onSettled(() => {
    chooseCategory(props.id);
    replaceIntegrations();
  });
  return <></>;
}

/** `…/dia`: no page of its own. Dia is a browser of Your Browser, whose page it opens in place of its own address. */
function ShownUnder(props: { parent: string }): JSX.Element {
  onSettled(() => replaceIntegrations(props.parent));
  return <></>;
}

/**
 * `…/<id>` and `…/<id>/<profile>`: a built-in integration and its profiles, else a custom connection from before. One
 * shown under another (`…/dia`) opens that one's page; its profiles keep their own (`…/dia/<profile>`).
 */
function OnePage(props: { path: string[]; go: AreaProps["go"] }): JSX.Element {
  const catalog = useCatalog();
  const id = () => props.path[0] ?? "";
  const under = () => unifiedParentOf(id());
  return (
    <Show when={!!entryOf(catalog(), id())} fallback={<ConnectionPage id={id()} go={props.go} />}>
      <Show when={props.path[1]} fallback={<Show when={under()} fallback={<IntegrationDetail id={id()} go={props.go} />}>{(parent) => <ShownUnder parent={parent()} />}</Show>}>
        {(profile) => <ProfilePage id={id()} profile={profile()} go={props.go} />}
      </Show>
    </Show>
  );
}

/** `…/plugins/add` and `…/plugins/<plugin>`. */
function PluginPages(props: { path: string[]; go: AreaProps["go"] }): JSX.Element {
  return (
    <Show when={props.path[0] !== "add"} fallback={<AddPlugin go={props.go} />}>
      <PluginDetail id={props.path[0] ?? ""} go={props.go} />
    </Show>
  );
}

/**
 * The area's pages, and the sign-in sheet once for all of them. Drawn again only when the first part of the address
 * changes (P1-4): the Git wizard's steps move its address without making the wizard again, and a profile's page is
 * its integration's part.
 */
export function IntegrationsArea(props: AreaProps): JSX.Element {
  const first = createMemo(() => props.path[0] ?? "");
  return (
    <>
      {(() => {
        const a = first();
        return untrack(() => {
          if (a === "git") return <GitArea path={props.path.slice(1)} go={props.go} root={() => <IntegrationsRoot go={props.go} />} />;
          if (a === "all") return <ChooseCategory id={props.path[1] ?? ""} />;
          if (a === "plugins") return <PluginPages path={props.path.slice(1)} go={props.go} />;
          if (a) return <OnePage path={props.path} go={props.go} />;
          return <IntegrationsRoot go={props.go} />;
        });
      })()}
      <SetupHost />
    </>
  );
}

/** A page's name under the area, Wave B's addresses first, then a custom connection's (`[id]`). */
function integrationsTitle(path: string[]): string {
  const [a, b, ...rest] = path;
  if (!a) return "Integrations";
  if (a === "git") return gitTitle(path.slice(1));
  if (a === "all") return b && categoryOf(b) && !rest.length ? "Integrations" : "Not found";
  if (a === "plugins") {
    if (!b || rest.length) return "Not found";
    if (b === "add") return "Add custom plugin";
    return usePlugins()().find((p) => p.id === b)?.name ?? "Custom plugin";
  }
  const e = entryOf(useCatalog()(), a);
  if (e) {
    if (!b) return entryOf(useCatalog()(), unifiedParentOf(e.id))?.name ?? e.name;
    if (rest.length) return "Not found";
    const r = integrationRows();
    const p = profileBySlug(r.profiles(), e.id, b) ?? profileBySlug(r.profiles(), e.manifestId, b);
    return p ? shownProfileName(e.id, p) : r.loaded() ? "Not found" : e.name;
  }
  return b ? "Not found" : titleOf(connRows().connections(), connRows().loaded(), a, "Integration", (c) => str(c.name));
}

/**
 * Whether a page is a member's own (a plugin, or a custom connection made before Wave B): its bar then says Custom
 * right after its title, as its row does.
 */
function customPage(path: string[]): boolean {
  const [a, b, ...rest] = path;
  if (!a || a === "git" || a === "all" || rest.length) return false;
  if (a === "plugins") return !!b && b !== "add" && usePlugins()().some((p) => p.id === b);
  if (b || entryOf(useCatalog()(), a)) return false;
  return connRows().connections().some((c) => str(c.id) === a);
}

/** What Settings search finds in the area (spec 2): the area, Add custom plugin, each category, built-in and plugin. */
function integrationsIndex(): Array<{ words: string; name: string; path: string[] }> {
  const groupOf = (cat: string, group: string | undefined) => categoryOf(cat)?.groups.find((g) => g.id === group)?.name ?? "";
  // GitHub and GitLab are also found by what the Git page used to be found by.
  const git = (id: string) => (id === "github" || id === "gitlab" ? " git account ssh https" : "");
  return [
    { words: "connect sign in login account app tool plugin connection cli api mcp server servers", name: "Integrations", path: [] },
    { words: "plugin own tool pill-plugin.json agent brief", name: "Add custom plugin", path: ["plugins", "add"] },
    ...CATEGORIES.map((c) => ({ words: c.groups.map((g) => g.name).join(" "), name: c.name, path: ["all", c.id] })),
    // One shown under another (Dia under Your Browser) is found as that one, whose names and tags say it.
    ...useCatalog()().filter((e) => !isUnifiedChild(e.id)).map((e) => ({ words: `${e.line} ${groupOf(e.cat, e.group)} ${others(e).join(" ")} ${e.tags.join(" ")}${git(e.id)}`, name: e.name, path: [e.id] })),
    ...usePlugins()().map((p) => ({ words: `${p.line} plugin ${p.program ?? ""} ${(p.aliases ?? []).join(" ")}`, name: p.name, path: ["plugins", p.id] })),
    // Each custom connection from before by its name, to its page.
    ...connRows().connections().map((c) => ({ words: `${str(c.name)} ${backendLabel(c)} ${str(c.kind)}`, name: str(c.name), path: [str(c.id)] })),
  ];
}

/** Integrations as U5-A's shell mounts it. */
export const integrationsArea: AreaDef = {
  Area: (p) => <IntegrationsArea path={p.path} go={p.go} />,
  title: integrationsTitle,
  index: integrationsIndex,
  says: () => integrationsWaiting(connRows().connections(), gitLeft(gitRows().accounts(), integrationRows().profiles(), useCatalog()()), waveStates()).says,
  waits: () => integrationsWaiting(connRows().connections(), gitLeft(gitRows().accounts(), integrationRows().profiles(), useCatalog()()), waveStates()).waits,
  // The first page (and a category's address, and `git` alone, which open it) is wide: a flat ledger of 1040px (Direction C). Every
  // other page of the area is the reading column.
  wide: (path) => !path.length || path[0] === "all" || (path[0] === "git" && path.length === 1) || gitWide(path[0] === "git" ? path.slice(1) : path),
  // A member's own plugin or custom connection: Custom beside its title, as on its row.
  titleEnd: (path) => (customPage(path) ? <TierChip tier="plugin" /> : undefined),
  // Back from a plugin's pages, a Git account, its Add steps or a connection goes to the area's first page: `git` alone
  // is the same page under another address, so never to it (as `modelsUp` never goes to `models/provider`). A
  // profile goes back to its integration, and a connection's own pages inside an account to that account.
  // A profile of one shown under another (`dia/<profile>`) goes back to that one's page (Your Browser).
  up: (path) => (path[0] === "plugins" || path[0] === "all" || (path[0] === "git" && (path.length <= 2 || path[1] === "add")) ? [] : path.length === 2 && unifiedParentOf(path[0]) ? [unifiedParentOf(path[0])!] : path.slice(0, -1)),
};

/** An item a legacy way in named (`openSystem("Integrations", "git:<id>" | "con:<id>")`), as the address it has now. */
export function legacyItem(key: string | null | undefined): string[] | null {
  const k = str(key);
  if (k.startsWith("git:") && k.length > 4) return ["integrations", "git", k.slice(4)];
  if (k.startsWith("con:") && k.length > 4) return ["integrations", k.slice(4)];
  return null;
}

/** The areas the window's tabs host until Settings 1: read when drawn, so no module waits on another's. */
export const hostedAreas = (): Record<string, AreaDef> => ({ places: placesArea, integrations: integrationsArea, updates: updatesArea, skills: skillsArea });

/**
 * The window's Integrations tab, until Settings 1 gives the areas their addresses. An item a legacy way in opened
 * (`ProjectParts.tsx`: a Git account, a connection) opens at its address once, and the window's detail is let go
 * (P1-7).
 */
export function IntegrationsPart(props: { close?: () => void }): JSX.Element {
  const d = untrack(detail);
  const named = d && d.tab === "Integrations" ? legacyItem(d.id) : null;
  if (named) closeDetail();
  return <HostedSettings start={named ?? ["integrations"]} home="integrations" areas={hostedAreas} close={props.close} />;
}
