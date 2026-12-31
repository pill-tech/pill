// Isolated VMs (`#/settings/isolated-vms`; wiki design/isolated-vms-settings): a small computer inside a paired machine
// for each thread. With one machine the area opens on its settings; with more, on where new threads start, the machines
// and every VM up now, each machine's settings a page of its own (`isolated-vms/<node>`). How a machine stands is read
// in one place (`vmStand`), so its page, the list of machines, Places' row and the list of settings say the same.

import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { ActiveVm, Row, VmNetwork, VmView } from "@pill/sync";
import { VM_SLEEP_MINUTES, allTargets, isMachine, memoryGb, reachOf, sleepMinutes, vmOf, withCurrent } from "@pill/sync";
import { useModel } from "../model";
import { lineDown, link, read, send, useRow, useRows, useRowsLoaded } from "../sync";
import { onHubSwitch } from "../shell/hubSwitch";
import { plainWords } from "../shell/refusals";
import { unlistedTarget } from "../thread/execLocation";
import { failoverSaid, offeredChain } from "../thread/failover";
import { targetSaid } from "../thread/targetSaid";
import { reasonSaid } from "./targetReason";
import { Ic, iso, str } from "../ui";
import { Seg } from "../kit/Field";
import { Skeleton } from "../kit/States";
import { phone } from "../kit/frame";
import { toast } from "../kit/Toast";
import { LChoice, LSwitch, LWords, useAct } from "./Form";
import type { Wrote } from "./Form";
import { LEmpty, LPage, LRow, LRows, LSection } from "./DetailParts";
import { LReachSection } from "./LReach";
import { Confirm } from "./Overlay";
import { useReachRows, usedByWords } from "./Reach";
import { useTargets } from "./PlaceTargetPicker";
import { connectionOf } from "./Devices";
import { RUNS_FAIL, awaySaid, awayWord, hubLabel, machineHealth } from "./placesWords";
import { OVER_SAID, RUNS_FAIL_SAID, TIER_NAME, capsOf, cpuOptions, fitCaps, fits, limitsOf, memoryOptions, presetsOf, tierOf, vmCountOptions, vmStand } from "./vmCaps";
import type { Caps, StandToken, Tier, VmStand } from "./vmCaps";
import { wholeWriter } from "./writeLane";
import { shared, titleOf } from "./areaPage";
import type { AreaDef, AreaProps, GoTo } from "./areaPage";
import "../design/isolated-vms.css";
import { notFound } from "./shared";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { said } from "./findWords";
import { factComma } from "./commas";

const AREA = "isolated-vms";
const LEAD = () => t("settings.isolatedVms.smallComputerInsideYoursEach");
const DEFAULT_NAME = "Use Isolated VMs by default";
const DEFAULT_HELP = () => t("settings.isolatedVms.newThreadsStartHereUnless");

// ------------------------------------------------------------ what every surface reads

/** How long the first `node.capacity` is waited for before a machine is drawn as one that never said what it has. */
const CAPACITY_WAIT_MS = 2500;

/** The machines, the default and what each machine can give: read whether or not the area is open, since the list of
 *  settings says how they stand (`says`, `waits`). */
const vms = shared(() => {
  const rows = useRowsLoaded("node", () => ({ kind: "node", order: [{ field: "name" }] }));
  const workspace = useRows("workspace", () => ({ kind: "workspace" }));
  const health = useRow("health", () => "workspace");
  const machines = createMemo(() => rows.rows().filter(isMachine));
  const ws = () => workspace()[0];
  const online = (n: Row) => machineHealth(health(), n)?.up === true;
  /** Why one that is not online is away, as its State on Places says it. */
  const away = (n: Row) => awaySaid(awayWord(machineHealth(health(), n)));
  const defaultTarget = () => str(ws()?.default_target) || null;

  const [capacity, setCapacity] = createSignal<Map<string, Row> | null>(null, { ownedWrite: true });
  const [waited, setWaited] = createSignal(false, { ownedWrite: true });
  // Read again when a machine comes, goes or says it has other memory or CPUs, and on each line that opens.
  const key = createMemo(() => (rows.loaded() && machines().length ? JSON.stringify([link(), machines().map((n) => [n.id, n.capacity ?? null])]) : ""));
  createEffect(key, (k) => {
    if (!k) return;
    let live = true;
    const t = setTimeout(() => live && setWaited(true), CAPACITY_WAIT_MS);
    read<Row>("node.capacity").then(
      (a) => live && setCapacity(new Map(((a.nodes as Row[] | undefined) ?? []).map((x) => [str(x.node), x]))),
      (e) => live && !lineDown(e) && setWaited(true),
    );
    return () => {
      live = false;
      clearTimeout(t);
    };
  });
  onHubSwitch(() => (setCapacity(null), setWaited(false)));

  /** What a machine can give is known, or known not to be: until then its preset is not said. */
  const settled = () => capacity() !== null || waited();
  const capacityOf = (id: string) => capacity()?.get(id) ?? null;
  /** `v`: its settings as a page last sent them, where its row is still behind. */
  const standOf = (n: Row, v: VmView = vmOf(n)): VmStand => vmStand(v, limitsOf(capacityOf(str(n.id))), { isDefault: defaultTarget() === `vm:${str(n.id)}`, online: online(n) });
  const nameOf = (n: Row | null | undefined) => (n && str(n.id) === str(ws()?.local_node) ? hubLabel(str(n.name)) : str(n?.name)) || t("settingsInline.projectPage.machine");
  return { loaded: rows.loaded, machines, ws, online, away, defaultTarget, settled, capacityOf, standOf, nameOf };
});

