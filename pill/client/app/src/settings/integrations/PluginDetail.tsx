// Settings → Integrations: a plugin of the member's own (INTEGRATIONS_UNIFIED_SPEC 7.3; the preview's
// `int-4-profile.js`, its plugin's page).
//
// Its line (its "Custom" chip stands beside its title in the bar: Integrations.tsx, `titleEnd`), then "Approve" as the
// page's one primary while it is in test: agents cannot use it until the member approves it. Health (its state, and
// why), what the plugin is (its kind, where it came from, the machine or hosted server it runs on, the shelf it is listed
// under), once approved the owner's switch for other machines and sandboxes (as an integration's Runs on draws it; never
// on a hosted server), what it can do (its level, where the hub says one), who may use it (each place, as an
// integration's page draws it, each row opening the place's sheet with the levels its manifest offers; while it is in
// test, one line saying to approve it first), then "Technical details", shut: everything its manifest says it runs and
// reaches (PluginRuns.tsx), which Approve's confirm folds the same way under the few facts that decide it. "Remove
// <name>" last.

import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Btn, Confirm, Facts, toast } from "../../kit";
import type { Fact } from "../../kit";
import { Ic } from "../../ui";
import { LActs, LDanger, LEmpty, LPage, LRow, LRows, LSection } from "../DetailParts";
import { LSwitch } from "../Form";
import type { GoTo } from "../areaPage";
import { plainWords } from "../../shell/refusals";
import { PLUGINS_NOT_HERE, connectionOf, hostBlocked, hostConnected, integrationRows, nodeCapabilities, pluginApprove, pluginRemove, profilesOf, reloadCatalog, sandboxesIntegrations, updateConnection, useListsPlugins, useMachines, usePlugins } from "./api";
import { CAN, accessKey, accessSays, categoryOf, levelWord, machineIn, machineName, pluginHealth, policyFor, statusHint } from "./catalog";
import type { ConnectionRow, Health, Level, Machine, PluginRow, PluginRuns } from "./types";
import { AccessRows } from "./AccessRows";
import { AccessSheet, placesUsing, toolAccessSays, usePlaces, wroteOf } from "./AccessSheet";
import type { PlaceRef } from "./AccessSheet";
import { StopsRows, UNHEARD_HOST, othersCannot, othersGate, othersSays, sentence, stopsWith, useWakes, wokenNames } from "./Detail";
import type { ShutWhy } from "./Detail";
import { TechnicalDetails, otherMachinesSays, runsOn } from "./PluginRuns";
import type { OthersAt } from "./PluginRuns";
import { IntegrationIcon } from "./parts";

/** Its kind, as a member reads it. */
export const pluginKind = (p: Pick<PluginRow, "type">): string => (p.type === "mcp" ? "MCP server" : "Command-line tool");

/** The shelf it is listed under: "Software & Cloud, Code", or the category alone. */
export function listedUnder(p: Pick<PluginRow, "cat" | "group">): string {
  const c = categoryOf(p.cat);
  if (!c) return "";
  const g = c.groups.find((x) => x.id === p.group);
  return g ? `${c.name}, ${g.name}` : c.name;
}

/** Who made it (7.3): "Written by Scout" where the hub names the agent, "Added from a file" for a file's, else "". */
export function pluginFrom(p: PluginRow & { from?: string; written_by?: string }): string {
  const by = (p.written_by ?? (p.from && p.from !== "file" ? p.from : "")).trim();
  if (by) return `Written by ${by}`;
  return p.from === "file" || p.file ? "Added from a file" : "";
}

/** Its level (7.3, Can do), where the hub says one, and what that level can do, in Approve's words. */
export const pluginLevel = (p: PluginRow & { level?: string; capability_tier?: string }): string => levelWord(p.level ?? p.capability_tier);
export const pluginCan = (p: PluginRow & { level?: string; capability_tier?: string }): string | undefined => CAN[(p.level ?? p.capability_tier ?? "") as Level];

/** What Access says while the plugin is in test: no place can be given it until it is approved. */
export const APPROVE_FIRST_SAYS = "Approve this plugin to give projects access.";

/** The line under Health's Status: the reason, and what to do about it. */
export const pluginDetailLine = (h: Pick<Health, "word" | "status" | "why">): string | undefined => statusHint(h) || undefined;

