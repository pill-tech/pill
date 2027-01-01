// Who may use a vault card, login or an agent's one-time code without asking (VC-3; VS-3R; AVW-2; VUX-1): the Personal
// Assistant, Home's other threads, then the projects, each Ask each time or Always allow (`secret.set_policy`, the owner's
// alone; the hub refuses anyone else and says so).
//
// One shape for every grant, here and on a project's page: whose it is, then its choice; a card's, always allowed, has its
// limit on the line under it. Every name starts on one edge and every control fills one track to the other, so nothing is
// set in and nothing hangs under a name. While a Vault password is on that is said once, over them all (`PausedRow`).
//
// Ask each time is what every project starts on, so only those allowed more are listed; the rest are one press away in a
// menu. One asked again here stays in sight until the page is left, so the press can be taken back. A login may be kept to
// some websites. A synced login with no policy of its own follows its source (`default_policy`), says so, and goes back to
// it in one press.

import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { capGrant, capText, entryTitle, fromManager, loginPolicyFor, majorText, ownerProject, policyCleared, policyKept } from "@pill/sync";
// From its own module, as the secret form's names: a project's page loads this one. Each is said as it is drawn (`ACCESS`).
import { ACCESS_WORDS } from "@pill/sync/vault";
import type { PolicyGrant, PolicyMode, Row, VaultEntry, VaultPolicy, VaultSource } from "@pill/sync";
import { isImeComposing } from "../kit/ime";
import { useModel } from "../model";
import { Ic, str } from "../ui";
import { Select } from "../Select";
import { Confirm } from "../kit/Sheet";
import { Menu } from "../kit/Menu";
import { toast } from "../kit/Toast";
import { Seg } from "../kit/Field";
import { LSection } from "./DetailParts";
import { SwitchIn } from "./Form";
import type { Wrote } from "./Form";
import { PausedRow } from "./VaultLockParts";
import { ItemFacts } from "./vaultItem";
import { agentMade, agentWritesOn, loginAnywhereOn, refreshVault, vaultEntries, vaultSourcesOf, vaultSyncEnabled } from "./vaultParts";
import { SetRow, TokenField } from "./vaultForm";
import { vaultLockOn } from "./vaultLock";
import { editPolicy, policyAhead, revOf } from "./vaultWrites";
import type { PolicyEdit, PolicyStand, RowAt } from "./vaultWrites";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { syncSaid } from "./syncSaid";
import { factComma } from "./commas";
import { Within, asPart } from "./Within";

/** The currencies a cap is set in. */
const CURRENCIES = ["USD", "EUR", "GBP", "AED", "CHF", "CAD", "AUD", "SGD", "JPY"].map((c) => ({ value: c, name: c }));
/** The two grants, in the words every place that offers them uses. */
export const ACCESS: ReadonlyArray<{ value: PolicyMode; name: string }> = [
  { value: "ask_each_time", get name() { return syncSaid(ACCESS_WORDS.ask_each_time); } },
  { value: "blanket", get name() { return syncSaid(ACCESS_WORDS.blanket); } },
];
/** The same while a Vault password is on: the one always allowed waits, and its mark says so. */
const ACCESS_WAITS = ACCESS.map((o) => (o.value === "blanket" ? { value: o.value, get name() { return o.name; }, icon: "i-pause" } : o));
const ASKS: PolicyGrant = { mode: "ask_each_time", max_amount_minor: null, currency: null, note: "" };

type Workspace = Parameters<typeof revOf>[0] & Record<string, unknown>;
/**
 * The policy of `name` as the workspace's row has it. A synced login with none of its own reads its source's default for
 * the Assistant (`source`), so the first one written keeps that grant.
 */
export function policyStanding(ws: Workspace | null | undefined, name: string, source: string | null): RowAt<PolicyStand> {
  const sourceDefault = source ? (vaultSourcesOf(ws).find((s) => s.id === source)?.default_policy ?? null) : null;
  return { row: { policy: loginPolicyFor(ws?.vault_policies, name, sourceDefault), own: policyKept(ws?.vault_policies, name), base: loginPolicyFor([], name, sourceDefault) }, rev: revOf(ws) };
}