/** A machine's facts as its row ends: none until what it can give is known. */
const factsOf = (n: Row): StandToken[] => (vms().settled() ? vms().standOf(n).tokens : []);

/** `said`: how a machine stands, its words apart by a comma as the list of settings says them; else facts apart by room. */
function VmFacts(props: { tokens: StandToken[]; said?: boolean }): JSX.Element {
  return (
    <span class={props.said ? "ivm-facts ivm-said" : "ivm-facts"}>
      <For each={props.tokens}>{(t) => <span class={t.fault ? "fault" : undefined}>{iso(t.text)}</span>}</For>
    </span>
  );
}

/** Places' way here: the last row of a machine's own section, saying how its Isolated VMs stand. */
export function IsolatedVmsRow(props: { node: Row; go: GoTo }): JSX.Element {
  const facts = () => factsOf(props.node);
  return (
    <LRow
      find="Isolated VMs" name={t("settings.isolatedVms.isolatedVms")}
      value={facts().length ? <VmFacts said tokens={facts()} /> : undefined}
      label={[t("settings.isolatedVms.isolatedVms"), ...facts().map((t) => t.text)].join(factComma())}
      onOpen={() => props.go(AREA, vms().machines().length > 1 ? [str(props.node.id)] : [])}
    />
  );
}

// ------------------------------------------------------------ where new threads start

/** A write as a row answers it: `true`, else the refusal's words, said once in the row's toast. */
async function asWrote(own: ReturnType<typeof useAct>, name: string, args: Record<string, unknown>): Promise<Wrote> {
  if (await own.act(name, args)) return true;
  const why = own.why();
  own.setWhy("");
  return why || false;
}

/** The default put back as it was, from its toast: the page it was changed on may be gone. */
async function putBack(target: string): Promise<void> {
  try {
    const a = await send("workspace.set_target", { target }).answer;
    if (!a.ok) toast({ text: plainWords((a as { reason?: unknown }).reason, t("settingsInline.form.notChanged")), tone: "fault" });
  } catch {
    toast({ text: t("settingsInline.settings.couldntReachHubTryAgain"), tone: "fault" });
  }
}

function useDefault() {
  const targets = useTargets();
  const own = useAct(() => t("settingsInline.form.notChanged"));
  const target = () => vms().defaultTarget();
  /** The default's name, as Places names it (a machine itself, apart from its Isolated VMs); empty with none, or while
   *  the targets are read. */
  const label = () => {
    const at = target();
    const one = targets();
    if (!at || !one) return "";
    const every = allTargets(one);
    const chain = offeredChain(every, at);
    if (chain) return failoverSaid(chain, true);
    const named = every.find((x) => x.target === at)?.label;
    if (named) return at.startsWith("node:") ? t("settings.isolatedVms.noVm", { named }) : targetSaid(named);
    return targetSaid(unlistedTarget(one, at, vms().ws()) ?? "");
  };
  const set = async (next: string | null): Promise<Wrote> => {
    const was = target();
    const said = label();
    const wrote = await asWrote(own, "workspace.set_target", { target: next });
    if (wrote === true && next && was && was !== next) toast({ text: t("settings.isolatedVms.defaultChanged"), subtitle: said ? t("settings.isolatedVms.was", { said }) : undefined, icon: "i-check", actions: [{ label: t("settingsInline.desktopIntegrationSection.undo"), undo: true, run: () => void putBack(was) }] });
    return wrote;
  };
  /** Said only when new threads start somewhere else. */
  const elsewhere = () => (label() ? t("settings.isolatedVms.currentDefault", { label: label() }) : undefined);
  return { target, label, set, elsewhere };
}

/** A machine whose Isolated VMs take a run: up to its caps, and with a network for its models. */
const canRun = (n: Row): boolean => {
  const s = vms().standOf(n).state;
  return (s === "on" || s === "over") && vmOf(n).network.on;
};

// ------------------------------------------------------------ the VMs up now