/** What the page says where the plugin is not found: the hub lists none yet, or it is gone. */
export const pluginMissingSays = (lists: boolean): string => (lists ? "This plugin is no longer here." : "This hub does not list your own plugins yet.");

/** Who may use it, said as an integration's page says it of a tool with no browser pairing. */
const PLUGIN_AUTH = { auth: "none" } as const;

/** A refusal of Approve or Remove, in words. */
const refusedSays = (reason: string, fallback: string): string =>
  reason === PLUGINS_NOT_HERE ? "This hub cannot change your own plugins yet. Update Pill on it, then try again." : plainWords(reason, fallback) || fallback;

/** The two confirms: approving it, and removing it. */
export const approveSays = (name: string) => ({ title: `Approve ${name}?`, lead: "Agents can use it wherever you give it access.", ok: "Approve" });
export const removePluginSays = (name: string, machine: string) => ({ title: `Remove ${name}?`, lead: `Agents can no longer use it. Its files stay on ${machine}.`, ok: "Remove" });

/**
 * Whether other machines and sandboxes may use it, as the hub reads it: on by default, whatever its mode or manifest;
 * the owner's `proxy_allowed: false` on its connection is the only off.
 */
export const pluginProxyOn = (_p: Pick<PluginRow, "runs">, k: Pick<ConnectionRow, "proxy_allowed"> | undefined): boolean => k?.proxy_allowed !== false;

/**
 * Whether it runs on a machine of the owner's (the switch's to open), not on a hosted server. Only where the row says
 * what it runs: the owner's list alone carries it, and another member is never shown a switch read without it.
 */
export const pluginHosted = (p: Pick<PluginRow, "runs">): boolean => !!p.runs && p.runs.mode !== "remote_mcp";

/**
 * Whether a call from elsewhere needs its machine to hold it in its own sandbox (Ruling 42), as the hub holds it: a
 * tool's run from another machine always is (`proxied`). An MCP server is not gated here: one its manifest keeps to its
 * own machine (Dia) runs unconfined for whoever its owner lets in, and the hub takes the owner's word on either.
 */
export const pluginNeedsSandbox = (p: Pick<PluginRow, "runs">): boolean => p.runs?.mode !== "stdio_mcp";

/**
 * Whether a call from elsewhere lets it in on its machine, as the hub decides it: a machine that is gone (no longer
 * listed, once the machines have come) never does, whatever its mode (m4); then a tool's waits on that machine's
 * sandbox (Ruling 42), and an MCP server's does not.
 */
export function pluginLetsIn(p: Pick<PluginRow, "runs">, node: string, machines: readonly Pick<Machine, "id">[], loaded: boolean, sandboxes: (node: string, offline: boolean) => boolean | undefined): boolean {
  if (loaded && !machines.some((m) => m.id === node)) return false;
  return !pluginNeedsSandbox(p) || sandboxes(node, p.runs?.offline === true) === true;
}

/** Why a call from elsewhere is let in on its machine by nothing the owner says (`pluginLetsIn`), or undefined where it is let in. */
export function pluginShut(p: Pick<PluginRow, "runs">, node: string, machines: readonly Machine[], loaded: boolean): ShutWhy | undefined {
  if (pluginLetsIn(p, node, machines, loaded, sandboxesIntegrations)) return undefined;
  const m = machines.find((x) => x.id === node);
  return !m && loaded ? "gone" : hostBlocked(nodeCapabilities(node), hostConnected(m));
}

/**
 * What the details say of other machines before its machine is looked at: the owner's switch on an approved plugin (on,
 * as the hub has it by default, until its connection is read), else that approving is what lets them. Never of its
 * health: one in test on a machine that is offline or gone is still in test, and `pluginShut` says why none is let in.
 */
export const pluginOthersAt = (p: Pick<PluginRow, "state" | "runs">, loaded: boolean, k: Pick<ConnectionRow, "proxy_allowed"> | undefined): OthersAt =>
  p.state === "ok" && (!loaded || k) ? (pluginProxyOn(p, k) ? "on" : "off") : "test";

/**
 * What Approve's confirm says unfolded, all that decides it in plain words: its kind, where it runs, the most it can do
 * (where the hub says it), and whether approving lets other machines use it, as its machine stands (never of a hosted
 * server, which is on none).
 */
