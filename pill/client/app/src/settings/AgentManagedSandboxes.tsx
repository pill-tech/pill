// Settings, Places, Cloud sandboxes: Agent-Managed servers (Wave AMN-3; wiki architecture/agent-managed-cloud-nodes).
// One flat row per integration with a server attached now (its icon, its name, the `Agent Managed` chip, how many are
// active), and nothing at all while there are none. Each leads to `#/settings/places/sandboxes/managed/<integration>`:
// every server it attached, as facts (never prose), with Open thread, Pause or Resume and Disconnect. Read from
// `places.list`'s `agent_managed_sandboxes`, again as an Agent-Managed node row changes and every few seconds while a
// page shows them.

import { For, Show, createEffect, createMemo, createSignal, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { useModel } from "../model";
import { go as goApp } from "../route";
import { read, send, useHealth, useRows } from "../sync";
import { terminalOffered } from "../terminal/offered";
import { Ic, str } from "../ui";
import { toast } from "../kit/Toast";
import { LActs, LEmpty, LPage, LRow, LRows, LSection, StatePill } from "./DetailParts";
import { Confirm, since, useSecond } from "./Overlay";
import { leaveSettings, shared } from "./areaPage";
import type { GoTo } from "./areaPage";
import { hubWords } from "./AttachPlugin";
import { ThreadName } from "./ThreadLink";
import { IntegrationIcon } from "./integrations/parts";
import { INTEGRATION_ICONS } from "./integrations/icons.gen";
import { useCatalog } from "./integrations/api";
import { entryOf } from "./integrations/catalog";
import { TRANSPORT_WORDS, capacityParts, catalogSlug, disconnectSays, disconnectedToast, lifecycleWord, managedGroupsOf, pauseAction, serverStateWord, serverUp, serversWords } from "./agentManaged";
import type { ManagedGroup, ManagedServer } from "./agentManaged";
import { awaySaid, machineHealth } from "./placesWords";
import "../design/agent-managed.css";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";

// ------------------------------------------------------------------------------------------------ the one book

/** What `places.list` last said of Agent-Managed servers, shared by every page and title of the area. */
// `failed`: the last read did not answer (a hub away, a refusal). Servers read before stay on their page until a read
// succeeds; a page with none drawn shows "Couldn't load servers" with Retry rather than "None attached".
const [book, setBook] = createSignal<{ loaded: boolean; failed: boolean; groups: ManagedGroup[] }>({ loaded: false, failed: false, groups: [] }, { ownedWrite: true });

/** Every integration's name once read: a page whose last server was disconnected keeps its title. */
const seenNames = new Map<string, string>();

let reads = 0;
/** Reads them again; a later read wins over one that comes back late. */
export async function loadManaged(): Promise<void> {
  const mine = ++reads;
  try {
    const a = await read<unknown>("places.list");
    if (mine !== reads) return;
    const groups = managedGroupsOf(a);
    for (const g of groups) seenNames.set(g.integrationId, g.integrationName);
    setBook({ loaded: true, failed: false, groups });
  } catch {
    if (mine === reads) setBook((b) => ({ ...b, loaded: true, failed: true }));
  }
}

/**
 * Read once for the app's life, and again whenever an Agent-Managed node row comes, goes or changes state (attached,
 * paused, disconnected elsewhere), so a title or a search finds them before a page has drawn.
 */
const watched = shared(() => {
  const nodes = useRows("node", () => ({ kind: "node" }));
  const key = createMemo(() =>
    nodes()
      .filter((n) => !!n.agent_managed)
      .map((n) => `${str(n.id)}:${n.revoked ? 1 : 0}:${str(n.state)}`)
      .join(","),
  );
  createEffect(key, () => void loadManaged());
  return true;
});

/** The groups as read now, the node rows watched. */
export function managedGroups(): ManagedGroup[] {
  watched();
  return book().groups;
}

/** Whether the first read has answered: a group missing before then is not yet known to be gone. */
export const managedLoaded = (): boolean => (watched(), book().loaded);

/** While a page shows them: read again every 10 seconds the page is in sight (whether each is up, its sessions). */
function usePoll(): void {
  onSettled(() => {
    let t: ReturnType<typeof setInterval> | undefined;
    const sync = () => {
      if (!document.hidden && !t) t = setInterval(() => void loadManaged(), 10_000);
      else if (document.hidden && t) {
        clearInterval(t);
        t = undefined;
      }
    };
    const shown = () => {
      if (!document.hidden) void loadManaged();
      sync();
    };
    document.addEventListener("visibilitychange", shown);
    void loadManaged();
    sync();
    return () => {
      document.removeEventListener("visibilitychange", shown);
      if (t) clearInterval(t);
    };
  });
}

/** A group's page title: its integration's name, kept once its last server is disconnected; else the chip's word. */
export function managedTitle(integration: string): string {
  const g = managedGroups().find((x) => x.integrationId === integration);
  return g?.integrationName ?? seenNames.get(integration) ?? t("settings.agentManagedSandboxes.agentManaged");
}

/** What Settings' search finds here: each integration with servers attached now. */
export function managedIndex(): Array<{ words: string; name: string; path: string[] }> {
  return managedGroups().map((g) => ({ words: `${g.integrationName} agent managed servers sandboxes vps`, name: g.integrationName, path: ["sandboxes", "managed", g.integrationId] }));
}

// ------------------------------------------------------------------------------------------------ parts

/** The `Agent Managed` chip: the one word that sets these apart from the providers. */
export function ManagedChip(): JSX.Element {
  return <span class="amn-chip">{t("settings.agentManagedSandboxes.agentManaged")}</span>;
}

/** An integration's icon on its tile: its catalog's own, else the cloud mark (a member's own plugin). */
function ManagedIcon(props: { integration: string; size?: 28 | 36 }): JSX.Element {
  const catalog = useCatalog();
  const slug = () => entryOf(catalog(), props.integration)?.id ?? catalogSlug(props.integration);
  return (
    <Show
      when={INTEGRATION_ICONS[slug()]}
      fallback={
        <span class="um-int-ic amn-ic" data-size={String(props.size ?? 28)} aria-hidden="true">
          <Ic i="h-sandbox" />
        </span>
      }
    >
      <IntegrationIcon id={slug()} size={props.size ?? 28} />
    </Show>
  );
}

/** The parts of a value drawn apart by a gap (never a character), a screen reader hearing a comma between each. */
function Parts(props: { parts: string[] }): JSX.Element {
  return (
    <span class="amn-parts">
      {props.parts.map((t, i) => (
        <>
          {i > 0 ? <span class="u-sr">, </span> : null}
          <span>{t}</span>
        </>
      ))}
    </span>
  );
}

const toManaged = (go: GoTo, integration: string) => go("places", ["sandboxes", "managed", integration]);

/**
 * One row per integration with a server attached now, for a list of Cloud sandboxes (`LRows`): nothing while there
 * are none, never an empty row.
 */
export function ManagedRows(props: { go: GoTo }): JSX.Element {
  return (
    <For each={managedGroups()} keyed={(g) => g.integrationId}>
      {(g) => (
        <LRow
          class="amn-row"
          data={{ "data-amn": g().integrationId }}
          lead={<ManagedIcon integration={g().integrationId} />}
          name={g().integrationName}
          line={<ManagedChip />}
          value={serversWords(g().active)}
          label={t("settings.agentManagedSandboxes.agentManaged2", { integrationName: g().integrationName, servers: serversWords(g().active) })}
          onOpen={() => toManaged(props.go, g().integrationId)}
        />
      )}
    </For>
  );
}

/** Whether any integration has a server attached now. */
export const hasManaged = (): boolean => managedGroups().length > 0;

// ------------------------------------------------------------------------------------------------ the page

/** `#/settings/places/sandboxes/managed/<integration>`: every server the integration attached, with what can be done. */
export function ManagedPage(props: { integration: string; go: GoTo }): JSX.Element {
  usePoll();
  const group = () => managedGroups().find((g) => g.integrationId === props.integration);
  // The page's own column, as Cloud sandboxes' (its facts read across, never spread to the frame's edge); the shell's
  // title already names the integration, so the head says only what sets it apart: its mark, the chip, the count.
  return (
    <LPage label={managedTitle(props.integration)}>
      <Show
        when={group()}
        fallback={
          <LSection find="Servers" name={t("settings.agentManagedSandboxes.servers")}>
            <Show
              when={!book().failed}
              fallback={<LEmpty text={t("settings.agentManagedSandboxes.couldntLoadServers")} action={{ label: t("settings.updates.retry"), onPress: () => void loadManaged() }} />}
            >
              <LEmpty text={book().loaded ? t("settings.agentManagedSandboxes.noneAttached") : t("settings.agentManagedSandboxes.loadingServers")} action={book().loaded ? { label: t("settings.agentManagedSandboxes.backCloudSandboxes"), onPress: () => props.go("places", ["sandboxes"]) } : undefined} />
            </Show>
          </LSection>
        }
      >
        {(g) => (
          <>
            <div class="amn-head">
              <ManagedIcon integration={g().integrationId} size={36} />
              <ManagedChip />
              <span class="amn-count">{serversWords(g().active)}</span>
            </div>
            <For each={g().servers} keyed={(s) => s.id}>
              {(s) => <ServerSection s={s()} integrationName={g().integrationName} />}
            </For>
          </>
        )}
      </Show>
    </LPage>
  );
}

/** One server: its state, kind, identity, owner and activity as facts, then its actions. */
function ServerSection(props: { s: ManagedServer; integrationName: string }): JSX.Element {
  const m = useModel();
  const now = useSecond();
  const s = () => props.s;
  const project = () => m.projects().find((p) => str(p.id) === s().ownerProject);
  const health = useHealth();
  const row = () => machineHealth(health(), { id: s().id, name: s().name });
  const word = () => serverStateWord(s(), row());
  // The state's own "up", so its word, Last seen and Terminal never disagree while the list is a few seconds old.
  const online = () => serverUp(s(), row());
  const [busy, setBusy] = createSignal(false);
  const [asking, setAsking] = createSignal(false);
  const [why, setWhy] = createSignal("");
  /** A command sent for this server: its output, or the refusal in the page's words (also kept for the confirm). */
  const act = async (name: string, args: Record<string, unknown>, fallback: string): Promise<{ ok: true; output: Record<string, unknown> } | { ok: false; reason: string }> => {
    setBusy(true);
    try {
      const a = await send(name, args).answer;
      if (!a.ok) {
        const reason = hubWords((a as { reason?: unknown }).reason, fallback) || fallback;
        setWhy(reason);
        return { ok: false, reason };
      }
      return { ok: true, output: ((a as { output?: unknown }).output ?? {}) as Record<string, unknown> };
    } catch {
      const reason = t("settingsInline.settings.couldntReachHubTryAgain");
      setWhy(reason);
      return { ok: false, reason };
    } finally {
      setBusy(false);
    }
  };
  const pause = async () => {
    const p = pauseAction(s());
    const r = await act(p.command, { node: s().id }, p.word === t("settingsInline.projectPage.pause2") ? t("settings.updates.notPaused") : t("settings.updates.notResumed"));
    if (r.ok) void loadManaged();
    else toast({ text: r.reason, tone: "fault" });
  };
  const disconnect = async () => {
    const r = await act("node.detach_agent_managed", { node: s().id }, t("settingsInline.agentManagedSandboxes.notDisconnected"));
    if (!r.ok) return;
    setAsking(false);
    toast({ text: disconnectedToast(s(), props.integrationName) });
    void loadManaged();
  };
  const openThread = () => {
    leaveSettings();
    goApp({ project: s().ownerProject || null, screen: { kind: "thread", id: s().ownerThread } });
  };
  const says = () => disconnectSays(s(), props.integrationName);
  const up = () => (s().createdAt ? since(s().createdAt, now()) : "");
  return (
    // Its own head, never a section's eyebrow: a server's label is an identifier, kept as written (no uppercase).
    <section class="amn-srv" data-amn-srv={s().id} aria-labelledby={`amn-${s().id}`}>
      <div class="amn-srv-h">
        <h2 class="amn-srv-n" id={`amn-${s().id}`} title={s().label}>
          {s().label}
        </h2>
        <StatePill word={word()} ok={word() === t("settingsInline.projectPage.running")} bad={word() === awaySaid()} />
      </div>
      <LRows label={t("settings.agentManagedSandboxes.facts", { label: s().label })}>
        <LRow find="Kind" name={t("settings.places.kind")} value={<Parts parts={[lifecycleWord(s()), TRANSPORT_WORDS[s().transport]]} />} />
        <Show when={s().externalId}>
          <LRow find="Server ID" name={t("settings.agentManagedSandboxes.serverId")} value={<span class="amn-id">{s().externalId}</span>} />
        </Show>
        <Show when={s().host}>
          <LRow find="Address" name={t("settingsInline.devices.address")} value={<span class="amn-id">{s().host}</span>} />
        </Show>
        <Show when={s().os}>
          <LRow find="System" name={t("settings.devices.system")} value={s().os} />
        </Show>
        <Show when={capacityParts(s()).length}>
          <LRow find="Capacity" name={t("settings.agentManagedSandboxes.capacity")} value={<Parts parts={capacityParts(s())} />} />
        </Show>
        <Show when={project()}>{(p) => <LRow find="Project" name={t("settings.sandboxes.project2")} value={str(p().name)} />}</Show>
        <Show when={s().ownerThread}>
          <LRow find="Thread" name={t("settingsInline.sandboxes.thread")} end={<ThreadName id={s().ownerThread} project={s().ownerProject} class="sbxt" />} />
        </Show>
        <LRow find="Sessions" name={t("settings.agentManagedSandboxes.sessions")} value={<span class="amn-num">{String(s().sessions)}</span>} />
        <Show when={up()}>
          <LRow find="Attached" name={t("settings.agentManagedSandboxes.attached")} value={up()} />
        </Show>
        <Show when={!online() && s().lastSeen}>
          <LRow find="Last seen" name={t("settingsInline.devices.lastSeen")} value={since(s().lastSeen, now())} />
        </Show>
      </LRows>
      <LActs>
        <Show when={s().ownerThread}>
          <button type="button" class="u-btn" onClick={openThread}>
            {t("settingsInline.agentManagedSandboxes.openThread")}
          </button>
        </Show>
        {/* A shell on the server in the standalone Terminal, while it is up. */}
        <Show when={online() && terminalOffered()}>
          <button type="button" class="u-btn" aria-label={t("settings.agentManagedSandboxes.openTerminal", { label: s().label })} onClick={() => (leaveSettings(), goApp({ project: null, screen: { kind: "terminal", node: s().id } }))}>
            {t("settings.places.terminal")}
          </button>
        </Show>
        <button type="button" class="u-btn" disabled={busy()} aria-label={`${pauseAction(s()).word} ${s().label}`} onClick={() => void pause()}>
          {pauseAction(s()).word}
        </button>
        <button type="button" class="u-btn danger" disabled={busy()} aria-label={t("settings.agentManagedSandboxes.disconnect", { label: s().label })} onClick={() => (setWhy(""), setAsking(true))}>
          {t("settingsInline.agentManagedSandboxes.disconnect2")}
        </button>
      </LActs>
      <Confirm open={asking()} title={says().title} lead={says().lead} ok={says().ok} strong busy={busy()} why={why()} onOk={() => void disconnect()} onCancel={() => (setAsking(false), setWhy(""))} />
    </section>
  );
}