const vmName = (x: { label: string }) => x.label || t("settingsInline.updates.untitled");
const vmWord = (x: ActiveVm) => (x.state === "booting" ? t("settings.sandboxes.starting") : x.state === "sleeping" ? t("settings.isolatedVms.asleep") : x.state === "stopping" ? t("settings.places.stopping") : x.idle_since ? t("settings.nodeStorageModel.idle") : t("settings.isolatedVms.working"));

/** The VMs up on `machines` (none of one that is offline: what it last said is old), each stopped after a question. */
function ActiveVms(props: { machines: Row[]; id: string; named?: boolean }): JSX.Element {
  const [asked, setAsked] = createSignal<{ node: string; vm: string } | null>(null);
  const cf = useAct(() => t("settings.places.notStopped"));
  const list = createMemo(() => props.machines.filter((n) => vms().online(n) && (vms().standOf(n).state === "on" || vms().standOf(n).state === "over")).flatMap((n) => vmOf(n).active.map((vm) => ({ node: str(n.id), on: vms().nameOf(n), vm }))));
  const one = () => list().find((x) => x.node === asked()?.node && x.vm.id === asked()?.vm)?.vm ?? null;
  // One that ended by itself while it was asked about, or whose machine went offline, has nothing left to stop: the
  // question goes with it, and does not come back with the machine.
  createEffect(
    () => !!asked() && !one(),
    (gone) => void (gone && (setAsked(null), cf.setWhy(""))),
  );
  const stop = async () => {
    const at = asked();
    if (at && (await cf.act("node.vm_stop", { node: at.node, vm: at.vm }))) setAsked(null);
  };
  return (
    <>
      <Show when={list().length}>
        <LSection find="Active VMs" name={t("settings.isolatedVms.activeVms")} data={{ "data-vm-list": props.id }}>
          <LRows>
            <For each={list()} keyed={(x) => `${x.node} ${x.vm.id}`}>
              {(x) => {
                const ask = () => setAsked({ node: x().node, vm: x().vm.id });
                const going = () => x().vm.state === "stopping";
                return (
                  <LRow
                    name={vmName(x().vm)}
                    line={props.named ? x().on : undefined}
                    value={vmWord(x().vm)}
                    data={{ "data-vm-id": x().vm.id }}
                    // On the phone its Stop is behind a quiet More (#19458); the desktop keeps the button.
                    more={phone() ? { label: t("settings.isolatedVms.more", { vmName: vmName(x().vm) }), items: [{ value: "stop", label: t("settingsInline.projectPage.stop2"), danger: true, disabled: going() }], onSelect: ask } : undefined}
                    end={
                      phone() ? undefined : (
                        <button type="button" class="u-btn" aria-label={t("settings.isolatedVms.stop", { vmName: vmName(x().vm) })} disabled={going()} onClick={ask}>
                          <Ic i="i-stop" class="ic s" />
                          {t("settingsInline.projectPage.stop2")}
                        </button>
                      )
                    }
                  />
                );
              }}
            </For>
          </LRows>
        </LSection>
      </Show>
      <Confirm
        open={!!asked() && !!one()}
        title={t("settings.isolatedVms.stopVm", { vmName: one() ? vmName(one()!) : "" })}
        lead={t(one() && vmWord(one()!) === t("settings.isolatedVms.working") ? "settings.isolatedVms.whatRunningNowCutOff.yes" : "settings.isolatedVms.whatRunningNowCutOff.no")}
        ok={t("settingsInline.projectPage.stop2")}
        strong
        busy={cf.busy()}
        why={cf.why()}
        onOk={() => void stop()}
        onCancel={() => (setAsked(null), cf.setWhy(""))}
      />
    </>
  );
}

// ------------------------------------------------------------ one machine

/** Memory to one decimal ("4", "1.5"); `down`: never more than there is. */
const gbOf = (mb: number, down = false) => String((down ? Math.floor : Math.round)((mb / 1024) * 10) / 10);

/** What the caps may take of the whole machine, a pill for each VM; past eight, one for them all. */
function Meter(props: { name: string; vms: number; each: number; total: number; value: string; over: boolean }): JSX.Element {
  const used = () => props.vms * props.each;
  const pills = () => (props.vms > 8 ? [used()] : Array.from({ length: props.vms }, () => props.each));
  return (
    <div>
      <dt>{props.name}</dt>
      <span class="ivm-bar" aria-hidden="true">
        <For each={pills()}>{(x) => <span style={{ "flex-grow": String(x) }} />}</For>
        <Show when={props.total > used()}>
          <span data-rest="" style={{ "flex-grow": String(props.total - used()) }} />
        </Show>
      </span>
      <dd class={props.over ? "num fault" : "num"}>{iso(props.value)}</dd>
    </div>
  );
}