export function approveFacts(p: PluginRow, machine: string, shut?: ShutWhy): Fact[] {
  const can = pluginCan(p);
  return [
    { k: "Kind", v: pluginKind(p) },
    { k: "Runs on", v: runsOn(p.runs, machine) },
    ...(can ? [{ k: "Can do", v: can }] : []),
    ...(pluginHosted(p) ? [{ k: "Other machines", ...otherMachinesSays("on", machine, p.runs, shut) }] : []),
  ];
}

/**
 * The confirm before other machines may use it again. One kept to its own machine (`local_host_only`) says it acts
 * with that machine's own access there, as an integration's own confirm says it (`othersAsk`).
 */
export const pluginOthersAsk = (name: string, machine: string, runs?: Pick<PluginRuns, "mode" | "local_host_only">) => ({
  title: "Let other machines use it?",
  lead: runs?.local_host_only
    ? `${name} acts with the access ${machine} has. Agents on another machine or in a cloud sandbox can then use it ${runs.mode === "stdio_mcp" ? `on ${machine} through Pill` : `through Pill, held in its sandbox on ${machine}`}. They still need access to it.`
    : `Agents on another machine or in a cloud sandbox can then use ${name} through Pill, on ${machine}. They still need access to it.`,
  ok: "Allow",
});

/**
 * Why Approve was refused, over its technical details and brought into sight: under them (where the confirm says a
 * refusal) it would be off the end of a long open list.
 */
function Refused(props: { why: string }): JSX.Element {
  let el: HTMLElement | undefined;
  createEffect(
    () => props.why,
    (why) => {
      if (why) requestAnimationFrame(() => el?.scrollIntoView({ block: "nearest" }));
    },
  );
  return (
    <Show when={props.why}>
      <p class="u-note fault" role="alert" ref={(x: HTMLElement) => (el = x)}>
        <Ic i="i-fault" class="u-ic" />
        <span>{props.why}</span>
      </p>
    </Show>
  );
}

/** A plugin's page. */
export function PluginDetail(props: { id: string; go: GoTo }): JSX.Element {
  const plugins = usePlugins();
  const lists = useListsPlugins();
  const plugin = createMemo(() => plugins().find((p) => p.id === props.id));
  return (
    <Show
      when={plugin()}
      fallback={
        <LPage>
          {/* Nothing until the hub has answered; then whether it lists plugins at all. */}
          <Show when={lists() !== undefined}>
            <LEmpty text={pluginMissingSays(lists() === true)} />
          </Show>
        </LPage>
      }
    >
      <Page p={plugin()!} go={props.go} />
    </Show>
  );
}