/** Whether who may use an entry is said and changed here: a card's, a login's, an agent's one-time code's; nothing of a synced one with sync off. */
export const hasGrants = (e: VaultEntry): boolean =>
  e.kind === "card" || (e.kind === "password" && (vaultSyncEnabled() || (agentWritesOn() && !fromManager(e)))) || (e.kind === "totp" && agentMade(e));
/**
 * Whether what an entry's Access would say is a guess: its sync could not be read, nor which source it follows, and it has no
 * policy of its own. "Ask each time" may be wrong, and a first policy written over it would take a grant its source gives.
 */
export const accessUnknown = (e: VaultEntry, policies: unknown): boolean => e.provenance_unread === true && !e.source_id && !policyKept(policies, e.name);
/** The one project an entry is kept for, where the hub says it (a sealed project's): no other work reaches it, whatever its policy says. */
const keptFor = (e: VaultEntry): string | null => (e.kind === "card" || !agentWritesOn() ? null : ownerProject(e.owner));

/** Who may use an entry without asking, for a list: worked out once for the whole vault, never per row drawn. */
export interface Allowed {
  has: boolean;
  /** The Assistant may be let use it: not one kept for a single project. */
  assistant: boolean;
  /** Who is always allowed: the Assistant, Home, then how many projects. */
  who: string;
  /** The same in a narrow column: the first of them, and how many more. */
  brief: string;
  /** The first limit kept with a grant. */
  cap: string;
  /** Kept from projects altogether. */
  hidden: boolean;
}
const NOBODY: Allowed = { has: false, assistant: false, who: "", brief: "", cap: "", hidden: false };
export function allowedOf(e: VaultEntry, policies: unknown, sources: readonly VaultSource[]): Allowed {
  // One whose sync could not be read is given to no one till it is, whatever is set for it.
  if (!hasGrants(e) || e.provenance_unread) return NOBODY;
  const policy = loginPolicyFor(policies, e.name, e.kind === "card" ? null : sources.find((s) => s.id === e.source_id)?.default_policy);
  const only = keptFor(e);
  const free = (g: PolicyGrant | undefined) => g?.mode === "blanket";
  const projects = Object.entries(policy.projects).filter(([id, g]) => free(g) && (!only || id === only)).map(([, g]) => g);
  const [assistant, home] = [!only && free(policy.assistant), !only && agentWritesOn() && free(policy.home)];
  const capped = [...(assistant ? [policy.assistant] : []), ...(home ? [policy.home!] : []), ...projects].find((g) => g.max_amount_minor && g.currency);
  const named = [...(assistant ? [t("settings.auth.assistant")] : []), ...(home ? [t("settingsInline.vaultAccess.home")] : [])];
  const some = projects.length ? t(projects.length === 1 ? "settings.nodeSpotlightModel.projects.one" : "settingsInline.projectPage.projects", { n: projects.length }) : "";
  const more = named.length - 1 + projects.length;
  return {
    has: true,
    assistant: !only,
    who: [...named, some].filter(Boolean).join(factComma()),
    brief: !named.length ? some : more ? `${named[0]} +${more}` : named[0]!,
    cap: capped ? capText(capped.max_amount_minor!, capped.currency!) : "",
    hidden: !only && !policy.allow_projects_list,
  };
}

/**
 * The workspace row's policy for one secret, with the changes to it on their way (`vaultWrites.ts`). A synced login with
 * none kept yet reads its source's default for the Assistant (`sourceId`), so the first one written keeps that grant.
 */