/** What a machine's Isolated VMs are set to: each write says only what it changes. */
interface VmSet extends Caps {
  enabled: boolean;
  idleSleepMs: number;
  network: VmNetwork;
}
const setOf = (v: VmView): VmSet => ({ ...capsOf(v), enabled: v.enabled, idleSleepMs: v.idleSleepMs, network: v.network });
/** A change as `node.vm_configure` takes it. */
const argsOf = (c: Partial<VmSet>): Record<string, unknown> => ({
  ...(c.enabled === undefined ? {} : { enabled: c.enabled }),
  ...(c.idleSleepMs === undefined ? {} : { idle_sleep_ms: c.idleSleepMs }),
  ...(c.maxVms === undefined ? {} : { max_vms: c.maxVms }),
  ...(c.memoryMb === undefined ? {} : { memory_mb: c.memoryMb }),
  ...(c.cpus === undefined ? {} : { cpus: c.cpus }),
  ...(c.network === undefined ? {} : { network: c.network }),
});

const NET_NAME = (): Readonly<Record<string, string>> => ({ off: t("settingsInline.advancedWords.off"), internet: t("settings.isolatedVms.internetOnly"), lan: t("settings.isolatedVms.internetLocalNetwork") });

/** `alone`: the only machine there is, so its page is the area's own: the lead, its name under the switch, the default. */
function MachineVms(props: { id: string; alone: boolean }): JSX.Element {
  const m = useModel();
  const n = (): Row => vms().machines().find((x) => str(x.id) === props.id) ?? {};
  const own = useAct(() => t("settingsInline.form.notChanged"));
  // Every write of its settings goes in one lane (`wholeWriter`): one at a time, in the order made, each built on the
  // last that held, never on a row still behind it. So a preset pressed while another is out is sent after it, and
  // Tailscale turned on and then the local network left out keeps Tailscale. The page reads the same, so nothing shows
  // its old choice between the hub's answer and the row's echo. The lane is no signal: each write that answers says so,
  // and so does another hub, which forgets what was sent (`resetWriteLanes`).
  const lane = wholeWriter<VmSet>(`vm:${props.id}`, () => Number(n().rev ?? 0), () => setOf(vmOf(n())));
  const [answered, setAnswered] = createSignal(0, { ownedWrite: true });
  const v = (): VmView => ({ ...vmOf(n()), ...(answered(), lane.now()) });
  const put = (change: Partial<VmSet> | ((from: VmSet) => Partial<VmSet>), by = own): Promise<Wrote> => {
    let said: Partial<VmSet> = {};
    return lane
      .write(
        (from) => ((said = typeof change === "function" ? change(from) : change), { ...from, ...said }),
        async () => {
          const out = await asWrote(by, "node.vm_configure", { node: props.id, ...argsOf(said) });
          return { ok: out === true, rev: out === true ? by.rev() : 0, out };
        },
      )
      .then((out) => (setAnswered((x) => x + 1), out));
  };

  const name = () => vms().nameOf(n());
  const stand = () => vms().standOf(n(), v());
  const runs = () => stand().state === "on" || stand().state === "over";
  /** Nothing can run here, whatever it is set to: the switch is off and cannot be pressed. */
  const cannot = () => stand().state === "unavailable" || stand().state === "no_room";
  const cap = () => vms().capacityOf(props.id);
  const limits = () => limitsOf(cap());

  // The switch: on is sent at once, with limits this machine can give where the ones it was left on ask for more (the
  // hub refuses those); off while VMs are up asks first and changes nothing.
  const [asking, setAsking] = createSignal(false);
  const off = useAct(() => t("settingsInline.form.notChanged"));
  const turn = (want: boolean): Promise<Wrote> | Wrote => {
    if (want) return put((from) => (fits(from, limits()) ? { enabled: true } : { enabled: true, ...fitCaps(capsOf(from), limits()) }));
    if (!stand().active) return put({ enabled: false });
    setAsking(true);
    return true;
  };
  /** The question's yes: refused, it stays open and says why. */
  const turnOff = async () => {
    const wrote = await put({ enabled: false }, off);
    if (wrote === true) setAsking(false);
    else off.setWhy(wrote || t("settingsInline.form.notChanged"));
  };
  const stops = () => v().active.filter((x) => x.state !== "stopping");
  const why = () => {
    if (!v().available) return v().reason ? reasonSaid(v().reason!) : t("settings.isolatedVms.machineCantRunIsolatedVms");
    if (stand().state !== "no_room") return undefined;
    const total = Number((cap()?.host as Row | null | undefined)?.total_ram_mb ?? 0);
    return t("settings.isolatedVms.machineHasGbMemoryIsolated", { gbOf: gbOf(total, true) });
  };

  const def = useDefault();
  const isDefault = () => def.target() === `vm:${props.id}`;

  // The last preset pressed, drawn at once until it answers: held, the lane says it; refused, what held before it does.
  const [picked, setPicked] = createSignal<Caps | null>(null, { ownedWrite: true });
  const caps = (): Caps => picked() ?? capsOf(v());
  const sendCaps = async (next: Caps) => {
    setPicked(next);
    const wrote = await put(next);
    setPicked((now) => (now === next ? null : now));
    if (wrote !== true) toast({ text: wrote || t("settingsInline.form.notChanged"), tone: "fault" });
  };
  onCleanup(onHubSwitch(() => (setPicked(null), setAnswered((x) => x + 1))));
  const presets = () => presetsOf(limits());
  const tiers = () => (["light", "balanced", "heavy"] as const).filter((t) => presets()[t]).map((t) => ({ value: t, name: TIER_NAME[t] }));
  const tier = () => tierOf(caps(), limits());

  const host = () => {
    const h = (cap()?.host ?? {}) as Row;
    const ram = Number(h.total_ram_mb ?? 0);
    const cpus = Number(h.total_cpus ?? 0);
    return limits() && ram > 0 && cpus > 0 ? { ram, cpus } : null;
  };
  const ram = () => caps().maxVms * caps().memoryMb;
  const cpus = () => caps().maxVms * caps().cpus;
  const ramOver = () => !!limits() && (ram() > limits()!.safeRamMb || caps().memoryMb > limits()!.mostMemoryMbPerVm);
  const cpusOver = () => !!limits() && (cpus() > limits()!.safeCpus || caps().cpus > limits()!.mostCpusPerVm);
  const over = () => !fits(caps(), limits());
  /** What VMs may use where they ask for more; how much they ask is in the bars. A number and its unit stay on one line. */
  const overWords = () => {
    const gb = `${gbOf(limits()!.safeRamMb, true)}\u00a0GB`;
    const some = t(limits()!.safeCpus === 1 ? "settings.isolatedVms.cpus.one" : "settings.isolatedVms.cpus.many", { safeCpus: limits()!.safeCpus });
    return t("settings.isolatedVms.vmsCanUseUpMachine", { v: ramOver() && cpusOver() ? t("settings.isolatedVms.and", { gb, some }) : cpusOver() ? some : t("settings.isolatedVms.memory", { gb }) });
  };

  // The exact limits: folded away behind a preset, open where they are what is set. An edit in them keeps them open, so
  // one that lands on a preset never folds the row being used.
  const [opened, setOpened] = createSignal<boolean | null>(null);
  const open = () => opened() ?? (tier() === null || over());
  const edit = (change: Partial<Caps>) => (setOpened(true), put(change));

  const net = () => v().network;
  const setNet = (next: Partial<VmNetwork>) => put((from) => ({ network: { ...from.network, ...next } }));
  const netNow = () => (!net().on ? "off" : net().lan ? "lan" : "internet");
  // Off is no choice (nothing runs without a way to its model): shown only where it was set some other way, to be left.
  const netChoices = () => [...(net().on ? [] : ["off"]), "internet", "lan"].map((value) => ({ value, name: NET_NAME()[value]! }));

  const names = useReachRows().name;
  const machineReach = () => reachOf(m.places().find((p) => str(p.node) === props.id));
  const ownReach = () => (n().vm_reach ? reachOf({ reach: n().vm_reach } as Row) : null);
  const sleep = () => sleepMinutes(v().idleSleepMs);
  const note = () => tier() === null || !vms().online(n());

  return (
    <LPage lead={props.alone ? LEAD() : undefined}>
      <div class="us-sec" data-vm={props.id} data-vm-state={stand().state}>
        <LRows label={t("settings.isolatedVms.isolatedVms")}>
          <LSwitch find="Isolated VMs" name={t("settings.isolatedVms.isolatedVms")} checked={!cannot() && v().enabled} disabled={cannot()} line={why() ?? (props.alone ? name() : undefined)} refused={t("settingsInline.form.notChanged")} onChange={turn} />
          <Show when={props.alone && ((runs() && net().on) || isDefault())}>
            <LSwitch find={DEFAULT_NAME} name={said(DEFAULT_NAME)} help={DEFAULT_HELP()} line={isDefault() ? undefined : def.elsewhere()} checked={isDefault()} refused={t("settingsInline.form.notChanged")} onChange={(want) => def.set(want ? `vm:${props.id}` : null)} />
          </Show>
        </LRows>
        {/* With no network, the Network section says it. */}
        <Show when={stand().runsFail && !runs()}>
          <p class="us-none fault" role="status">
            {iso(cannot() ? RUNS_FAIL() : t("settings.isolatedVms.newRunsFailWhileIsolated"))}
          </p>
        </Show>
      </div>
      <Show when={runs()}>
        <LSection
          find="Workload" name={t("settings.isolatedVms.workload")}
          note={
            vms().settled() && note() ? (
              <span class="ivm-note">
                <Show when={tier() === null}>
                  <span class="u-chip">{t("settingsInline.settings.custom2")}</span>
                </Show>
                <Show when={!vms().online(n())}>
                  <span>{t("settings.nodeStorage.appliesWhenOnline")}</span>
                </Show>
              </span>
            ) : undefined
          }
        >
          <Show when={vms().settled()} fallback={<Skeleton lines={3} />}>
            <LRows>
              <Show when={tiers().length > 1 || host() || over()}>
                <li class="ivm-w">
                  <Show when={tiers().length > 1}>
                    <Seg label={t("settings.isolatedVms.workload")} class="ivm-seg" value={(tier() ?? "") as Tier} options={tiers()} onChange={(t) => void sendCaps(presets()[t]!)} />
                  </Show>
                  <Show when={host()}>
                    {(h) => (
                      <dl class="ivm-use" data-vm-use="">
                        <Meter name={t("settings.isolatedVms.memory2")} vms={caps().maxVms} each={caps().memoryMb} total={h().ram} over={ramOver()} value={t("settings.isolatedVms.upGb", { gbOf: gbOf(ram()), ram: Math.round(h().ram / 1024) })} />
                        <Meter name={t("settings.isolatedVms.cpus2")} vms={caps().maxVms} each={caps().cpus} total={h().cpus} over={cpusOver()} value={t("settings.isolatedVms.up", { cpus: cpus(), cpus2: h().cpus })} />
                      </dl>
                    )}
                  </Show>
                  <Show when={over()}>
                    <div class="ivm-over">
                      <p role="alert">{iso(overWords())}</p>
                      <button type="button" class="u-btn" onClick={() => void sendCaps(fitCaps(caps(), limits()))}>
                        {t("settings.isolatedVms.fitMachine")}
                      </button>
                    </div>
                  </Show>
                </li>
              </Show>
              <LChoice
                find="Sleep when idle" name={t("settings.isolatedVms.sleepWhenIdle")}
                help={t("settings.isolatedVms.idleVmSavedUsesNo")}
                value={String(sleep())}
                options={withCurrent(VM_SLEEP_MINUTES, sleep()).map((x) => ({ value: String(x), name: t("settings.isolatedVms.afterMin", { x }) }))}
                refused={t("settingsInline.form.notChanged")}
                onChange={(x) => put({ idleSleepMs: Math.round(Number(x) * 60_000) })}
              />
              <li class="ivm-fold-i">
                <button type="button" class="us-row ivm-fold" aria-expanded={open() ? "true" : "false"} onClick={() => setOpened(!open())}>
                  <LWords name={t("settings.sandboxCapacity.customLimits")} />
                  <span class="us-row-e">
                    <Show when={!open()}>
                      <span class="us-row-v">
                        <VmFacts tokens={[{ text: t(caps().maxVms === 1 ? "settings.isolatedVms.vms.one" : "settings.isolatedVms.vms.many", { n: caps().maxVms }) }, { text: t(caps().cpus === 1 ? "settings.isolatedVms.gbCpusEach.one" : "settings.isolatedVms.gbCpusEach.many", { memoryGb: memoryGb(caps().memoryMb), n: caps().cpus }) }]} />
                      </span>
                    </Show>
                    <Ic i="i-down" class="ic s" />
                  </span>
                </button>
              </li>
              <Show when={open()}>
                <LChoice
                  find="VMs at once" name={t("settings.isolatedVms.vmsOnce")}
                  value={String(caps().maxVms)}
                  options={vmCountOptions(caps(), limits()).map((o) => ({ value: String(o.value), name: String(o.value), disabled: o.disabled && o.value !== caps().maxVms }))}
                  refused={t("settingsInline.form.notChanged")}
                  onChange={(x) => edit({ maxVms: Number(x) })}
                />
                <LChoice
                  find="Memory per VM" name={t("settings.isolatedVms.memoryPerVm")}
                  value={String(caps().memoryMb)}
                  options={memoryOptions(caps(), limits()).map((o) => ({ value: String(o.value), name: `${memoryGb(o.value)} GB`, disabled: o.disabled && o.value !== caps().memoryMb }))}
                  refused={t("settingsInline.form.notChanged")}
                  onChange={(x) => edit({ memoryMb: Number(x) })}
                />
                <LChoice
                  find="CPUs per VM" name={t("settings.isolatedVms.cpusPerVm")}
                  value={String(caps().cpus)}
                  options={cpuOptions(caps(), limits()).map((o) => ({ value: String(o.value), name: String(o.value), disabled: o.disabled && o.value !== caps().cpus }))}
                  refused={t("settingsInline.form.notChanged")}
                  onChange={(x) => edit({ cpus: Number(x) })}
                />
              </Show>
            </LRows>
          </Show>
        </LSection>
        <LSection find="Network" name={t("settingsInline.isolatedVms.network")}>
          <LRows>
            <LChoice
              find="Network access" name={t("settings.isolatedVms.networkAccess")}
              help={t("settings.isolatedVms.localNetworkMeansOtherDevices")}
              value={netNow()}
              options={netChoices()}
              refused={t("settingsInline.form.notChanged")}
              onChange={(x) => setNet({ on: true, lan: x === "lan" })}
            />
            <Show when={net().on && (!!connectionOf(vms().ws()).tsFound || net().tailnet)}>
              <LSwitch find="Tailscale network" name={t("settings.isolatedVms.tailscaleNetwork")} checked={net().tailnet} refused={t("settingsInline.form.notChanged")} onChange={(want) => setNet({ tailnet: want })} />
            </Show>
          </LRows>
          <Show when={!net().on}>
            <p class="us-none fault" role="alert">
              {iso(t("settings.isolatedVms.runsTheseVmsFailWithout"))}
            </p>
          </Show>
        </LSection>
      </Show>
      {/* Who may use them apart from the machine (`reach.set` on `node_vm`): as the machine, until set apart. */}
      <Show when={!cannot() || !!n().vm_reach}>
        <LReachSection
          section={t("settings.isolatedVms.whoCanUseTheseVms")}
          target={{ kind: "node_vm", node: props.id }}
          row={{ reach: (ownReach() ?? machineReach()) as unknown as Row, rev: Number(n().rev ?? 0) } as Row}
          name={t("settings.isolatedVms.isolatedVm", { name: name() })}
          inherit={{ inheriting: !n().vm_reach, from: machineReach(), same: t("settings.isolatedVms.sameMachine"), said: usedByWords(machineReach(), names), label: t("settingsInline.detailParts.access") }}
          data={{ "data-vm-reach": props.id }}
        />
      </Show>
      <ActiveVms machines={[n()]} id={props.id} />
      <Confirm
        open={asking()}
        title={t("settings.isolatedVms.turnOffIsolatedVms", { name: name() })}
        lead={t("settings.isolatedVms.theseVmsStopNowThreads", { v: isDefault() ? ` ${RUNS_FAIL()}` : "" })}
        ok={t("settings.places.turnOff2")}
        strong
        busy={off.busy()}
        why={off.why()}
        onOk={() => void turnOff()}
        onCancel={() => (setAsking(false), off.setWhy(""))}
      >
        <ul class="pcl">
          <For each={stops().slice(0, 4)}>
            {(x) => (
              <li>
                <Ic i="i-shield" class="ic s" />
                <span class="one">{vmName(x)}</span>
              </li>
            )}
          </For>
          <Show when={stops().length > 4}>
            <li class="q">{t("settings.settings.more", { n: stops().length - 4 })}</li>
          </Show>
        </ul>
      </Confirm>
    </LPage>
  );
}