function Page(props: { p: PluginRow; go: GoTo }): JSX.Element {
  const machines = useMachines();
  const rows = integrationRows();
  const places = usePlaces();
  const p = () => props.p;
  const h = () => pluginHealth(p(), machines());
  const here = () => machineName(machines(), p().node);
  const hereIn = () => machineIn(machines(), p().node);
  const profiles = () => profilesOf(rows.profiles(), p().id);
  // Approved and connected: access can be given. Approved with its connection gone (disconnected by hand), Approve
  // connects it again; a plugin that no longer passes its checks is only removed.
  const conn = () => connectionOf(rows.connections(), p().id);
  const connected = () => !!conn();
  // The routines its triggers wake stop with it: a plugin goes by its whole id.
  const wakes = useWakes(() => ({ id: p().id, manifestId: p().id, triggers: [] }));
  // Only once the record's rows are read: never "approve it first" for a moment on a plugin given access already.
  const usable = () => p().state === "ok" && rows.loaded() && connected();
  const approvable = () => p().state !== "error" && !h().fault && (p().state === "test" || (p().state === "ok" && rows.loaded() && !connected()));

  const [approving, setApproving] = createSignal(false);
  const [removing, setRemoving] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const approve = async () => {
    // Cleared first, so the same refusal twice is said, and brought into sight, twice.
    setWhy("");
    setBusy(true);
    const a = await pluginApprove(p().id);
    setBusy(false);
    if (!a.ok) return void setWhy(refusedSays(a.reason, "Not approved"));
    setApproving(false);
    reloadCatalog();
    toast(`${p().name} approved`);
  };
  const remove = async () => {
    const name = p().name;
    setBusy(true);
    const a = await pluginRemove(p().id);
    setBusy(false);
    if (!a.ok) return void setWhy(refusedSays(a.reason, "Not removed"));
    setRemoving(false);
    reloadCatalog();
    toast(`${name} removed`);
    props.go("integrations");
  };

  // Other machines and sandboxes (Ruling 42, as an integration's Runs on): the owner's switch, drawn once it is approved
  // and connected, on a machine of the owner's. On by default; off only where the owner turned it off.
  const proxyOn = () => pluginProxyOn(p(), conn());
  const hosts = () => (p().node ? [p().node!] : []);
  // A machine that is gone shuts it before an MCP server's pass on the sandbox is read (m4).
  const gate = () => othersGate(hosts(), (n) => pluginLetsIn(p(), n, machines(), machines.loaded(), sandboxesIntegrations));
  const blocked = () =>
    gate().cannot.map((id) => {
      const m = machines().find((x) => x.id === id);
      const gone = !m && machines.loaded();
      return { name: m?.name ?? (gone ? machineIn(machines(), id) : UNHEARD_HOST), why: gone ? ("gone" as const) : hostBlocked(nodeCapabilities(id), hostConnected(m)) };
    });
  // What its Technical details and Approve's confirm say of other machines: the owner's switch once it is approved, else
  // that approving lets them; and why its machine lets none in, whatever either says.
  const othersAt = () => pluginOthersAt(p(), rows.loaded(), conn());
  const shut = () => (p().node ? pluginShut(p(), p().node!, machines(), machines.loaded()) : "unknown");
  const listed = () => hosts().flatMap((id) => machines().find((m) => m.id === id)?.name ?? []);
  const othersLine = () => (gate().open ? othersSays(PLUGIN_AUTH, proxyOn(), [hereIn()]) : othersCannot(PLUGIN_AUTH, blocked(), listed()));
  const [asking, setAsking] = createSignal(false);
  const [askBusy, setAskBusy] = createSignal(false);
  const [askWhy, setAskWhy] = createSignal("");
  const allow = async () => {
    // Its connection gone while the confirm was open: nothing left to allow.
    const k = conn();
    if (!k) return void setAsking(false);
    setAskBusy(true);
    const a = await updateConnection({ connection: k.id, proxy_allowed: true });
    setAskBusy(false);
    if (!a.ok) return void setAskWhy(plainWords(a.reason, "Not allowed") || "Not allowed");
    setAsking(false);
    toast("Other machines can use it");
  };
  const flip = async (on: boolean) => {
    // Turning it on asks first, and the switch stays off until it is agreed; turning it off holds at once.
    if (on) {
      setAskWhy("");
      setAsking(true);
      return true;
    }
    const k = conn();
    return k ? wroteOf(await updateConnection({ connection: k.id, proxy_allowed: false })) : "Not saved";
  };

  const [place, setPlace] = createSignal<PlaceRef | null>(null);
  const [placeOpen, setPlaceOpen] = createSignal(false);
  let placeRow: (() => HTMLElement | null) | undefined;

  return (
    <LPage>
      {/* Its head, as a built-in's page draws it: its own icon (the puzzle glyph when it has none), then its line. */}
      <div class="um-int-intro">
        <div class="um-int-intro-in">
          <IntegrationIcon kind="plugin" svg={p().iconSvg} size={36} />
          <div class="um-int-intro-copy">
            <Show when={sentence(p().line)}>{(l) => <p class="um-int-lead">{l()}</p>}</Show>
          </div>
        </div>
      </div>
      <Show when={approvable()}>
        <LActs>
          <Btn
            kind="pri"
            onClick={() => {
              setWhy("");
              setApproving(true);
            }}
          >
            Approve
          </Btn>
        </LActs>
      </Show>
      <LSection name="Health" id="plg-health">
        <LRows label="Health">
          <LRow name="Status" line={pluginDetailLine(h())} value={h().word} fault={h().fault} />
        </LRows>
      </LSection>
      <LSection name="Plugin" id="plg-facts">
        <LRows label="Plugin">
          <LRow name="Kind" value={pluginKind(p())} />
          <Show when={pluginFrom(p())}>{(x) => <LRow name="From" value={x()} />}</Show>
          <LRow name={p().runs?.mode === "remote_mcp" ? "Runs on" : "Machine"} value={runsOn(p().runs, here())} />
          <Show when={listedUnder(p())}>{(x) => <LRow name="Listed under" value={x()} />}</Show>
        </LRows>
      </LSection>
      <Show when={usable() && pluginHosted(p())}>
        <LSection name="Runs on" id="plg-host">
          <LRows label="Runs on">
            <LSwitch name="Other machines and sandboxes" checked={proxyOn()} disabled={!gate().open && !proxyOn()} onChange={flip} />
          </LRows>
          <p class={gate().open ? "um-int-say" : "um-int-say um-int-cannot"}>{othersLine()}</p>
        </LSection>
      </Show>
      <Show when={pluginLevel(p())}>
        {(x) => (
          <LSection name="Can do" id="plg-level">
            <LRows label="Can do">
              <LRow name="Level" line={pluginCan(p())} value={x()} />
            </LRows>
          </LSection>
        )}
      </Show>
      <Show when={p().state !== "error"}>
        <LSection name="Access" id="plg-access">
          {/* In test (or with its connection gone) it is connected nowhere: no place is given it until it is approved. */}
          <Show when={usable()} fallback={<Show when={rows.loaded()}><LEmpty text={APPROVE_FIRST_SAYS} /></Show>}>
            <AccessRows
              of={p().name}
              places={places()}
              says={(pl) => (profiles().length ? accessSays(policyFor(rows.policies(), pl.place, p().id), profiles()) : toolAccessSays(policyFor(rows.policies(), pl.place, p().id), p().levels ?? []))}
              alike={(pl) => accessKey(policyFor(rows.policies(), pl.place, p().id), profiles(), profiles().length > 0 || (p().levels ?? []).length > 0)}
              onOpen={(pl, row) => {
                placeRow = row;
                setPlace(pl);
                setPlaceOpen(true);
              }}
            />
          </Show>
        </LSection>
      </Show>
      {/* What only a few ever open, after all that is set here: opening it moves nothing but Remove. Each plugin's own,
          so going straight to another's page finds it shut. */}
      <Show when={p().id} keyed>
        <TechnicalDetails runs={p().runs} machine={here()} others={othersAt()} shut={shut()} program={p().program} file={p().file} hash={p().manifest_sha256} />
      </Show>
      <LDanger
        label={`Remove ${p().name}`}
        onPress={() => {
          setWhy("");
          setRemoving(true);
        }}
      />
      <Confirm open={approving()} title={approveSays(p().name).title} lead={approveSays(p().name).lead} ok="Approve" busy={busy()} onOk={() => void approve()} onCancel={() => setApproving(false)}>
        {/* What decides it in plain words, then all of what the hub keeps and the member approves, folded. */}
        <div class="um-int-approve-cf">
          <Facts label={p().name} facts={approveFacts(p(), here(), shut())} />
          <Refused why={why()} />
          <TechnicalDetails runs={p().runs} machine={here()} others="on" shut={shut()} program={p().program} file={p().file} hash={p().manifest_sha256} />
        </div>
      </Confirm>
      <Confirm open={asking()} title={pluginOthersAsk(p().name, hereIn(), p().runs).title} lead={pluginOthersAsk(p().name, hereIn(), p().runs).lead} ok="Allow" busy={askBusy()} why={askWhy()} onOk={() => void allow()} onCancel={() => setAsking(false)} />
      <Confirm open={removing()} title={removePluginSays(p().name, hereIn()).title} lead={removePluginSays(p().name, hereIn()).lead} ok="Remove" danger busy={busy()} why={why()} onOk={() => void remove()} onCancel={() => setRemoving(false)}>
        <StopsRows groups={stopsWith(placesUsing(places(), rows.policies(), p().id, profiles()).map((pl) => pl.name), wokenNames(wakes()))} />
      </Confirm>
      <Show when={usable() && place()}>
        {(pl) => <AccessSheet open={placeOpen()} onClose={() => setPlaceOpen(false)} integration={p().id} name={p().name} levels={p().levels ?? []} profiles={profiles()} place={pl()} returnTo={() => placeRow?.() ?? null} />}
      </Show>
    </LPage>
  );
}
