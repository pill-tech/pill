// Settings → Integrations: a plugin of the member's own (INTEGRATIONS_UNIFIED_SPEC 7.3; the preview's
// `int-4-profile.js`, its plugin's page).
//
// Its line (its "Custom" chip stands beside its title in the bar: Integrations.tsx, `titleEnd`), then "Approve" as the
// page's one primary while it is in test: agents cannot use it until the member approves it. Health (its state, and why), what the plugin is (its kind, its program and
// file as code, where it came from, the machine it is on, the shelf it is listed under), once approved the owner's switch
// for other machines and sandboxes (as an integration's Runs on draws it; never on a hosted server), what it runs (its
// command line, variables, install, triggers, whether other machines may call it, as the switch says, and its
// manifest's hash; Approve's confirm repeats the parts that decide it), what it can do (its level,
// where the hub says one), who may use it (each place, as an integration's page draws it, each row opening the
// place's sheet with the levels its manifest offers; while it is in test, one line saying to approve it first), and
// "Remove <name>" last.

import { For, Show, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Btn, Confirm, Facts, toast } from "../../kit";
import { LActs, LDanger, LEmpty, LPage, LRow, LRows, LSection } from "../DetailParts";
import { LSwitch } from "../Form";
import type { GoTo } from "../areaPage";
import { plainWords } from "../../shell/refusals";
import { PLUGINS_NOT_HERE, connectionOf, hostBlocked, hostConnected, integrationRows, nodeCapabilities, pluginApprove, pluginRemove, profilesOf, reloadCatalog, sandboxesIntegrations, updateConnection, useListsPlugins, useMachines, usePlugins } from "./api";
import { accessKey, accessSays, categoryOf, levelWord, machineIn, machineName, pluginHealth, policyFor, statusHint } from "./catalog";
import type { ConnectionRow, Health, Machine, PluginRow, PluginRuns } from "./types";
import { AccessRows } from "./AccessRows";
import { AccessSheet, placesUsing, toolAccessSays, usePlaces, wroteOf } from "./AccessSheet";
import type { PlaceRef } from "./AccessSheet";
import { StopsRows, UNHEARD_HOST, othersCannot, othersGate, othersSays, sentence, stopsWith, useWakes, wokenNames } from "./Detail";
import { PluginRunsSection, runsFacts } from "./PluginRuns";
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

/** Its level (7.3, Can do), where the hub says one. */
export const pluginLevel = (p: PluginRow & { level?: string; capability_tier?: string }): string => levelWord(p.level ?? p.capability_tier);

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
export const approveSays = (name: string, machine: string, hosted = false) => ({
  title: `Approve ${name}?`,
  // A hosted server runs on no machine of the member's.
  lead: hosted ? "Agents can use it wherever you give it access." : `Agents can use it wherever you give it access. It runs on ${machine}.`,
  ok: "Approve",
});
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
          {/* What it runs says its program, with its arguments: a hub that says nothing of it, here. */}
          <Show when={!p().runs && p().program}>{(x) => <LRow name="Program" end={<code>{x()}</code>} />}</Show>
          <Show when={p().file}>{(x) => <LRow name="File" end={<code>{x()}</code>} />}</Show>
          <Show when={pluginFrom(p())}>{(x) => <LRow name="From" value={x()} />}</Show>
          <LRow name="Machine" value={here()} />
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
      {/* Other machines says what holds now: the switch's word, while it is usable on a machine of the owner's that can
          hold a call from elsewhere; until it is approved, that approving is what opens it. A hosted server's says the hub
          calls it for every machine. */}
      <PluginRunsSection runs={p().runs} machine={here()} hash={p().manifest_sha256} proxyAllowed={usable() && pluginHosted(p()) && proxyOn() && gate().open} pending={approvable()} id="plg-runs" />
      <Show when={pluginLevel(p())}>
        {(x) => (
          <LSection name="Can do" id="plg-level">
            <LRows label="Can do">
              <LRow name="Level" value={x()} />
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
      <LDanger
        label={`Remove ${p().name}`}
        onPress={() => {
          setWhy("");
          setRemoving(true);
        }}
      />
      <Confirm open={approving()} title={approveSays(p().name, hereIn()).title} lead={approveSays(p().name, hereIn(), p().runs?.mode === "remote_mcp").lead} ok="Approve" busy={busy()} why={why()} onOk={() => void approve()} onCancel={() => setApproving(false)}>
        {/* What it will run, as the hub keeps it: what the member approves. */}
        <Show when={p().runs}>
          {(r) => (
            <div class="um-int-runs-cf">
              <Facts label="What it runs" facts={runsFacts(r(), { machine: here(), hash: p().manifest_sha256, brief: true })} />
            </div>
          )}
        </Show>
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
