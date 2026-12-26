// Connect a password manager (VS-3; redrawn in VS-3R; wiki `security/vault-password-manager-sync` 5.1): three steps for
// someone who has never opened a terminal. 1, press the manager in one list; only good news stands beside one
// (`Ready on Studio Mac`), never what is missing. 2, connect it: which way, where there are two; the one or two things
// that way needs, each with its own help; the machine it reads on, with its readiness on it. 3, how it syncs, chosen
// already, so Connect & Sync is one press; what narrows it stays folded (`vault.source_add`, then a first pull).
//
// A credential is typed into a sealed field (never a password field, never in a form, never a signal) and read only as
// Connect is pressed; `vault.source_add` is never kept on the device (`disk.ts` ALWAYS_SECRET). Every field is emptied
// once the hub has it, and when the sheet closes, whichever way. One the hub refused stays in its field: the refusal is
// said on the last step, and Connect can be pressed again once what it says is put right.
//
// The sheet closes at any time. A Connect still out then goes on: its source is pulled, and a toast says it is there.

import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { BITWARDEN_SERVERS, CONNECT_WAYS, CREDENTIAL_FIELDS, PROVIDER_INFO, SCOPE_FIELDS, VAULT_PROVIDERS, buildSourceAdd, machineTakes, probeOn, probesOf, readyWords, scopeNameProblem, wayOnHub, wayWritesBack } from "@pill/sync";
import type { ConnectWay, PolicyMode, ProbeSeen, SourceDraft, SyncDirectionKind, SyncEvery, SyncModeKind, VaultProvider } from "@pill/sync";
import { send } from "../sync";
import { hasFeature } from "../features";
import { Ic, str } from "../ui";
import { Seg } from "../kit/Field";
import { Sheet } from "../kit/Sheet";
import { Btn } from "../kit/Button";
import { SealedSecretField } from "../kit/SealedSecretField";
import type { SealedSecretFieldHandle } from "../kit/SealedSecretField";
import { toast } from "../kit/Toast";
import { plainWords } from "../shell/refusals";
import { NO_LINE, lineUp, refreshVault } from "./vaultParts";
import { vaultSend } from "./vaultLock";
import { ManagerMark } from "./vaultMarks";
import { FieldWhy, Fold, PlainField, SegRow, TokenField, UnlockRow } from "./vaultForm";
import { expectSource } from "./vaultWrites";
import { ACCESS } from "./VaultAccess";
import { DIRECTIONS, SCHEDULES, STORAGE, STORAGE_LINE, MachinePicks, Tick, useOwnerMachines } from "./VaultSources";
import type { GoTo } from "./Settings";

/**
 * Each way to connect: its name and line where its manager has two to choose from (the first is the one most want),
 * what to do in a sentence (`say`), and the page that says how.
 */
export const WAYS: Readonly<Record<ConnectWay, { name: string; line: string; say: string; docs: string; url?: string }>> = {
  apple_bridge: { name: "Sync from my Mac", line: "Stays up to date by itself", say: "", docs: "Apple Passwords help" },
  apple_export: { name: "Import export file", line: "From Passwords on your Mac", say: "In Passwords on your Mac, choose File, then Export All Passwords.", docs: "How to export", url: "https://support.apple.com/guide/passwords/export-passwords-mchl00531510/mac" },
  op_service: { name: "Cloud 24/7", line: "Syncs with your computers off", say: "Make a service account in 1Password, let it read the vaults you want, and paste its token.", docs: "Create a token" },
  op_desktop: { name: "Desktop app", line: "Uses 1Password on your machine", say: "Turn on the command-line integration in 1Password's Developer settings.", docs: "Show me how", url: "https://developer.1password.com/docs/cli/app-integration/" },
  bw_api_key: { name: "Password vault", line: "Your logins, both ways", say: "In Bitwarden's web vault, open Settings, Security, Keys, then View API key.", docs: "Find your API key" },
  bw_secrets: { name: "Secrets Manager", line: "A machine account, read only", say: "Paste an access token of a machine account.", docs: "Create a token", url: "https://bitwarden.com/help/secrets-manager-quick-start/" },
  proton_pat: { name: "Access token", line: "", say: "Make a personal access token in Proton Pass for the vaults to sync.", docs: "Proton Pass help" },
  keeper_ksm: { name: "Secrets Manager", line: "", say: "Paste the Base64 config of a Secrets Manager device, not its one-time token.", docs: "Set up Secrets Manager" },
  dashlane_service: { name: "Cloud 24/7", line: "Syncs with your Mac off", say: "This key opens your whole vault, like your master password. It stays sealed in your hub.", docs: "Create a key" },
  dashlane_touch: { name: "This Mac", line: "Unlocks with Touch ID", say: "Sign in to Dashlane's command-line tool once on your Mac.", docs: "Show me how" },
  keepass_file: { name: "Database file", line: "", say: "Say where your .kdbx file is on each machine that syncs it.", docs: "KeePassXC guide" },
};
/** Each manager's line in the picker: where it can sync from, in the fewest words. */
const PICK_LINE: Readonly<Record<VaultProvider, string>> = {
  apple_passwords: "Mac and iCloud",
  onepassword: "Cloud 24/7 or desktop app",
  bitwarden: "Cloud or your own server",
  proton_pass: "Cloud 24/7",
  keeper: "Cloud 24/7",
  dashlane: "Cloud 24/7 or your Mac",
  keepassxc: "Encrypted .kdbx file",
};
/** Websites most people keep a login for: one press each, where Apple Passwords asks which to sync. */
const COMMON_SITES = ["icloud.com", "google.com", "github.com"] as const;