export function usePolicy(secret: () => string, sourceId?: () => string | null) {
  const m = useModel();
  /** The policy of `name` as the copy has it: read from the model, as a change may go out once this page is left. */
  const standing = (name: string, source: string | null): RowAt<PolicyStand> => policyStanding(m.workspace(), name, source);
  const source = () => sourceId?.() ?? null;
  // Compared by what it says, not by object: a workspace row changed elsewhere (another setting, another card) reads the
  // same policy again, and nothing drawn from it moves.
  const text = createMemo(() => JSON.stringify(policyAhead(secret(), standing(secret(), source()))));
  const shown = createMemo(() => JSON.parse(text()) as PolicyStand);
  const now = () => shown().policy;
  /** Whether the policy shown is the secret's own (kept, or on its way), not its source's default. */
  const own = () => shown().own;
  const [why, setWhy] = createSignal("");
  let left = false;
  onCleanup(() => (left = true));
  /**
   * Makes `edit` to it: true once the hub took it, else why not. An edit is made to the policy it is given, never to the
   * one drawn (`now`): that may hold a change the hub is about to refuse. `quiet`: the control says why itself, beside it.
   * One refused once the page is left is said where the person is now: they may think a grant taken back.
   */
  const write = async (edit: PolicyEdit, quiet = false): Promise<Wrote> => {
    const name = secret();
    const from = source();
    setWhy("");
    const w = await editPolicy(name, () => (m.workspace() ? standing(name, from) : null), edit);
    if (w !== true && left) {
      const e = (vaultEntries() ?? []).find((x) => x.name === name);
      toast({ text: t("settings.vaultAccess.accessNotChanged", { entryTitle: e ? entryTitle(e) : name }), tone: "fault" });
    } else if (w !== true && !quiet) setWhy(String(w));
    return w;
  };
  /** Its own policy let go (VS-1R2 `clear`): a synced login follows its source again. */
  const clear = () => write((was) => policyCleared(was.secret));
  return { now, write, why, own, clear };
}
/** A project's grant in a policy changed, the rest of it as it stands. */
const withProject = (now: VaultPolicy, id: string, change: (g: PolicyGrant) => PolicyGrant): VaultPolicy => ({ ...now, projects: { ...now.projects, [id]: change(now.projects[id] ?? ASKS) } });
/** What a cap field changes of a grant: never its mode, which may be changing too. */
type CapPart = Pick<PolicyGrant, "max_amount_minor" | "currency">;

/** A card's cap per use: an amount and its currency, kept in minor units by the currency's own exponent (JPY none). */
function Cap(props: { id: string; name: string; grant: PolicyGrant; onChange: (cap: CapPart) => void }): JSX.Element {
  // The currency is the row's own pick (seeded from the grant), so it may be picked before any amount is typed.
  const [picked, setPicked] = createSignal<string>(props.grant.currency || "USD");
  const shown = (m: number | null | undefined, currency: string) => (m ? majorText(m, currency) : "");
  const [major, setMajor] = createSignal<string>(shown(props.grant.max_amount_minor, props.grant.currency || "USD"));
  const [why, setWhy] = createSignal("");
  let field: HTMLInputElement | undefined;
  // The policy read again with the same cap (its row in, another grant of it changed) never puts back what is being typed;
  // out of the field it does, or an amount that was never sent would stand there as if it were kept.
  createEffect(
    () => [props.grant.max_amount_minor ?? null, props.grant.currency ?? null] as const,
    ([m, c], was) => {
      if (was && was[0] === m && was[1] === c && document.activeElement === field) return;
      // The grant as kept: its cap, and its currency when it has one (a pick with no cap yet stays the row's).
      if (c) setPicked(c);
      setMajor(shown(m, c || "USD"));
      // Said of what was typed, which is gone.
      setWhy("");
    },
  );
  const commit = (currency = picked()) => {
    const next = capGrant(props.grant, major(), currency);
    if (next === "bad") return void setWhy(t("settings.vaultAccess.notAmount"));
    setWhy("");
    if (next) props.onChange({ max_amount_minor: next.max_amount_minor, currency: next.currency });
  };
  return (
    <span class="vt-cap">
      <span class="vt-cap-in">
        {/* Its press keeps the focus where it is: the amount left for a moment would save itself half typed. */}
        <label class="vt-cap-n" for={`${props.id}-cap`} onMouseDown={(e) => e.preventDefault()}>
          <Within words={t("settings.vaultAccess.limitPerUseLabel", { per: asPart(t("settings.vaultAccess.perUse")) })} draw={(v) => <span>{v}</span>} />
        </label>
        <input
          id={`${props.id}-cap`}
          ref={(el) => (field = el)}
          class="num vt-amt"
          style={{ "--n": String(major().length || 6) }}
          inputmode="decimal"
          placeholder={t("settingsInline.advancedWords.noLimit")}
          aria-label={t("settings.vaultAccess.limitPerUse", { name: props.name })}
          value={major()}
          aria-invalid={why() ? "true" : undefined}
          aria-describedby={why() ? `${props.id}-cap-h` : undefined}
          onInput={(e) => (setMajor(e.currentTarget.value), setWhy(""))}
          onBlur={() => commit()}
          onKeyDown={(e) => e.key === "Enter" && !isImeComposing(e) && (e.preventDefault(), commit())}
        />
        {/* A new currency keeps the amount as it reads (5,000 stays 5,000), scaled by the new one's exponent. */}
        <Select
          class="vt-cur"
          aria-label={t("settings.vaultAccess.currency", { name: props.name })}
          value={picked()}
          options={CURRENCIES}
          onChange={(c) => {
            setPicked(c);
            commit(c);
          }}
        />
      </span>
      <Show when={why()}>
        <span class="vt-cap-h" id={`${props.id}-cap-h`} role="alert">
          {why()}
        </span>
      </Show>
    </span>
  );
}