// ------------------------------------------------------------ two machines or more

function Overview(props: { go: GoTo }): JSX.Element {
  const def = useDefault();
  const vmDefault = () => (def.target()?.startsWith("vm:") ? def.target()! : "");
  /** The machines new threads may start in (one offline takes them once it is back), and the one set though it cannot. */
  const choices = () => {
    const offered = vms().machines().filter((n) => canRun(n) || vmDefault() === `vm:${str(n.id)}`).map((n) => ({ value: `vm:${str(n.id)}`, name: vms().nameOf(n) }));
    // Set to a machine since removed: kept, so it can be moved.
    if (vmDefault() && !offered.some((o) => o.value === vmDefault())) offered.push({ value: vmDefault(), name: def.label() || t("settings.isolatedVms.removedMachine") });
    return offered;
  };
  return (
    <LPage lead={LEAD()}>
      <Show when={choices().length}>
        <div class="us-sec">
          <LRows label={t("settings.isolatedVms.isolatedVms")}>
            <LChoice find={DEFAULT_NAME} name={said(DEFAULT_NAME)} help={DEFAULT_HELP()} line={vmDefault() ? undefined : def.elsewhere()} value={vmDefault()} options={[{ value: "", name: t("settingsInline.advancedWords.off") }, ...choices()]} refused={t("settingsInline.form.notChanged")} onChange={(x) => def.set(x || null)} />
          </LRows>
        </div>
      </Show>
      <LSection find="Machines" name={t("settingsInline.updates.machines3")}>
        <LRows>
          <For each={vms().machines()} keyed={(n) => str(n.id)}>
            {(n) => {
              const facts = (): StandToken[] => (vms().online(n()) ? factsOf(n()) : [{ text: vms().away(n()) }, ...factsOf(n()).filter((t) => t.text === RUNS_FAIL_SAID())]);
              return (
                <LRow
                  name={vms().nameOf(n())}
                  value={facts().length ? <VmFacts said tokens={facts()} /> : undefined}
                  label={[vms().nameOf(n()), ...facts().map((t) => t.text)].join(factComma())}
                  data={{ "data-machine": str(n().id) }}
                  detailKey={`vm:${str(n().id)}`}
                  onOpen={() => props.go(AREA, [str(n().id)])}
                />
              );
            }}
          </For>
        </LRows>
      </LSection>
      <ActiveVms machines={vms().machines()} id="all" named />
    </LPage>
  );
}

