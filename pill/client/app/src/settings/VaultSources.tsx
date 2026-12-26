// One password manager the vault syncs from, `#/settings/vault/sources/<id>` (VS-3; redrawn in VS-3R; wiki
// `security/vault-password-manager-sync` 5), top to bottom in the order it is asked about: whose it is and how it
// stands, with the one press that helps (Sync now, Resume, Update credential, Move) and the rest behind More; its figures in
// one strip; its conflicts, only while it has any; how it syncs; what it takes; the machines it syncs on; how it
// connects; Disconnect.
//
// Every change is the owner's (`vault.source_update`, `vault.source_sync`, `vault.source_delete`): the hub refuses
// anyone else, and the refusal is said in plain words. A change is drawn at once and sent in its turn (`vaultWrites.ts`).
// A source whose mass removal the hub holds says so here, and syncs only once the owner has said what goes. A credential is typed into a sealed field, sent once and never
// kept (`disk.ts` ALWAYS_SECRET keeps the whole command off the device); none is ever read back or shown.

import { For, Show, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import {
  CREDENTIAL_FIELDS, HEALTH_WORDS, PROVIDER_INFO, SCOPE_FIELDS, buildCredential, credentialFixes, directionLocked, entryLine, entryTitle, isMachine, keepItemsAllowed, lastSyncWords, machineTakes,
  massHeld, misplacedTo, moveSource, nextSyncWords, pruneNodeSettings, scheduleWith, scopeNameProblem, sourceErrorWords, sourceHealth, sourceNeed, sourceWritesBack, syncErrorQuiet, syncedWords, wayHasCredential, wayOfSource, websiteFilterWords,
} from "@pill/sync";
import type { ConnectWay, Row, SourceHealth, SyncDirectionKind, SyncEvery, SyncModeKind, VaultEntry, VaultSource } from "@pill/sync";
import { useHealth, useRows } from "../sync";
import { useModel } from "../model";
import { Ic, str } from "../ui";
import { Confirm, Sheet } from "../kit/Sheet";
import { Btn, IconBtn } from "../kit/Button";
import { Menu } from "../kit/Menu";
import { SealedSecretField } from "../kit/SealedSecretField";
import type { SealedSecretFieldHandle } from "../kit/SealedSecretField";
import { toast } from "../kit/Toast";
import { LDanger, LEmpty, LPage, LRow, LRows, LSection } from "./DetailParts";
import { LText, SwitchIn } from "./Form";
import type { Wrote } from "./Form";
import type { GoTo } from "./Settings";
import { plainWords } from "../shell/refusals";
import { HubAway, NO_LINE, lineUp, refreshVault, useLineAway, useNow, useSourcesIn, vaultEntries, vaultSourcesOf } from "./vaultParts";
import { vaultLockOn, vaultSend } from "./vaultLock";
import { EntryMark, ManagerMark } from "./vaultMarks";
import { FieldWhy, Fold, PlainField, SegRow, SetRow, TokenField } from "./vaultForm";
import type { ListEdit } from "./vaultForm";
import { ACCESS } from "./VaultAccess";
import { Paused } from "./VaultLockParts";
import { VaultConflictSheet } from "./VaultConflictSheet";
import { showSourceItems } from "./vaultPlace";
import { editSource, revOf, sourceAhead, sourceComing } from "./vaultWrites";
import type { RowAt, SourceEdit } from "./vaultWrites";

const reason = (a: unknown, fallback: string) => plainWords(str((a as { reason?: unknown }).reason), fallback) || fallback;

/** A credential put in place of the one kept (`vault.source_update`): true when the hub took it, else its refusal in plain words. */
async function saveCredential(id: string, credential: string): Promise<Wrote> {
  try {
    const a = await vaultSend("vault.source_update", { id, credential }).answer;
    return a.ok ? true : reason(a, "Not saved");
  } catch {
    return "Couldn't reach your hub. Try again.";
  }
}

/**
 * A source synced now (`vault.source_sync`), its answer said in a toast as counts, what left the vault among them.
 * `allowMass`: the owner has said a mass removal may go through; left out, the hub holds one (VS-1R4; an older hub knows
 * no such word, and lets any sync asked for go through, so a held source is never synced unasked: `VaultSourcePage`).
 */
export async function syncSource(s: VaultSource, mode: "pull" | "push" | "both" = "both", allowMass = false): Promise<boolean> {
  if (!lineUp()) {
    toast({ text: "Can't reach your hub", tone: "fault" });
    return false;
  }
  try {
    const a = await vaultSend("vault.source_sync", { id: s.id, mode, ...(allowMass ? { allow_mass: true } : {}) }).answer;
    if (!a.ok) {
      toast({ text: reason(a, "Not synced"), tone: "fault" });
      return false;
    }
    const out = ((a as { output?: unknown }).output ?? {}) as Record<string, unknown>;
    const err = str(out.error);
    if (err) toast(syncErrorQuiet(err) ? { text: sourceErrorWords(s, err) } : { text: sourceErrorWords(s, err), tone: "fault" });
    else toast({ text: syncedWords(out, mode) });
    void refreshVault(true);
    return !err;
  } catch {
    toast({ text: "Couldn't reach your hub. Try again.", tone: "fault" });
    return false;
  }
}

/** The owner's own machines (never a sandbox, never an agent-managed server), and whether each is online now. */
export function useOwnerMachines() {
  const nodes = useRows("node", () => ({ kind: "node", order: [{ field: "name" }] }));
  const health = useHealth();
  const machines = createMemo(() => nodes().filter(isMachine));
  const online = (n: Row) => {
    const h = ((health()?.places as Row[] | undefined) ?? []).find((x) => x.kind === "node" && x.id === n.id);
    return h ? h.up === true : n.online === true;
  };
  const nameOf = (id: string | undefined) => (id ? str(machines().find((n) => n.id === id)?.name) || "A machine" : "");
  const isMac = (n: Row) => /mac|darwin/i.test(str(n.os));
  return { machines, online, nameOf, isMac };
}

/** Where a source syncs from: the cloud, by the hub itself, or its first machine. */
export function whereWords(s: VaultSource, nameOf: (id: string | undefined) => string): string {
  // One that cannot sync there is only kept there: never promised round the clock.
  if (s.locality === "hub") return misplacedTo(s) ? "Cloud" : "Cloud 24/7";
  const first = nameOf(s.machine_pool[0]);
  return s.machine_pool.length > 1 ? `${first} +${s.machine_pool.length - 1}` : first || "No machine";
}
/** Where a misplaced source is kept, never read as where it syncs: `Set to cloud`, `From MacBook Pro`. */
const keptWords = (lead: "Set to" | "From", s: VaultSource, nameOf: (id: string | undefined) => string): string =>
  s.locality === "hub" ? `${lead} cloud` : s.machine_pool.length ? `${lead} ${whereWords(s, nameOf)}` : "No machine";

// ---- One source's page ----

export const DIRECTIONS: ReadonlyArray<{ value: SyncDirectionKind; name: string }> = [
  { value: "pull_only", name: "Pull only" },
  { value: "two_way", name: "Two-way" },
];
export const SCHEDULES: ReadonlyArray<{ value: SyncEvery; name: string }> = [
  { value: "daily", name: "Daily" },
  { value: "6h", name: "Every 6h" },
  { value: "manual", name: "Manual" },
];
export const STORAGE: ReadonlyArray<{ value: SyncModeKind; name: string }> = [
  { value: "mirror", name: "Sealed mirror" },
  { value: "jit_metadata", name: "Live fetch" },
];
/** What each way to keep a password comes to, in a line under the choice. */
export const STORAGE_LINE: Readonly<Record<SyncModeKind, string>> = {
  mirror: "Kept sealed in your hub",
  jit_metadata: "Fetched only when used",
};

/**
 * A new credential for a source, in the fields its way asks for (`CREDENTIAL_FIELDS`: a token; a Bitwarden API key's
 * client id, secret and master password; a KeePassXC database's password), sealed as the hub keeps it
 * (`buildCredential`), sent once and wiped as the sheet closes. Never shows the one kept.
 */
export function CredentialSheet(props: { source: VaultSource | null; onClose: () => void }): JSX.Element {
  const sealed = new Map<string, SealedSecretFieldHandle>();
  let plain: HTMLInputElement | undefined;
  const [busy, setBusy] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const [problems, setProblems] = createSignal<Record<string, string>>({});
  const [filled, setFilled] = createSignal<Record<string, boolean>>({});
  const way = () => (props.source ? wayOfSource(props.source) : "op_service");
  const fields = () => ((w) => (w ? CREDENTIAL_FIELDS[w] : []))(way());
  const wipe = () => {
    for (const h of sealed.values()) h.clear();
    if (plain) plain.value = "";
    setFilled({});
  };
  // Which opening a save belongs to: it closes at any time, and one answered after that changes nothing in the next.
  let session = 0;
  onCleanup(() => (session++, wipe()));
  const close = () => {
    session++;
    wipe();
    sealed.clear();
    setBusy(false);
    setWhy("");
    setProblems({});
    props.onClose();
  };
  const save = async () => {
    const s = props.source;
    const w = way();
    if (!s || !w || busy()) return;
    const secrets: Record<string, string> = {};
    for (const [k, h] of sealed) secrets[k] = h.read();
    if (plain) secrets[plain.dataset.key ?? "client_id"] = plain.value;
    const built = buildCredential(w, secrets, !!s.settings.keyfile_path);
    if (Object.keys(built.problems).length || !built.credential) {
      setProblems(Object.keys(built.problems).length ? built.problems : { [fields()[0]?.key ?? "token"]: "Required" });
      return;
    }
    setProblems({});
    // Never held to be sent later: what was typed stays, and nothing goes out.
    if (!lineUp()) return void setWhy(NO_LINE);
    const mine = session;
    setBusy(true);
    const saved = await saveCredential(s.id, built.credential);
    // Taken, whether or not the sheet is still there to say it.
    if (saved === true) toast({ text: "Credential updated" });
    if (mine !== session) return;
    if (saved === true) return void close();
    wipe();
    setBusy(false);
    setWhy(String(saved));
  };
  const any = () => Object.values(filled()).some(Boolean);
  return (
    <Sheet
      open={!!props.source}
      title="Update credential"
      onClose={close}
      class="vt-cred"
      initialFocus=".vt-cred input, .vt-cred textarea"
      foot={
        <>
          <Btn onClick={close}>Cancel</Btn>
          <Btn kind="pri" aria-disabled={busy() || !any() ? "true" : undefined} aria-busy={busy() ? "true" : undefined} onClick={() => void save()}>
            {busy() ? "Saving" : "Save"}
          </Btn>
        </>
      }
    >
      <div class="vt-add-f" data-way={way()}>
        <Show when={props.source}>
          {(s) => (
            <p class="vt-whose">
              <ManagerMark provider={s().provider} size={28} />
              <span class="vt-whose-n">{s().label}</span>
              <span class="vt-whose-s">{s().has_credential ? "Replaces the one kept" : ""}</span>
            </p>
          )}
        </Show>
        <For each={fields()}>
          {(f) => (
            <div class="u-field vf-f vt-wz-sealed" data-key={f.key} data-state={problems()[f.key] ? "error" : undefined}>
              <Show
                when={f.plain}
                fallback={
                  <>
                    <span class="vt-wz-l">{f.label}</span>
                    <SealedSecretField name={f.label} id={`vt-cred-${f.key}`} placeholder={f.hint ?? "Paste it here"} busy={busy()} handleRef={(h) => sealed.set(f.key, h)} onMetaChange={(m) => (setFilled((x) => ({ ...x, [f.key]: !m.empty })), setProblems((x) => ({ ...x, [f.key]: "" })), setWhy(""))} />
                  </>
                }
              >
                <label class="vt-wz-l" for={`vt-cred-${f.key}`}>
                  {f.label}
                </label>
                <div class="vf-box">
                  <input
                    id={`vt-cred-${f.key}`}
                    data-key={f.key}
                    ref={(el) => (plain = el)}
                    class="u-input mono vf-in"
                    autocomplete="off"
                    autocapitalize="off"
                    autocorrect="off"
                    spellcheck="false"
                    data-1p-ignore="true"
                    data-lpignore="true"
                    data-bwignore="true"
                    readonly={busy()}
                    onInput={(e) => (setFilled((x) => ({ ...x, [f.key]: !!e.currentTarget.value })), setProblems((x) => ({ ...x, [f.key]: "" })))}
                  />
                </div>
              </Show>
              <FieldWhy id={`vt-cred-${f.key}-h`} why={problems()[f.key]} />
            </div>
          )}
        </For>
        <p class="u-note fault" role="alert" hidden={!why()}>
          <Ic i="i-fault" class="u-ic" />
          <span>{why()}</span>
        </p>
      </div>
    </Sheet>
  );
}

/** Whether a choice is taken: a check on a filled round, or the round alone. Its button says it to a screen reader. */
export function Tick(props: { on: boolean }): JSX.Element {
  return (
    <span class="vt-tick" data-on={props.on ? "" : undefined} aria-hidden="true">
      <Show when={props.on}>
        <Ic i="i-check" class="u-ic" />
      </Show>
    </span>
  );
}

/**
 * The machines a way may sync on, each a choice with how it stands (`says`: what a probe found of its manager, while it is
 * online), and under one picked its database where the way reads a file; with none paired, the way to pairing one.
 */
export function MachinePicks(props: {
  id: string;
  /** Null: one no way connects any more (a kept Apple Passwords source, moved to a Mac). */
  way: ConnectWay | null;
  pool: readonly string[];
  onPool: (pool: string[]) => void;
  paths: Readonly<Record<string, string>>;
  onPath: (node: string, path: string) => void;
  /** By `path:<node>`. */
  problems: Readonly<Record<string, string>>;
  says?: (n: Row) => string | undefined;
  /** Left out where the sheet's own main button pairs one. */
  onPair?: () => void;
}): JSX.Element {
  const { machines, online, isMac } = useOwnerMachines();
  const macOnly = () => !machineTakes(props.way, false);
  const offered = createMemo(() => machines().filter((n) => machineTakes(props.way, isMac(n))));
  return (
    <Show
      when={offered().length}
      fallback={
        <div class="vt-pick vt-pick-said" data-vault="no-machine">
          <Ic i={macOnly() ? "i-laptop" : "i-server"} class="u-ic" />
          <span class="vt-pick-t">
            <span class="vt-pick-n">{macOnly() ? "No Mac paired yet" : "No machine paired yet"}</span>
            <span class="vt-pick-l">{macOnly() ? "Pair the Mac you use it on" : "Pair the one your file is on"}</span>
          </span>
          <Show when={props.onPair}>
            <Btn onClick={() => props.onPair?.()}>{macOnly() ? "Pair a Mac" : "Pair"}</Btn>
          </Show>
        </div>
      }
    >
      <div class="vt-ways" data-n={offered().length > 1 ? "many" : "one"} role="group" aria-labelledby={`${props.id}-pool-l`}>
        <For each={offered()}>
          {(n: Row) => {
            const id = str(n.id);
            const on = () => props.pool.includes(id);
            return (
              <div class="vt-wz-m" data-node={id}>
                <button type="button" class="vt-pick" role="checkbox" aria-checked={on() ? "true" : "false"} onClick={() => props.onPool(on() ? props.pool.filter((x) => x !== id) : [...props.pool, id])}>
                  <Ic i={isMac(n) ? "i-laptop" : "i-server"} class="u-ic" />
                  <span class="vt-pick-t">
                    <span class="vt-pick-n">{str(n.name) || "Machine"}</span>
                    <span class="vt-pick-l">{online(n) ? props.says?.(n) ?? "Online" : "Offline"}</span>
                  </span>
                  <Tick on={on()} />
                </button>
                <Show when={on() && props.way === "keepass_file"}>
                  <PlainField id={`${props.id}-p-${id}`} label={`Database on ${str(n.name) || "this machine"}`} value={props.paths[id] ?? ""} placeholder="~/Documents/Passwords.kdbx" why={props.problems[`path:${id}`]} mono onInput={(v) => props.onPath(id, v)} />
                </Show>
              </div>
            );
          }}
        </For>
      </div>
    </Show>
  );
}

/** What moves a misplaced source, as its button and its sheet say it. */
export const moveWords = (s: VaultSource): string => (misplacedTo(s) === "hub" ? "Move to cloud" : PROVIDER_INFO[s.provider].mac ? "Move to a Mac" : "Move to a machine");

/**
 * A source kept where its manager does not run (`misplacedTo`), moved to where it does: to the hub, or to the machines
 * picked here, the ones it named before picked already. The hub then syncs it at its next slot by itself.
 */
export function MoveSheet(props: { source: VaultSource | null; onClose: () => void; go: GoTo }): JSX.Element {
  const m = useModel();
  const { machines, online, nameOf, isMac } = useOwnerMachines();
  const [picked, setPicked] = createSignal<string[] | null>(null);
  const [typed, setTyped] = createSignal<Record<string, string>>({});
  const [problems, setProblems] = createSignal<Record<string, string>>({});
  const [busy, setBusy] = createSignal(false);
  const [why, setWhy] = createSignal("");
  // Held while its move is on its way: drawn moved already, the sheet still says where it goes.
  const [going, setGoing] = createSignal<{ title: string; to: "hub" | "machine_pool"; from: string } | null>(null);
  const to = () => going()?.to ?? (props.source ? misplacedTo(props.source) : null);
  const title = () => going()?.title ?? (props.source ? moveWords(props.source) : "Move");
  const from = (s: VaultSource) => going()?.from ?? keptWords("From", s, nameOf);
  const way = () => (props.source ? wayOfSource(props.source) : "keepass_file");
  const takes = createMemo(() => machines().filter((n) => machineTakes(way(), isMac(n))));
  /** Until the owner picks: the machines it named before, else the first that takes it, one online before one not. */
  const pool = () => {
    const now = picked();
    if (now) return now;
    const was = (props.source?.machine_pool ?? []).filter((id) => takes().some((n) => n.id === id));
    const first = takes().find(online) ?? takes()[0];
    return was.length ? was : first ? [str(first.id)] : [];
  };
  const paths = () => {
    const s = props.source;
    return Object.fromEntries(takes().map((n) => ((id) => [id, typed()[id] ?? s?.node_settings[id]?.database_path ?? s?.settings.database_path ?? ""])(str(n.id))));
  };
  // Which opening an answer belongs to: the sheet closes at any time, and one that comes after changes nothing in the next.
  let session = 0;
  onCleanup(() => session++);
  const close = () => {
    session++;
    setPicked(null);
    setTyped({});
    setProblems({});
    setBusy(false);
    setWhy("");
    setGoing(null);
    props.onClose();
  };
  const ready = () => to() !== "machine_pool" || takes().length > 0;
  const move = async () => {
    const s = props.source;
    const where = to();
    if (!s || !where || busy() || !ready()) return;
    const nodes = where === "hub" ? [] : pool();
    const at = way() === "keepass_file" ? paths() : {};
    const wrong: Record<string, string> = {};
    if (where === "machine_pool") {
      if (!nodes.length) wrong.machine_pool = PROVIDER_INFO[s.provider].mac ? "Pick a Mac" : "Pick a machine";
      if (way() === "keepass_file") for (const n of nodes) if (!/\.kdbx$/i.test((at[n] ?? "").trim())) wrong[`path:${n}`] = (at[n] ?? "").trim() ? "A .kdbx file" : "Required";
    }
    setProblems(wrong);
    if (Object.keys(wrong).length) return;
    if (!lineUp()) return void setWhy(NO_LINE);
    const mine = session;
    const id = s.id;
    setGoing({ title: title(), to: where, from: from(s) });
    setBusy(true);
    setWhy("");
    // Everything the change needs is read before it: it is worked out inside the source this sheet is given (`sourceAhead`),
    // so one that read `props.source` would make the source wait on itself, and the page with it.
    const w = await editSource(() => keptSource(m, id), (now) => moveSource(now, where, nodes, at), "Not moved");
    if (w === true) toast({ text: where === "hub" ? "Moved to cloud" : nodes.length === 1 ? `Moved to ${nameOf(nodes[0])}` : `Moved to ${nodes.length} machines` });
    else if (mine !== session) toast({ text: `${s.label} not moved`, tone: "fault" });
    if (mine !== session) return;
    if (w === true) return void close();
    setGoing(null);
    setBusy(false);
    setWhy(String(w));
  };
  return (
    <Sheet
      open={!!props.source}
      title={title()}
      onClose={close}
      class="vt-move"
      foot={
        <>
          <Btn onClick={close}>Cancel</Btn>
          {/* With nowhere to move it to yet, pairing one is the one thing to press. */}
          <Show
            when={ready()}
            fallback={
              <Btn kind="pri" class="vt-move-pair" onClick={() => (close(), props.go("places"))}>
                {machineTakes(way(), false) ? "Pair a machine" : "Pair a Mac"}
              </Btn>
            }
          >
            <Btn kind="pri" aria-disabled={busy() ? "true" : undefined} aria-busy={busy() ? "true" : undefined} onClick={() => void move()}>
              {busy() ? "Moving" : "Move"}
            </Btn>
          </Show>
        </>
      }
    >
      <div class="vt-add-f" data-to={to() ?? undefined}>
        <Show when={props.source}>
          {(s) => (
            <p class="vt-whose">
              <ManagerMark provider={s().provider} size={28} />
              <span class="vt-whose-n">{s().label}</span>
              <span class="vt-whose-s">{from(s())}</span>
            </p>
          )}
        </Show>
        <Show
          when={to() === "hub"}
          fallback={
            <div class="vt-wz-f vt-wz-pool" data-state={problems().machine_pool ? "error" : undefined}>
              {/* Seen over a choice of several; one alone needs no heading under a title that names it. */}
              <span class={takes().length > 1 ? "vt-wz-l" : "sr"} id="vt-mv-pool-l">
                {machineTakes(way(), false) ? "Machine" : "Mac"}
              </span>
              <MachinePicks
                id="vt-mv"
                way={way()}
                pool={pool()}
                onPool={(p) => (setPicked(p), setProblems((x) => ({ ...x, machine_pool: "" })))}
                paths={paths()}
                onPath={(n, v) => (setTyped((x) => ({ ...x, [n]: v })), setProblems((x) => ({ ...x, [`path:${n}`]: "" })))}
                problems={problems()}
              />
              <FieldWhy id="vt-mv-pool-h" why={problems().machine_pool} />
            </div>
          }
        >
          <div class="vt-pick vt-pick-said" data-vault="move-hub">
            <Ic i="i-cloud" class="u-ic" />
            <span class="vt-pick-t">
              <span class="vt-pick-n">Cloud 24/7</span>
              <span class="vt-pick-l">Your hub</span>
            </span>
          </div>
        </Show>
        <p class="u-note fault" role="alert" hidden={!why()}>
          <Ic i="i-fault" class="u-ic" />
          <span>{why()}</span>
        </p>
      </div>
    </Sheet>
  );
}

/** The provider's own settings that are no secret, as rows that open a field: a server, a database file, a key file. */
function ProviderSettings(props: { source: VaultSource; edit: (edit: SourceEdit) => Promise<Wrote>; nameOf: (id: string | undefined) => string }): JSX.Element {
  const s = () => props.source;
  const setSetting = (key: string, v: string) =>
    props.edit((now) => {
      const { [key]: _was, ...rest } = now.settings;
      return { settings: v ? { ...rest, [key]: v } : rest };
    });
  // A machine's own setting set or cleared; a machine left with none, or out of the pool, kept no map (`VaultSource::check`).
  const setNodeSetting = (node: string, key: string, v: string) =>
    props.edit((now) => ({ node_settings: pruneNodeSettings({ ...now.node_settings, [node]: { ...(now.node_settings[node] ?? {}), [key]: v } }, now.machine_pool) }));
  return (
    <>
      <Show when={s().provider === "bitwarden"}>
        <LText name="Server" value={s().settings.server_url ?? ""} mono placeholder="https://vault.bitwarden.com" check={(v) => (!v || /^https:\/\/[^\s/@]+(\/\S*)?$/i.test(v) ? "" : "Use an https:// address")} onSave={(v) => setSetting("server_url", v.replace(/\/+$/, ""))} />
      </Show>
      <Show when={s().provider === "keepassxc"}>
        <For each={s().machine_pool}>
          {(n) => (
            <LText name={`Database on ${props.nameOf(n)}`} value={s().node_settings[n]?.database_path ?? ""} mono none="Not set" placeholder="/Users/me/Passwords.kdbx" check={(v) => (!v || /\.kdbx$/i.test(v) ? "" : "A .kdbx file")} onSave={(v) => setNodeSetting(n, "database_path", v)} />
          )}
        </For>
        <LText name="Key file" value={s().settings.keyfile_path ?? ""} mono none="None" placeholder="/Users/me/Passwords.keyx" onSave={(v) => setSetting("keyfile_path", v)} />
      </Show>
    </>
  );
}

/** The machines a source syncs on, first first: each of the owner's machines, in or out, moved up or down. */
function MachinePool(props: { source: VaultSource; edit: (edit: SourceEdit) => Promise<Wrote> }): JSX.Element {
  const { machines, online, isMac } = useOwnerMachines();
  const s = () => props.source;
  const listed = createMemo(() => {
    const pool = s().machine_pool;
    const inPool = pool.map((id) => machines().find((n) => n.id === id)).filter((n): n is Row => !!n);
    const rest = machines().filter((n) => !pool.includes(str(n.id)) && machineTakes(wayOfSource(s()), isMac(n)));
    return [...inPool, ...rest];
  });
  const write = async (change: ListEdit) => {
    if (!change(s().machine_pool).length) return void toast({ text: "Keep one machine", tone: "fault" });
    // A machine let go takes its own settings with it, in the same change: the hub refuses settings of a machine not in the pool.
    const w = await props.edit((now) => {
      const pool = change(now.machine_pool);
      return { machine_pool: pool, node_settings: pruneNodeSettings(now.node_settings, pool) };
    });
    if (w !== true) toast({ text: String(w), tone: "fault" });
  };
  const move = (id: string, by: -1 | 1) =>
    void write((now) => {
      const pool = [...now];
      const at = pool.indexOf(id);
      const to = at + by;
      if (at >= 0 && to >= 0 && to < pool.length) [pool[at], pool[to]] = [pool[to]!, pool[at]!];
      return pool;
    });
  return (
    <Show when={listed().length} fallback={<LEmpty text="No machines paired" />}>
      <ul class="us-rows vt-set" aria-label="Machines">
        <For each={listed()}>
          {(n) => {
            const id = str(n.id);
            const at = () => s().machine_pool.indexOf(id);
            const inPool = () => at() >= 0;
            const many = () => s().machine_pool.length > 1;
            return (
              <SetRow
                id={`vt-pool-${id}`}
                name={str(n.name) || "Machine"}
                line={
                  <span class="vt-pl">
                    <span>{online(n) ? "Online" : "Offline"}</span>
                    <Show when={inPool() && many()}>
                      <span>{at() === 0 ? "Tried first" : `Tried ${at() + 1}${["st", "nd", "rd"][at()] ?? "th"}`}</span>
                    </Show>
                  </span>
                }
                data={{ "data-node": id }}
              >
                <Show when={inPool() && many()}>
                  <IconBtn icon="i-up" label={`Move ${str(n.name)} up`} disabled={at() === 0} onClick={() => move(id, -1)} />
                  <IconBtn icon="i-arrow-d" label={`Move ${str(n.name)} down`} disabled={at() === s().machine_pool.length - 1} onClick={() => move(id, 1)} />
                </Show>
                <SwitchIn id={`vt-pool-${id}`} checked={inPool()} onChange={(on) => void write((now) => (on ? [...now.filter((x) => x !== id), id] : now.filter((x) => x !== id)))} />
              </SetRow>
            );
          }}
        </For>
      </ul>
    </Show>
  );
}

/** The states a source's head says in the fault's colour: what stops it, or waits on the owner. */
const HEALTH_BAD: ReadonlySet<SourceHealth> = new Set<SourceHealth>(["halted", "held", "behind", "failing", "conflicts"]);

/** The source `id` as the copy has it, with its row's own revision. */
function keptSource(m: ReturnType<typeof useModel>, id: string): RowAt<VaultSource> | null {
  const ws = m.workspace();
  const row = vaultSourcesOf(ws).find((s) => s.id === id);
  return row ? { row, rev: revOf(ws) } : null;
}

export function VaultSourcePage(props: { id: string; go: GoTo }): JSX.Element {
  const m = useModel();
  if (vaultEntries() === null) void refreshVault();
  const kept = (id: string) => keptSource(m, id);
  // As it will stand once the changes made here are in: every control reads it, and the next change is made to it.
  const source = createMemo(() => ((at) => at && sourceAhead(at))(kept(props.id)));
  // Read from the model, never from a memo: changes still waiting go out once this page is left, and its memos stop with it.
  const edit = (change: SourceEdit) => {
    const id = props.id;
    return editSource(() => kept(id), change);
  };
  const sourcesIn = useSourcesIn();
  const away = useLineAway();
  const { nameOf, machines, online } = useOwnerMachines();
  const now = useNow();
  const [syncing, setSyncing] = createSignal<"" | "both" | "push">("");
  const [pausing, setPausing] = createSignal(false);
  const [cred, setCred] = createSignal(false);
  const [moving, setMoving] = createSignal(false);
  const [resolving, setResolving] = createSignal<VaultEntry | null>(null);
  const [disconnecting, setDisconnecting] = createSignal(false);
  const [keepItems, setKeepItems] = createSignal(true);
  const [delBusy, setDelBusy] = createSignal(false);
  const [delWhy, setDelWhy] = createSignal("");
  const conflicts = createMemo(() => (vaultEntries() ?? []).filter((e) => e.source_id === props.id && e.sync_state === "conflict"));
  // A sync that would let a held mass removal through is asked about first, with what goes.
  const [removing, setRemoving] = createSignal(false);
  const run = async (mode: "both" | "push", allowMass = false) => {
    const s = source();
    if (!s || syncing()) return;
    if (mode === "both" && massHeld(s) && !allowMass) return void setRemoving(true);
    setSyncing(mode);
    await syncSource(s, mode, allowMass);
    setSyncing("");
  };
  const pause = async () => {
    const s = source();
    if (!s || pausing()) return;
    const paused = !s.paused;
    setPausing(true);
    const w = await edit(() => ({ paused }));
    setPausing(false);
    if (w !== true) toast({ text: String(w), tone: "fault" });
  };
  // Which opening of Disconnect an answer belongs to: the hub answers once a running sync ends, minutes later at worst. One
  // that comes after Cancel, or once the page is left, is said where the person is now and takes them nowhere.
  let session = 0;
  onCleanup(() => session++);
  const shut = () => {
    session++;
    setDisconnecting(false);
    setDelBusy(false);
    setDelWhy("");
  };
  const disconnect = async () => {
    const s = source();
    if (!s) return;
    if (!lineUp()) return void setDelWhy(NO_LINE);
    const mine = session;
    setDelBusy(true);
    setDelWhy("");
    let no = "Not disconnected";
    try {
      const a = await vaultSend("vault.source_delete", { id: s.id, keep_items: keepItems() && keepItemsAllowed(s) }).answer;
      if (a.ok) {
        void refreshVault(true);
        if (mine !== session) return void toast({ text: `${s.label} disconnected` });
        shut();
        props.go("vault");
        return;
      }
      no = reason(a, no);
    } catch {
      /* said below */
    }
    if (mine !== session) return void toast({ text: `${s.label} not disconnected`, tone: "fault" });
    setDelBusy(false);
    setDelWhy(no);
  };
  const info = () => PROVIDER_INFO[source()!.provider];
  const named = () => source()!.label !== info().name;
  const way = () => wayOfSource(source()!);
  const locked = () => directionLocked(source()!);
  const keepable = () => keepItemsAllowed(source()!);
  const hasSettings = () => ["bitwarden", "keepassxc"].includes(source()!.provider);
  const scopeField = () => ((w) => (w ? SCOPE_FIELDS[w] : null))(way());
  /** One list of what it takes, changed on its own: the others stay as they stand when its turn comes. */
  const scope = (list: "vaults" | "allow_domains" | "deny_domains") => (change: ListEdit) => edit((now) => ({ scope: { ...now.scope, [list]: change(now.scope[list]) } }));
  // What is wrong, in its own words (a sign-in refused, a machine offline), else how it stands.
  const health = () => sourceHealth(source()!);
  // A machine back since the last try is not said to be offline: the source is behind, and syncs soon.
  const back = () => source()!.locality === "machine_pool" && machines().some((n) => source()!.machine_pool.includes(str(n.id)) && online(n));
  const stale = () => back() && ["machine_away", "machine_went_away"].includes(source()!.status.last_error_code ?? "");
  const bad = () => HEALTH_BAD.has(health()) && !stale();
  const words = () => (health() === "conflicts" || !bad() ? "" : sourceErrorWords(source()!)) || sourceNeed(source()!, now())?.words || HEALTH_WORDS[health()];
  // A misplaced one is only set to its place: `MacBook Pro`, `Only syncs in the cloud` would read as said of the Mac.
  const place = () => (misplacedTo(source()!) ? keptWords("Set to", source()!, nameOf) : whereWords(source()!, nameOf));
  // The one thing to press: a sign-in refused is fixed by its credential, a paused source by Resume, one kept where it cannot sync moved, any other synced.
  const lead = (): "credential" | "resume" | "move" | "sync" => (source()!.paused ? "resume" : misplacedTo(source()!) ? "move" : source()!.status.halted && credentialFixes(source()!) ? "credential" : "sync");
  const owed = () => source()!.status.pending_writebacks + source()!.status.failed_writebacks;
  const act = (v: string) => {
    if (v === "sync") void run("both");
    else if (v === "push") void run("push");
    else if (v === "pause") void pause();
    else if (v === "credential") setCred(true);
    else if (v === "move") setMoving(true);
  };
  const more = () => [
    ...(source()!.paused && misplacedTo(source()!) ? [{ value: "move", label: moveWords(source()!), icon: misplacedTo(source()!) === "hub" ? "i-cloud" : PROVIDER_INFO[source()!.provider].mac ? "i-laptop" : "i-server" }] : []),
    // Nothing is sent or read where its manager does not run: a sync is offered again once it has moved.
    ...(lead() === "sync" || source()!.paused || misplacedTo(source()!) ? [] : [{ value: "sync", label: "Sync now", icon: "i-loop" }]),
    ...(owed() && !source()!.paused && !misplacedTo(source()!) ? [{ value: "push", label: "Send changes now", icon: "i-upl" }] : []),
    ...(wayHasCredential(way()) && lead() !== "credential" ? [{ value: "credential", label: "Update credential", icon: "i-key" }] : []),
    ...(source()!.paused ? [] : [{ value: "pause", label: "Pause", icon: "i-pause" }]),
  ];
  return (
    <LPage label={source()?.label ?? "Source"} wide>
      <div class="vt-col">
        {/* Not found is said only once it is known: never while the rows are on their way, nor of one just connected. */}
        <Show when={source()} fallback={<Show when={sourcesIn() && !sourceComing(props.id, revOf(m.workspace()))} fallback={<Show when={away()}>{<HubAway />}</Show>}>{<LEmpty text="Not found" />}</Show>}>
          {(s) => (
            <>
              <header class="vt-head" data-vault="source-head">
                <ManagerMark provider={s().provider} size={44} />
                <div class="vt-head-t">
                  {/* The page's title is its name; one named as its manager is leads with where it syncs from instead. */}
                  <h2 class="vt-head-n">{named() ? info().name : place()}</h2>
                  <p class="vt-head-s">
                    <Show when={named()}>
                      <span>{place()}</span>
                    </Show>
                    <span class={bad() ? "vt-health fault" : "vt-health"} data-health={health()}>
                      {words()}
                    </span>
                  </p>
                </div>
                <div class="vt-head-a">
                  <Show when={lead() === "credential"}>
                    <Btn kind="pri" class="vt-cred-b" onClick={() => setCred(true)}>
                      Update credential
                    </Btn>
                  </Show>
                  <Show when={lead() === "resume"}>
                    <Btn kind="pri" icon="i-play" aria-busy={pausing() ? "true" : undefined} aria-disabled={pausing() ? "true" : undefined} onClick={() => void pause()}>
                      Resume
                    </Btn>
                  </Show>
                  <Show when={lead() === "move"}>
                    <Btn kind="pri" class="vt-move-b" onClick={() => setMoving(true)}>
                      {moveWords(s())}
                    </Btn>
                  </Show>
                  <Show when={lead() === "sync"}>
                    <Btn kind="pri" icon="i-loop" class="vt-sync-b" aria-busy={syncing() ? "true" : undefined} aria-disabled={syncing() ? "true" : undefined} onClick={() => void run("both")}>
                      {syncing() ? "Syncing" : "Sync now"}
                    </Btn>
                  </Show>
                  <Show when={more().length}>
                    <Menu label={`More for ${s().label}`} triggerClass="u-ib vt-more-b" trigger={<Ic i="i-more" class="u-ic" />} items={more()} onSelect={act} align="end" />
                  </Show>
                </div>
              </header>

              <Show when={massHeld(s()) && !s().paused}>
                <section class="vt-strip" data-vault="held" aria-label="Mass removal held">
                  <span class="vt-strip-t">
                    <span class="vt-strip-n">Most logins missing from its last sync</span>
                    <span class="vt-strip-s">None removed from Pill</span>
                  </span>
                  <Btn class="vt-strip-b" onClick={() => setRemoving(true)}>
                    Review
                  </Btn>
                </section>
              </Show>

              <dl class="vt-stats" data-vault="source-status" aria-label="Status">
                <div>
                  <dt>Items</dt>
                  <dd class="num">
                    <Show when={s().status.item_count} fallback="0">
                      <button type="button" class="vt-stat-b" aria-label={`Show ${s().status.item_count} items`} onClick={() => (showSourceItems(s().id), props.go("vault"))}>
                        <span class="vt-stat-t">{s().status.item_count}</span>
                        <Ic i="i-chev" class="ic s" />
                      </button>
                    </Show>
                  </dd>
                </div>
                <div>
                  <dt>Last sync</dt>
                  <dd class="num">{lastSyncWords(s().status.last_pull_at, now())}</dd>
                </div>
                <div>
                  <dt>Next sync</dt>
                  <dd class="num">{nextSyncWords(s(), now(), back())}</dd>
                </div>
                <div>
                  <dt>{s().status.failed_writebacks ? "Not sent" : "Pending"}</dt>
                  <dd class={s().status.failed_writebacks ? "num fault" : "num"}>{s().status.failed_writebacks || s().status.pending_writebacks}</dd>
                </div>
              </dl>

              <Show when={conflicts().length}>
                <LSection name="Conflicts" class="vt-sec" data={{ "data-vault": "source-conflicts" }}>
                  <LRows label="Conflicts" class="vt-rows">
                    <For each={conflicts()}>
                      {(e) => (
                        <LRow
                          name={entryTitle(e)}
                          line={entryLine(e) || undefined}
                          lead={<EntryMark entry={e} size={32} />}
                          end={
                            <Btn class="vt-resolve" aria-label={`Resolve ${entryTitle(e)}`} onClick={() => setResolving(e)}>
                              Resolve
                            </Btn>
                          }
                          data={{ "data-conflict": e.name }}
                        />
                      )}
                    </For>
                  </LRows>
                </LSection>
              </Show>

              <LSection name="Sync" class="vt-sec" data={{ "data-vault": "source-sync" }}>
                <ul class="us-rows vt-set">
                  <SegRow name="Direction" data="direction" value={locked() ? "pull_only" : s().direction} options={DIRECTIONS} locked={locked()} line={sourceWritesBack(s()) ? info().twoWay : undefined} onChange={(v) => edit(() => ({ direction: v }))} />
                  <SegRow name="Schedule" data="schedule" value={s().schedule.every} options={SCHEDULES} onChange={(v) => edit((now) => ({ schedule: scheduleWith(now.schedule, v) }))} />
                  <Show when={s().locality === "hub" && info().jit}>
                    <SegRow name="Storage" data="storage" value={s().mode} options={STORAGE} line={STORAGE_LINE[s().mode]} onChange={(v) => edit(() => ({ mode: v }))} />
                  </Show>
                  <SegRow name="Default access" data="access" line={s().default_policy === "blanket" && vaultLockOn() ? <Paused /> : undefined} value={s().default_policy} options={ACCESS} onChange={(v) => edit(() => ({ default_policy: v }))} />
                </ul>
              </LSection>

              <LSection name="What syncs" class="vt-sec" data={{ "data-vault": "source-scope" }}>
                <LRows class="vt-set">
                  {/* A name kept by a way that takes none (an agent's, an older source's) still shows, to be let go. */}
                  <Show when={scopeField() || s().scope.vaults.length}>
                    <li>
                      <TokenField id="vt-sc-v" name={scopeField()?.name ?? "Vaults"} placeholder={`All ${(scopeField()?.name ?? "vaults").toLowerCase()}`} value={s().scope.vaults} check={(v) => scopeNameProblem(way(), v)} onChange={scope("vaults")} />
                    </li>
                  </Show>
                  <li>
                    <Fold name="Filter by website" says={websiteFilterWords(s().scope) || "Off"} open={!!websiteFilterWords(s().scope)} data="websites">
                      <TokenField id="vt-sc-a" name="Only these websites" domains placeholder="Any website" value={s().scope.allow_domains} onChange={scope("allow_domains")} />
                      <TokenField id="vt-sc-d" name="Never these websites" domains placeholder="None" value={s().scope.deny_domains} onChange={scope("deny_domains")} />
                    </Fold>
                  </li>
                </LRows>
              </LSection>

              {/* No order of machines mends one that syncs on none of them. */}
              <Show when={s().locality === "machine_pool" && !misplacedTo(s())}>
                <LSection name="Machines" class="vt-sec" data={{ "data-vault": "source-pool" }}>
                  <MachinePool source={s()} edit={edit} />
                </LSection>
              </Show>

              <LSection name="Connection" class="vt-sec" data={{ "data-vault": "source-connection" }}>
                <LRows class="vt-set">
                  <LText name="Name" value={s().label} most={80} check={(v) => (v.trim() ? "" : "Required")} onSave={(v) => edit(() => ({ label: v.trim() }))} />
                  {/* A way that unlocks on the machine (1Password's or Dashlane's desktop app) keeps no credential. */}
                  <Show when={wayHasCredential(way())}>
                    <LRow name="Credential" value={s().has_credential ? "Sealed" : "None"} onOpen={() => setCred(true)} label="Update credential" class="vt-cred-r" />
                  </Show>
                  <Show when={hasSettings()}>
                    <ProviderSettings source={s()} edit={edit} nameOf={nameOf} />
                  </Show>
                </LRows>
              </LSection>

              <Confirm
                open={removing()}
                title="Remove the missing logins?"
                lead={`${s().status.item_count} logins are in Pill, and most were missing from ${info().name} at the last sync. Any still missing stop working now and are deleted after 7 days.`}
                ok="Sync and remove"
                safe="Keep them"
                danger
                onOk={() => (setRemoving(false), void run("both", true))}
                onCancel={() => setRemoving(false)}
              />

              <LDanger label="Disconnect" onPress={() => setDisconnecting(true)} />
              <Confirm
                open={disconnecting()}
                title={`Disconnect ${s().label}?`}
                lead={!keepable() ? "Its logins leave the vault: their passwords were never kept here." : keepItems() ? "Its logins stay in the vault as your own." : "Its logins leave the vault with their permissions."}
                ok="Disconnect"
                danger
                busy={delBusy()}
                why={delWhy()}
                onOk={() => void disconnect()}
                onCancel={shut}
              >
                <Show when={keepable()}>
                  <div class="us-row vt-set-r vt-keep">
                    <span class="vt-set-n" id="vt-keep-n">
                      Keep its logins in the vault
                    </span>
                    <SwitchIn id="vt-keep-n" checked={keepItems()} onChange={setKeepItems} />
                  </div>
                </Show>
              </Confirm>
              <CredentialSheet source={cred() ? s() : null} onClose={() => setCred(false)} />
              <MoveSheet source={moving() ? s() : null} onClose={() => setMoving(false)} go={props.go} />
              <VaultConflictSheet entry={resolving()} onClose={() => setResolving(null)} />
            </>
          )}
        </Show>
      </div>
    </LPage>
  );
}