/**
 * One grant: whose, its choice, and a card's limit under it while it is always allowed. `use`: what is granted, for a
 * screen reader. One that waits for the Vault password says so on its choice.
 */
function Grant(props: { id: string; name: string; use: string; line?: JSX.Element; grant: PolicyGrant; card: boolean; data: Record<`data-${string}`, string>; fault?: string; onChange: (part: Partial<PolicyGrant>) => void }): JSX.Element {
  const free = () => props.grant.mode === "blanket";
  const paused = () => free() && vaultLockOn();
  return (
    <>
      <SetRow name={props.name} line={props.line} fault={props.fault} data={{ ...props.data, ...(paused() ? { "data-paused": "" } : {}) }}>
        <Seg label={t(paused() ? "settings.vaultAccess.paused.yes" : "settings.vaultAccess.paused.no", { name: props.name, use: props.use })} class="vt-seg" value={props.grant.mode} options={paused() ? ACCESS_WAITS : ACCESS} onChange={(mode) => props.onChange({ mode })} />
      </SetRow>
      <Show when={props.card && free()}>
        <li data-limit={props.id}>
          <Cap id={props.id} name={props.name} grant={props.grant} onChange={props.onChange} />
        </li>
      </Show>
    </>
  );
}

/** Who may use one entry (a card, a login, an agent's one-time code) without asking; `source`: the one a synced login follows until it has a policy of its own. */
export function AccessSection(props: { entry: VaultEntry; source: VaultSource | null }): JSX.Element {
  const m = useModel();
  const isCard = () => props.entry.kind === "card";
  const isLogin = () => props.entry.kind === "password";
  // A synced login with no policy of its own reads its source's default for the Assistant (VS-1 Review 2).
  const { now, write, why, own, clear } = usePolicy(
    () => props.entry.name,
    () => (isCard() ? null : (props.source?.id ?? null)),
  );
  const projects = createMemo(() => m.projects().filter((p) => str(p.state) !== "archived"));
  const free = (id: string) => now().projects[id]?.mode === "blanket";
  // Those allowed, and any that was while this page is open: one asked again keeps its row, and its way back.
  const seen = createMemo<ReadonlySet<string>>((was) => new Set([...(was ?? []), ...projects().map((p) => str(p.id)).filter(free)]));
  const listed = createMemo(() => projects().filter((p) => seen().has(str(p.id))));
  const others = createMemo(() => projects().filter((p) => !seen().has(str(p.id))));
  const setProject = (id: string, part: Partial<PolicyGrant>) => void write((p) => withProject(p, id, (g) => ({ ...g, ...part })));
  const setAssistant = (part: Partial<PolicyGrant>) => void write((p) => ({ ...p, assistant: { ...p.assistant, ...part } }));
  /** Home's own grant: only a hub that knows it is asked to change it. */
  const home = (): PolicyGrant => now().home ?? ASKS;
  const setHome = (part: Partial<PolicyGrant>) => void write((p) => ({ ...p, home: { ...(p.home ?? ASKS), ...part } }));
  // A policy of this login's own over its source's: let go in one press, asked first when more than the Assistant's goes.
  const [unsetting, setUnsetting] = createSignal(false);
  const overrides = () => !isCard() && !!props.source && own();
  const more = () => now().allow_domains.length > 0 || !!now().anywhere || !now().allow_projects_list || projects().some((p) => free(str(p.id))) || (agentWritesOn() && home().mode === "blanket");
  const use = () => (isCard() ? t("settings.vaultAccess.cardUse") : isLogin() ? t("settings.vaultAccess.loginUse") : t("settings.vaultAccess.codeUse"));
  /** The one project it is kept for: that project's grant is the only one there is to give. */
  const only = () => keptFor(props.entry);
  const nameOf = (id: string) => str(m.projects().find((p) => str(p.id) === id)?.name) || t("settingsInline.places.removedProject");
  /** Some grant here is Always allow: with a Vault password on, it waits. */
  const waits = () => (only() ? free(only()!) : now().assistant.mode === "blanket" || (agentWritesOn() && home().mode === "blanket") || projects().some((p) => free(str(p.id))));
  /**
   * One the owner gave that project, kept from its list: the project's threads are not told of it, nor may use it, until
   * the switch is on (an agent's own is told to its project either way). Once shown it stays while the page is open, so
   * the press that turns it on can be taken back.
   */
  const untold = createMemo<boolean>((was) => was === true || (!!only() && !agentMade(props.entry) && !now().allow_projects_list));
  const Told = () => (
    <SetRow name={t("settings.vaultAccess.availableProjects")} id="vt-pl-n" line={now().allow_projects_list ? t("settings.vaultAccess.askEachTime") : undefined}>
      <SwitchIn id="vt-pl-n" checked={now().allow_projects_list} onChange={(on) => void write((p) => ({ ...p, allow_projects_list: on }))} />
    </SetRow>
  );
  return (
    <LSection
      find="Access" name={t("settingsInline.detailParts.access")}
      class="vt-sec"
      data={{ "data-vault": "access" }}
      note={!isCard() && props.source ? (own() ? t("settings.vaultAccess.loginOnly") : t("settings.vaultAccess.follows", { label: props.source.label })) : ""}
      action={overrides() ? { label: t("settings.vaultAccess.resetSourceDefault"), add: false, onPress: () => (more() ? setUnsetting(true) : void clear()) } : undefined}
    >
      <ul class="us-rows vt-set vt-grants">
        <PausedRow when={waits()} />
        <Show when={only()}>
          {(id) => <Grant id={`vt-p-${id()}`} name={nameOf(id())} use={use()} card={false} grant={now().projects[id()] ?? ASKS} data={{ "data-project": id() }} onChange={(part) => setProject(id(), part)} />}
        </Show>
        <Show when={only() && untold()}>
          <Told />
        </Show>
        <Show when={!only()}>
          <Grant id="vt-as" name={t("settings.vaultList.personalAssistant")} use={use()} card={isCard()} grant={now().assistant} data={{ "data-grant": "assistant" }} onChange={setAssistant} />
          <Show when={agentWritesOn()}>
            <Grant id="vt-hm" name={t("settings.auth.homeThreads")} use={use()} card={isCard()} grant={home()} data={{ "data-grant": "home" }} onChange={setHome} />
          </Show>
          <Show when={isCard()}>
            <SetRow name={t("settings.vaultAccess.approveChatChannels")} id="vt-ch-n">
              <SwitchIn id="vt-ch-n" checked={now().channels_may_approve} onChange={(on) => void write((p) => ({ ...p, channels_may_approve: on }))} />
            </SetRow>
          </Show>
          <Told />
          {/* A project allowed stays allowed with the switch off: its row stands, with its way back. */}
          <For each={listed()} keyed={(p) => str(p.id)}>
            {(p) => {
              const id = () => str(p().id);
              return <Grant id={`vt-p-${id()}`} name={str(p().name)} use={use()} card={isCard()} grant={now().projects[id()] ?? ASKS} data={{ "data-project": id() }} onChange={(part) => setProject(id(), part)} />;
            }}
          </For>
          <Show when={now().allow_projects_list && others().length}>
            <li class="vt-add-li">
              <Menu
                label={t("settings.vaultAccess.alwaysAllowProject")}
                triggerClass="u-btn vt-allow"
                trigger={
                  <>
                    <Ic i="i-plus" class="u-ic" />
                    <span>{t("settings.vaultAccess.alwaysAllowProject")}</span>
                  </>
                }
                items={others().map((p) => ({ value: str(p.id), label: str(p.name) }))}
                onSelect={(id) => setProject(id, { mode: "blanket" })}
              />
            </li>
          </Show>
        </Show>
        <Show when={isLogin() && loginAnywhereOn() && !now().allow_domains.length}>
          <SetRow name={t("settings.vaultAccess.useAnywhere")} id="vt-aw-n" line={t("settings.vaultAccess.useAnywhereLine")}>
            <SwitchIn id="vt-aw-n" checked={!!now().anywhere} onChange={(on) => void write((p) => ({ ...p, anywhere: on }))} />
          </SetRow>
        </Show>
        <Show when={isLogin()}>
          <li>
            <TokenField id="vt-ad" name={t("settings.vaultAccess.fillOnly")} domains placeholder={loginAnywhereOn() && now().anywhere ? t("settings.vaultAccess.anywhere") : t("settings.vaultAccess.anyWebsites")} help={loginAnywhereOn() ? t("settings.vaultAccess.fillOnlyAnywhereHelp") : t("settings.vaultAccess.fillOnlySavedHelp")} value={now().allow_domains} onChange={(change) => write((p) => ({ ...p, allow_domains: change(p.allow_domains) }), true)} />
          </li>
        </Show>
      </ul>
      <p class="u-note fault" role="alert" hidden={!why()}>
        <Ic i="i-fault" class="u-ic" />
        <span>{why()}</span>
      </p>
      <Confirm
        open={unsetting()}
        title={t("settings.vaultAccess.resetSourceDefault2")}
        lead={agentWritesOn() ? t("settings.vaultAccess.alsoClearsHomeAccessProject") : t("settings.vaultAccess.loginsProjectAccessAllowedWebsites")}
        ok={t("settingsInline.settings.reset")}
        onOk={() => (setUnsetting(false), void clear())}
        onCancel={() => setUnsetting(false)}
      />
    </LSection>
  );
}