// ------------------------------------------------------------ the area

export function IsolatedVmsArea(props: AreaProps): JSX.Element {
  /** The only machine there is. While they are not all in, the one it last was: never the first of those that are. */
  const only = createMemo<string>((was) => (vms().loaded() ? (vms().machines().length === 1 ? str(vms().machines()[0]!.id) : "") : (was ?? "")));
  /** The machine whose settings are drawn: the address's, else the only one. */
  const at = createMemo(() => props.path[0] ?? only());
  // Drawn once, it stays while what it draws is here: the machine, or any for the overview. They are not all in for a
  // moment whenever one is added (its key comes before its row), a cloud sandbox's too, and through a reconnect's
  // catch-up: a page put away then and drawn again would lose what is open on it, such as the exact limits.
  const ready = createMemo<boolean>((was) => vms().loaded() || (was === true && vms().machines().some((n) => !at() || str(n.id) === at())));
  return (
    <div class="ivm">
      <Show when={ready()} fallback={<Skeleton lines={6} />}>
        <Show
          when={at()}
          keyed
          fallback={
            <Show
              when={vms().machines().length}
              fallback={
                <LPage lead={LEAD()}>
                  <LEmpty text={t("settings.places.noMachinesYet")} action={{ label: t("settings.places.addMachine"), onPress: () => props.go("places", ["add"]) }} />
                </LPage>
              }
            >
              <Overview go={props.go} />
            </Show>
          }
        >
          {(id) => <MachineVms id={id} alone={!!only()} />}
        </Show>
      </Show>
    </div>
  );
}