/** A way's own help page, else its manager's. */
export const docsOf = (w: ConnectWay, p: VaultProvider): string => WAYS[w].url ?? PROVIDER_INFO[p].docs;

/** The sealed fields each way asks for (its plain Client ID is a field of its own), in order. */
const SECRETS = (w: ConnectWay) => CREDENTIAL_FIELDS[w].filter((f) => !f.plain);

const yes = () => Promise.resolve(true as const);

export function VaultSourceWizard(props: { open: boolean; onClose: () => void; go: GoTo }): JSX.Element {
  const { machines, online, nameOf, isMac } = useOwnerMachines();
  const [step, setStep] = createSignal<1 | 2 | 3>(1);
  const [provider, setProvider] = createSignal<VaultProvider | null>(null);
  const [way, setWay] = createSignal<ConnectWay>("op_service");
  const [probes, setProbes] = createSignal<ProbeSeen[] | null>(null);
  const [checking, setChecking] = createSignal(false);
  const [pool, setPool] = createSignal<string[]>([]);
  const [fields, setFields] = createSignal<Record<string, string>>({});
  const [nodePaths, setNodePaths] = createSignal<Record<string, string>>({});
  const [unattended, setUnattended] = createSignal(false);
  const [label, setLabel] = createSignal("");
  const [vaults, setVaults] = createSignal<string[]>([]);
  const [domains, setDomains] = createSignal<string[]>([]);
  const [direction, setDirection] = createSignal<SyncDirectionKind>("pull_only");
  const [schedule, setSchedule] = createSignal<SyncEvery>("daily");
  const [mode, setMode] = createSignal<SyncModeKind>("mirror");
  const [access, setAccess] = createSignal<PolicyMode>("ask_each_time");
  const [problems, setProblems] = createSignal<Record<string, string>>({});
  const [busy, setBusy] = createSignal(false);
  const [why, setWhy] = createSignal("");
  // The sealed fields by key, and the Client ID's own field: read once, at Connect; emptied as the sheet closes.
  const sealed = new Map<string, SealedSecretFieldHandle>();
  let clientId: HTMLInputElement | undefined;
  // Whether each sealed field holds something, as it says of itself (`onMetaChange`): never what. Step 2's check reads
  // this; a field's value is read only at Connect.
  const [filled, setFilled] = createSignal<Record<string, boolean>>({});
  // Which opening of the sheet an answer belongs to: one that comes after the sheet closed, or the page moved on, wipes
  // nothing, says nothing in the next opening's place and never takes the address over.
  let session = 0;

  // Dashlane only where the hub says it syncs it: any other refuses it.
  const managers = createMemo(() => VAULT_PROVIDERS.filter((p) => p !== "dashlane" || hasFeature("vault_sync_dashlane")));
  const info = () => (provider() ? PROVIDER_INFO[provider()!] : null);
  const onHub = () => wayOnHub(way());
  const macOnly = () => !machineTakes(way(), false);
  const offered = createMemo(() => machines().filter((n) => machineTakes(way(), isMac(n))));
  const scopeField = () => SCOPE_FIELDS[way()];
  // Apple's bridge is told its websites as it connects (it reads nothing without them); every other way narrows by
  // them, if at all, at the last step.
  const seeds = () => way() === "apple_bridge";

  const probe = async (only?: VaultProvider) => {
    try {
      const a = await send("vault.source_probe", only ? { provider: only } : {}).answer;
      return a.ok ? probesOf((a as { output?: unknown }).output) : [];
    } catch {
      return [];
    }
  };
  // Each time the sheet opens, where each manager can sync is found again.
  let probed = false;
  createEffect(
    () => !!props.open,
    (open) => {
      if (!open || probed) return;
      probed = true;
      const mine = ++session;
      void probe().then((seen) => mine === session && setProbes(seen));
    },
  );

  // A step's controls go with it: the focus goes to the new step (never into a field, which would raise a phone's keys),
  // and the sheet's body back to its top.
  let body: HTMLDivElement | undefined;
  const goStep = (to: 1 | 2 | 3) => {
    // Back to the managers takes step 2's fields down, and each empties itself: nothing is said to be filled any more.
    if (to === 1) wipeAll();
    setProblems({});
    setStep(to);
    requestAnimationFrame(() => {
      if (!body?.isConnected) return;
      body.closest(".u-sheet-b")?.scrollTo({ top: 0 });
      body.focus({ preventScroll: true });
    });
  };

  const wipe = () => {
    for (const h of sealed.values()) h.clear();
    if (clientId) clientId.value = "";
    setFilled({});
  };
  /** Wiped, and the handles of fields a new way takes down let go. */
  const wipeAll = () => {
    wipe();
    sealed.clear();
  };
  const reset = () => {
    wipeAll();
    probed = false;
    setStep(1);
    setProvider(null);
    setProbes(null);
    setPool([]);
    setFields({});
    setNodePaths({});
    setUnattended(false);
    setLabel("");
    setVaults([]);
    setDomains([]);
    setDirection("pull_only");
    setSchedule("daily");
    setMode("mirror");
    setAccess("ask_each_time");
    setProblems({});
    setWhy("");
    setBusy(false);
    setChecking(false);
  };
  const close = () => {
    session++;
    reset();
    props.onClose();
  };
  onCleanup(() => (session++, wipe()));

  /** The machines a way starts on: those its probe found ready, else the first that takes it, one online before one not. */
  const poolFor = (p: VaultProvider, w: ConnectWay): string[] => {
    const takes = machines().filter((n) => machineTakes(w, isMac(n)));
    const ready = (probes() ?? []).filter((x) => x.provider === p && x.state === "ready" && takes.some((n) => n.id === x.node)).map((x) => x.node!);
    const first = takes.find(online) ?? takes[0];
    return ready.length ? ready : first ? [str(first.id)] : [];
  };
  const pick = (p: VaultProvider) => {
    if (p !== provider()) {
      // Another manager starts clean: nothing typed for the one before it (a folder's id, a website, a path) goes along.
      const w = CONNECT_WAYS[p][0]!;
      wipeAll();
      setWay(w);
      setLabel("");
      setFields({});
      setNodePaths({});
      setVaults([]);
      setDomains([]);
      setPool(poolFor(p, w));
    }
    setProvider(p);
  };
  const changeWay = (w: ConnectWay) => {
    wipeAll();
    setProblems({});
    // What a way's filter names is its own (a folder, a project): never carried to another's.
    setVaults([]);
    setWay(w);
    setPool(poolFor(provider()!, w));
  };
  /** The manager looked for again on every machine and the hub, in place of what was found of it before. */
  const check = async () => {
    const p = provider();
    if (!p || checking()) return;
    const mine = session;
    setChecking(true);
    const seen = await probe(p);
    if (mine !== session) return;
    setProbes((was) => [...(was ?? []).filter((x) => x.provider !== p), ...seen]);
    setChecking(false);
  };
  const setField = (k: string, v: string) => (setFields((f) => ({ ...f, [k]: v })), setProblems((x) => ({ ...x, [k]: "" })));

  /** The draft as the fields say it now; secrets read from their fields only when `withSecrets`. */
  const draft = (withSecrets: boolean): SourceDraft => {
    const secrets: Record<string, string> = {};
    if (withSecrets) {
      for (const [k, h] of sealed) secrets[k] = h.read();
      if (clientId) secrets.client_id = clientId.value;
    }
    return {
      provider: provider()!,
      way: way(),
      label: label(),
      direction: direction(),
      schedule: schedule(),
      mode: mode(),
      default_policy: access(),
      machine_pool: onHub() ? [] : pool(),
      vaults: vaults(),
      allow_domains: domains(),
      fields: fields(),
      secrets,
      node_paths: nodePaths(),
      unattended: unattended(),
    };
  };
  /** The fields of the last step: a problem of any other is shown at Connect's. */
  const atLast = (k: string) => k === "label" || k === "vaults" || (k === "allow_domains" && !seeds());
  const next = () => {
    if (step() === 2) {
      // What can be checked without reading a secret: the machines, a server's address, each database's path.
      const b = buildSourceAdd(draft(false));
      const own: Record<string, string> = b.ok ? {} : Object.fromEntries(Object.entries(b.problems).filter(([k]) => !atLast(k) && !SECRETS(way()).some((s) => s.key === k) && k !== "client_id"));
      // The sealed fields say only whether each holds something (`filled`): never what, and nothing is read here.
      for (const s of SECRETS(way())) if (!s.optional && !filled()[s.key]) own[s.key] = "Required";
      if (way() === "bw_api_key" && !clientId?.value.trim()) own.client_id = "Required";
      if (way() === "keepass_file" && !filled().password && !(fields().keyfile_path ?? "").trim()) own.password = "A password or a key file";
      if (Object.keys(own).length) return void setProblems(own);
      goStep(3);
    }
  };
  const connect = async () => {
    if (busy()) return;
    setWhy("");
    const built = buildSourceAdd(draft(true));
    if (!built.ok) {
      if (Object.keys(built.problems).some((k) => !atLast(k))) goStep(2);
      setProblems(built.problems);
      return;
    }
    // Never held to be sent later: what was typed stays, and nothing goes out.
    if (!lineUp()) return void setWhy(NO_LINE);
    const mine = session;
    const name = str(built.args.label);
    setBusy(true);
    try {
      const a = await vaultSend("vault.source_add", built.args).answer;
      const id = a.ok ? str(((a as { output?: { id?: unknown } }).output ?? {}).id) : "";
      // Its first pull, whether or not the sheet is still there: one connected on a Manual schedule would else hold nothing.
      if (id) void vaultSend("vault.source_sync", { id, mode: "pull" }).answer.then(() => refreshVault(true), () => {});
      // Closed, or the page moved on, while it was out: said where the person is now, and nothing else changes.
      if (mine !== session) return void toast(a.ok ? { text: `${name} connected` } : { text: `${name} not connected`, tone: "fault" });
      if (!a.ok) {
        setBusy(false);
        setWhy(plainWords(str((a as { reason?: unknown }).reason), "Not connected") || "Not connected");
        return;
      }
      if (id) expectSource(id, Number((a as { rev?: unknown }).rev) || 0);
      close();
      if (id) props.go("vault", ["sources", id]);
    } catch {
      if (mine !== session) return;
      setBusy(false);
      setWhy("Couldn't reach your hub. Try again.");
    }
  };

  const title = () => (step() === 1 ? "Connect a password manager" : info()!.name);
  const ways = () => (provider() ? CONNECT_WAYS[provider()!] : []);
  /** The hub's own readiness, said only when it is in the way: a cloud way needs the manager's tool on the hub. */
  const hubSays = () => (onHub() && provider() ? probeOn(provider()!, probes()) : null);
  const writes = () => wayWritesBack(provider()!, way());
  /** What the last step's filters come to, said on their fold. */
  const limits = () => [vaults().length ? `${vaults().length} ${(vaults().length === 1 ? (scopeField()?.name ?? "").replace(/ies$/, "y").replace(/s$/, "") : (scopeField()?.name ?? "")).toLowerCase()}` : "", !seeds() && domains().length ? `${domains().length} ${domains().length === 1 ? "website" : "websites"}` : ""].filter(Boolean).join(", ");
  return (
    <Sheet
      open={props.open}
      title={title()}
      label={step() === 1 ? "Connect a password manager" : `Connect ${info()?.name ?? "a password manager"}`}
      onClose={close}
      class="vt-wz"
      initialFocus=".vt-wz .vt-pv-b"
      foot={
        step() === 1 ? undefined : (
          <>
            <Btn class="vt-wz-back" onClick={() => goStep(step() === 3 ? 2 : 1)}>
              Back
            </Btn>
            <Show
              when={step() === 3}
              fallback={
                <Btn kind="pri" class="vt-wz-next" onClick={next}>
                  Continue
                </Btn>
              }
            >
              <Btn kind="pri" class="vt-wz-go" aria-busy={busy() ? "true" : undefined} aria-disabled={busy() ? "true" : undefined} onClick={() => void connect()}>
                {busy() ? "Connecting" : "Connect & Sync"}
              </Btn>
            </Show>
          </>
        )
      }
    >
      <div class="vt-wz-b" data-step={step()} tabindex="-1" ref={(el) => (body = el)}>
        <div class="vt-steps" role="img" aria-label={`Step ${step()} of 3`}>
          <For each={[1, 2, 3]}>{(n) => <i data-on={step() >= n ? "" : undefined} />}</For>
        </div>

        <Show when={step() === 1}>
          <ul class="vt-pv-list" aria-label="Password managers">
            <For each={managers()}>
              {(p) => (
                <li>
                  <button type="button" class="vt-pv-b" aria-current={provider() === p ? "true" : undefined} data-provider={p} onClick={() => (pick(p), goStep(2))}>
                    <ManagerMark provider={p} size={36} />
                    <span class="vt-pick-t">
                      <span class="vt-pick-n">{PROVIDER_INFO[p].name}</span>
                      <span class="vt-pick-l">{PICK_LINE[p]}</span>
                    </span>
                    <Show when={PROVIDER_INFO[p].machine && /^Ready/.test(readyWords(p, probes(), nameOf))}>
                      <span class="vt-ready">{readyWords(p, probes(), nameOf)}</span>
                    </Show>
                    <Ic i="i-chev" class="ic s vt-pv-go" />
                  </button>
                </li>
              )}
            </For>
          </ul>
        </Show>

        {/* Drawn from step 2 on, hidden at step 3: a sealed field empties itself when taken down, so what was typed
            stays in its field until Connect reads it (or the sheet closes and wipes it). */}
        <Show when={step() >= 2 && provider()}>
          <div class="vt-add-f vt-wz-connect" data-way={way()} hidden={step() !== 2}>
            <Show when={ways().length > 1}>
              <div class="vt-ways" role="radiogroup" aria-label="How it connects" onKeyDown={walk}>
                <For each={ways()}>
                  {(w) => (
                    <button type="button" class="vt-pick" role="radio" aria-checked={way() === w ? "true" : "false"} tabindex={way() === w ? 0 : -1} data-way={w} onClick={() => way() !== w && changeWay(w)}>
                      <span class="vt-pick-t">
                        <span class="vt-pick-n">{WAYS[w].name}</span>
                        <span class="vt-pick-l">{WAYS[w].line}</span>
                      </span>
                      <Tick on={way() === w} />
                    </button>
                  )}
                </For>
              </div>
            </Show>

            <Show when={WAYS[way()].say}>
              <div class="vt-say">
                <p>{WAYS[way()].say}</p>
                <a class="u-btn vt-docs" href={docsOf(way(), provider()!)} target="_blank" rel="noopener noreferrer">
                  <span>{WAYS[way()].docs}</span>
                  <Ic i="i-open" class="u-ic" />
                  <span class="sr"> (opens in a new tab)</span>
                </a>
              </div>
            </Show>

            <Show when={hubSays() && !hubSays()!.ok}>
              <div class="vt-pick vt-pick-said" data-vault="hub-ready">
                <Ic i="i-cloud" class="u-ic" />
                <span class="vt-pick-t">
                  <span class="vt-pick-n">Your hub</span>
                  <span class="vt-pick-l fault">{hubSays()!.missing ? `Needs ${info()!.name}'s command-line tool` : hubSays()!.words}</span>
                </span>
                <Again busy={checking()} onPress={() => void check()} />
              </div>
            </Show>

            <Show when={!onHub()}>
              <div class="vt-wz-f vt-wz-pool" data-state={problems().machine_pool ? "error" : undefined}>
                <div class="vt-wz-fh">
                  <span class="vt-wz-l" id="vt-wz-pool-l">
                    {macOnly() ? "Mac" : "Machine"}
                  </span>
                  <Show when={offered().length}>
                    <Again busy={checking()} onPress={() => void check()} />
                  </Show>
                </div>
                <MachinePicks
                  id="vt-wz"
                  way={way()}
                  pool={pool()}
                  onPool={(p) => (setPool(p), setProblems((x) => ({ ...x, machine_pool: "" })))}
                  paths={nodePaths()}
                  onPath={(n, v) => (setNodePaths((p) => ({ ...p, [n]: v })), setProblems((x) => ({ ...x, [`path:${n}`]: "" })))}
                  problems={problems()}
                  says={(n) => probeOn(provider()!, probes(), str(n.id))?.words}
                  onPair={() => (close(), props.go("places"))}
                />
                <FieldWhy id="vt-wz-pool-h" why={problems().machine_pool} />
              </div>
            </Show>

            <Show when={seeds()}>
              <TokenField id="vt-wz-seed" name="Websites to sync" line="Apple shares passwords one website at a time." domains placeholder="github.com" offers={COMMON_SITES} value={domains()} why={problems().allow_domains} onChange={(change) => (setDomains(change), setProblems((x) => ({ ...x, allow_domains: "" })), yes())} />
              <ul class="us-rows vt-set">
                <UnlockRow id="vt-wz-unat" checked={unattended()} onChange={setUnattended} />
              </ul>
              <Fold name="Take websites from an export file" says={fields().export_path?.trim() ? "On" : "Off"} data="export" fault={!!problems().export_path}>
                <PlainField id="vt-wz-export" label="Export file on your Mac" line="Its websites are read from it. The passwords still come from your Mac." value={fields().export_path ?? ""} placeholder="~/Downloads/Passwords.csv" why={problems().export_path} mono onInput={(v) => (setField("export_path", v), setProblems((x) => ({ ...x, allow_domains: "" })))} />
              </Fold>
            </Show>
            <Show when={way() === "apple_export"}>
              <PlainField id="vt-wz-export" label="Export file on your Mac" value={fields().export_path ?? ""} placeholder="~/Downloads/Passwords.csv" why={problems().export_path} mono onInput={(v) => setField("export_path", v)} />
            </Show>

            <Show when={way() === "bw_api_key" || way() === "bw_secrets"}>
              <div class="vt-wz-f">
                <span class="vt-wz-l">Server</span>
                <Seg label="Server" class="vt-seg vt-seg-w" value={fields().server || "us"} options={BITWARDEN_SERVERS.map((s) => ({ value: s.value, name: s.name.replace("Bitwarden ", "") }))} onChange={(v) => setField("server", v)} />
              </div>
              <Show when={fields().server === "self"}>
                <PlainField id="vt-wz-url" label="Server address" value={fields().server_url ?? ""} placeholder="https://vault.example.com" why={problems().server_url} mono onInput={(v) => setField("server_url", v)} />
              </Show>
            </Show>
            <Show when={way() === "bw_api_key"}>
              <div class="u-field vf-f" data-state={problems().client_id ? "error" : undefined}>
                <label for="vt-wz-cid">Client ID</label>
                <div class="vf-box">
                  <input
                    id="vt-wz-cid"
                    ref={(el) => (clientId = el)}
                    class="u-input mono vf-in"
                    autocomplete="off"
                    autocapitalize="off"
                    autocorrect="off"
                    spellcheck="false"
                    placeholder="user.xxxxxxxx"
                    data-1p-ignore="true"
                    data-lpignore="true"
                    data-bwignore="true"
                    aria-invalid={problems().client_id ? "true" : undefined}
                    aria-describedby="vt-wz-cid-h"
                    onInput={() => setProblems((x) => ({ ...x, client_id: "" }))}
                  />
                </div>
                <FieldWhy id="vt-wz-cid-h" why={problems().client_id} />
              </div>
            </Show>

            <For each={SECRETS(way())}>
              {(s) => (
                <div class="u-field vf-f vt-wz-sealed" data-key={s.key} data-state={problems()[s.key] ? "error" : undefined}>
                  <span class="vt-wz-l" id={`vt-wz-${s.key}-l`}>
                    {s.label}
                    <Show when={s.optional}>
                      <span class="vf-opt">Optional</span>
                    </Show>
                  </span>
                  <SealedSecretField name={s.label} id={`vt-wz-${s.key}`} placeholder={s.hint ?? "Paste it here"} busy={busy()} handleRef={(h) => sealed.set(s.key, h)} onMetaChange={(m) => (setFilled((f) => ({ ...f, [s.key]: !m.empty })), setProblems((x) => ({ ...x, [s.key]: "" })))} />
                  <FieldWhy id={`vt-wz-${s.key}-h`} why={problems()[s.key]} />
                </div>
              )}
            </For>
            <Show when={way() === "keepass_file"}>
              <PlainField id="vt-wz-keyfile" label="Key file" optional value={fields().keyfile_path ?? ""} placeholder="~/Documents/Passwords.keyx" mono onInput={(v) => setField("keyfile_path", v)} />
            </Show>
          </div>
        </Show>

        <Show when={step() === 3 && provider()}>
          <div class="vt-add-f vt-wz-sync">
            <PlainField id="vt-wz-label" label="Name" value={label()} placeholder={info()!.name} why={problems().label} onInput={(v) => (setLabel(v), setProblems((x) => ({ ...x, label: "" })))} />
            <ul class="us-rows vt-set">
              <SegRow name="Direction" data="direction" value={writes() ? direction() : "pull_only"} options={DIRECTIONS} locked={!writes()} line={writes() && direction() === "two_way" ? info()!.twoWay : undefined} onChange={(v) => (setDirection(v), yes())} />
              <SegRow name="Schedule" data="schedule" value={schedule()} options={SCHEDULES} onChange={(v) => (setSchedule(v), yes())} />
              <Show when={onHub() && info()!.jit}>
                <SegRow name="Storage" data="storage" value={mode()} options={STORAGE} line={STORAGE_LINE[mode()]} onChange={(v) => (setMode(v), yes())} />
              </Show>
              <SegRow name="Default access" data="access" value={access()} options={ACCESS} line={access() === "blanket" ? "Your Assistant uses these without asking" : undefined} onChange={(v) => (setAccess(v), yes())} />
            </ul>
            <Show when={scopeField() || !seeds()}>
              <Fold name="Limit what syncs" says={limits() || "Everything"} open={!!limits()} fault={!!problems().vaults || !!problems().allow_domains} data="limit">
                <Show when={scopeField()}>
                  {(f) => <TokenField id="vt-wz-v" name={f().name} placeholder={`All ${f().name.toLowerCase()}`} value={vaults()} check={(v) => scopeNameProblem(way(), v)} why={problems().vaults} onChange={(change) => (setVaults(change), setProblems((x) => ({ ...x, vaults: "" })), yes())} />}
                </Show>
                <Show when={!seeds()}>
                  <TokenField id="vt-wz-d" name="Only these websites" domains placeholder="Any website" value={domains()} why={problems().allow_domains} onChange={(change) => (setDomains(change), setProblems((x) => ({ ...x, allow_domains: "" })), yes())} />
                </Show>
              </Fold>
            </Show>
            <p class="u-note fault" role="alert" hidden={!why()}>
              <Ic i="i-fault" class="u-ic" />
              <span>{why()}</span>
            </p>
          </div>
        </Show>
      </div>
    </Sheet>
  );
}

/** Looks again for the manager where it was looked for, once something was put right there. */
function Again(props: { busy: boolean; onPress: () => void }): JSX.Element {
  return (
    <Btn icon="i-loop" class="vt-again" aria-disabled={props.busy ? "true" : undefined} aria-busy={props.busy ? "true" : undefined} onClick={() => props.onPress()}>
      {props.busy ? "Checking" : "Check again"}
    </Btn>
  );
}

/** The arrow keys walk a row of choices and take the one they land on, as a radio group's do; right to left, mirrored, as the tabs. */
function walk(e: KeyboardEvent & { currentTarget: HTMLElement }) {
  const all = [...e.currentTarget.querySelectorAll<HTMLButtonElement>('[role="radio"]')];
  const i = all.indexOf(document.activeElement as HTMLButtonElement);
  const side = getComputedStyle(e.currentTarget).direction === "rtl" ? -1 : 1;
  const by = { ArrowRight: side, ArrowDown: 1, ArrowLeft: -side, ArrowUp: -1 }[e.key];
  if (i < 0 || !by) return;
  e.preventDefault();
  const to = all[(i + by + all.length) % all.length]!;
  to.focus();
  to.click();
}