// ---- A project's own page: the vault's cards, and how this project may use each ----

/**
 * The project's settings page, Cards (VC-3): each vault card listed to projects, or always allowed here though it is not,
 * told by its brand and last four, with whether this project's agents ask each time or are always allowed
 * (`secret.set_policy`, the owner's), and its limit: the very rows its own page has. Drawn only while it has one to show.
 */
export function ProjectCards(props: { project: Row }): JSX.Element {
  const m = useModel();
  if (vaultEntries() === null) void refreshVault();
  const id = () => str(props.project.id);
  const list = () => (vaultEntries() ?? []).filter((e) => e.kind === "card");
  const policyOf = (e: VaultEntry) => policyAhead(e.name, policyStanding(m.workspace(), e.name, null)).policy;
  const free = (e: VaultEntry) => policyOf(e).projects[id()]?.mode === "blanket";
  // Those always allowed here, and any that was while this project's page is open: one asked again keeps its row, and its
  // way back. Another project's page starts from its own.
  const seen = createMemo<{ project: string; names: ReadonlySet<string> }>((was) => {
    const project = id();
    return { project, names: new Set([...(was?.project === project ? was.names : []), ...list().filter(free).map((e) => e.name)]) };
  });
  // A card always allowed here still is with "Available to projects" off: its row stands, with its way back.
  const cards = createMemo(() => list().filter((e) => policyOf(e).allow_projects_list || seen().names.has(e.name)));
  /** One of them is always allowed here: with a Vault password on, it waits. */
  const waits = () => list().some(free);
  return (
    <Show when={cards().length}>
      <section class="pjs2 vt-pj" aria-labelledby="pj-vc" data-vault="project">
        <h2 id="pj-vc">{t("settings.vaultList.cards")}</h2>
        <ul class="us-rows vt-set vt-grants">
          <PausedRow when={waits()} />
          <For each={cards()} keyed={(e) => e.name}>
            {(e) => {
              const { now, write, why } = usePolicy(() => e().name);
              const set = (part: Partial<PolicyGrant>) => {
                const project = id();
                void write((p) => withProject(p, project, (g) => ({ ...g, ...part })));
              };
              return <Grant id={`vt-pj-${e().name}`} name={entryTitle(e())} use={t("settings.vaultAccess.cardUse")} line={<ItemFacts e={e()} />} card grant={now().projects[id()] ?? ASKS} data={{ "data-secret": e().name }} fault={why()} onChange={set} />;
            }}
          </For>
        </ul>
      </section>
    </Show>
  );
}