/**
 * What waits on the member, in its machine's red words on the overview: a default that cannot take a run, or a machine
 * asked for more than it can give (one offline says only that it is, so it waits until it is back).
 */
const waiting = (): string[] => {
  const d = vms();
  if (!d.loaded() || !d.settled()) return [];
  return d.machines().flatMap((n) => {
    const s = d.standOf(n);
    return s.state === "over" && d.online(n) ? [OVER_SAID()] : s.runsFail ? [RUNS_FAIL_SAID()] : [];
  });
};

function says(): string {
  const d = vms();
  if (!d.loaded()) return "";
  const all = d.machines();
  if (!all.length) return t("settings.places.noMachinesYet");
  if (!d.settled()) return "";
  const w = waiting();
  if (w.length > 1) return t("settings.isolatedVms.needAttention", { n: w.length });
  if (w.length) return w[0]!;
  if (all.length > 1) return t("settings.isolatedVms.ofOn", { n: all.filter((n) => d.online(n) && d.standOf(n).state === "on").length, n2: all.length });
  return d.online(all[0]!) ? d.standOf(all[0]!).tokens.map((t) => t.text).join(factComma()) : d.away(all[0]!);
}

/** A machine's rows, as search finds them. */
const FINDS: ReadonlyArray<{ name: string; words: string }> = [
  { name: "Workload", words: "light balanced heavy preset memory ram cpu" },
  { name: "Custom limits", words: "limits memory ram cpu vms at once" },
  { name: "Sleep when idle", words: "auto sleep idle timeout" },
  { name: "Network access", words: "internet offline local network lan tailscale" },
  { name: "Who can use these VMs", words: "access who projects personal" },
];

function machineFinds(): Array<{ name: string; words: string; path: string[] }> {
  const all = vms().machines();
  if (!all.length) return [];
  return [
    { name: DEFAULT_NAME, words: "default where new runs start", path: [] },
    { name: "Active VMs", words: "running stop vm", path: [] },
    // With more than one machine each is found by its name and by any of its rows' words, and opens on its own page.
    ...(all.length > 1 ? all.map((n) => ({ name: vms().nameOf(n), words: FINDS.map((f) => `${f.name} ${f.words}`).join(" "), path: [str(n.id)] })) : FINDS.map((f) => ({ ...f, path: [] as string[] }))),
  ];
}

export const isolatedVmsArea: AreaDef = {
  Area: (p) => <IsolatedVmsArea path={p.path} go={p.go} />,
  title: (path) => {
    if (!path.length) return t("settings.isolatedVms.isolatedVms");
    if (path.length > 1) return notFound();
    return titleOf(vms().machines(), vms().loaded(), path[0]!, t("settings.isolatedVms.isolatedVms"), (n) => vms().nameOf(n as Row));
  },
  index: () => [
    { name: "Isolated VMs", words: "isolated vm virtual machine sandbox safe turn on off", path: [] },
    ...machineFinds(),
  ],
  says,
  waits: () => waiting().length,
};
