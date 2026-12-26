// Who may use a vault card, login or an agent's one-time code without asking (VC-3; VS-3R; AVW-2): the Personal
// Assistant, Home's other threads, then the projects, each Ask each time or Always allow (`secret.set_policy`, the
// owner's alone; the hub refuses anyone else and says so).
//
// Ask each time is what every project starts on, so only those allowed more are listed, each with its way back; the
// rest are one press away in a menu. A card's grant may carry a cap; a login may be kept to some websites. A synced
// login with no policy of its own follows its source (`default_policy`), says so, and goes back to it in one press.

import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { capGrant, cardMetaOf, entryTitle, loginPolicyFor, majorText, ownerProject, policyCleared, policyKept } from "@pill/sync";
// Read as this module loads (`ACCESS`), and a project's page loads it: from its own module, as the secret form's names.
import { ACCESS_WORDS } from "@pill/sync/vault";
import type { PolicyGrant, PolicyMode, Row, VaultEntry, VaultPolicy, VaultSource } from "@pill/sync";
import { useModel } from "../model";
import { Ic, str } from "../ui";
import { Select } from "../Select";
import { Confirm } from "../kit/Sheet";
import { IconBtn } from "../kit/Button";
import { Menu } from "../kit/Menu";
import { toast } from "../kit/Toast";
import { Seg } from "../kit/Field";
import { LSection } from "./DetailParts";
import { SwitchIn } from "./Form";
import type { Wrote } from "./Form";
import { Paused } from "./VaultLockParts";
import { CardChip, agentMade, agentWritesOn, refreshVault, vaultEntries, vaultSourcesOf } from "./vaultParts";
import { SetRow, TokenField } from "./vaultForm";
import { vaultLockOn } from "./vaultLock";
import { editPolicy, policyAhead, revOf } from "./vaultWrites";
import type { PolicyEdit, PolicyStand, RowAt } from "./vaultWrites";

/** The currencies a cap is set in. */
const CURRENCIES = ["USD", "EUR", "GBP", "AED", "CHF", "CAD", "AUD", "SGD", "JPY"].map((c) => ({ value: c, name: c }));
/** The two grants, in the words every place that offers them uses. */
export const ACCESS: ReadonlyArray<{ value: PolicyMode; name: string }> = [
  { value: "ask_each_time", name: ACCESS_WORDS.ask_each_time },
  { value: "blanket", name: ACCESS_WORDS.blanket },
];
const ASKS: PolicyGrant = { mode: "ask_each_time", max_amount_minor: null, currency: null, note: "" };

/**
 * The workspace row's policy for one secret, with the changes to it on their way (`vaultWrites.ts`). A synced login with
 * none kept yet reads its source's default for the Assistant (`sourceId`), so the first one written keeps that grant.
 */
export function usePolicy(secret: () => string, sourceId?: () => string | null) {
  const m = useModel();
  /** The policy of `name` as the copy has it: read from the model, as a change may go out once this page is left. */
  const standing = (name: string, source: string | null): RowAt<PolicyStand> => {
    const ws = m.workspace();
    const sourceDefault = source ? (vaultSourcesOf(ws).find((s) => s.id === source)?.default_policy ?? null) : null;
    return { row: { policy: loginPolicyFor(ws?.vault_policies, name, sourceDefault), own: policyKept(ws?.vault_policies, name), base: loginPolicyFor([], name, sourceDefault) }, rev: revOf(ws) };
  };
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
      toast({ text: `Access to ${e ? entryTitle(e) : name} not changed`, tone: "fault" });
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
    },
  );
  const commit = (currency = picked()) => {
    const next = capGrant(props.grant, major(), currency);
    if (next === "bad") return void setWhy("Not an amount");
    setWhy("");
    if (next) props.onChange({ max_amount_minor: next.max_amount_minor, currency: next.currency });
  };
  return (
    <span class="vt-cap-in" data-state={why() ? "error" : undefined}>
      <input
        id={`${props.id}-cap`}
        ref={(el) => (field = el)}
        class="u-input num vt-amt"
        inputmode="decimal"
        placeholder="No limit"
        aria-label={`${props.name}, limit per use`}
        value={major()}
        aria-invalid={why() ? "true" : undefined}
        aria-describedby={why() ? `${props.id}-cap-h` : undefined}
        onInput={(e) => (setMajor(e.currentTarget.value), setWhy(""))}
        onBlur={() => commit()}
        onKeyDown={(e) => e.key === "Enter" && (e.preventDefault(), commit())}
      />
      {/* A new currency keeps the amount as it reads (5,000 stays 5,000), scaled by the new one's exponent. */}
      <Select
        class="vt-cur"
        aria-label={`${props.name}, currency`}
        value={picked()}
        options={CURRENCIES}
        onChange={(c) => {
          setPicked(c);
          commit(c);
        }}
      />
      <Show when={why()}>
        <span class="vt-cap-h" id={`${props.id}-cap-h`} role="alert">
          {why()}
        </span>
      </Show>
    </span>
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
  const allowed = createMemo(() => projects().filter((p) => now().projects[str(p.id)]?.mode === "blanket"));
  const others = createMemo(() => projects().filter((p) => now().projects[str(p.id)]?.mode !== "blanket"));
  const setProject = (id: string, change: (g: PolicyGrant) => PolicyGrant) => void write((p) => withProject(p, id, change));
  // A policy of this login's own over its source's: let go in one press, asked first when more than the Assistant's goes.
  const [unsetting, setUnsetting] = createSignal(false);
  const overrides = () => !isCard() && !!props.source && own();
  const more = () => now().allow_domains.length > 0 || !now().allow_projects_list || allowed().length > 0 || (agentWritesOn() && home().mode === "blanket");
  const use = () => (isCard() ? "card use" : isLogin() ? "login use" : "code use");
  /** Home's own grant: only a hub that knows it is asked to change it. */
  const home = (): PolicyGrant => now().home ?? ASKS;
  const setHome = (part: Partial<PolicyGrant>) => void write((p) => ({ ...p, home: { ...(p.home ?? ASKS), ...part } }));
  /** The Assistant's Always allow does nothing now: a Vault password is on. */
  const paused = () => now().assistant.mode === "blanket" && vaultLockOn();
  /**
   * The one project a login or code is kept for (a sealed project's): no other work reaches it, whatever its policy says,
   * so that project's grant is the only one there is to give.
   */
  const only = () => (isCard() || !agentWritesOn() ? null : ownerProject(props.entry.owner));
  const onlyName = () => str(m.projects().find((p) => str(p.id) === only())?.name) || "Removed project";
  const onlyGrant = () => now().projects[only() ?? ""] ?? ASKS;
  const onlyPaused = () => onlyGrant().mode === "blanket" && vaultLockOn();
  /**
   * One the owner gave that project, kept from its list: the project's threads are not told of it, nor may use it, until
   * the switch is on (an agent's own is told to its project either way). Once shown it stays while the page is open, so
   * the press that turns it on can be taken back.
   */
  const untold = createMemo<boolean>((was) => was === true || (!!only() && !agentMade(props.entry) && !now().allow_projects_list));
  const Told = () => (
    <SetRow name="Available to projects" id="vt-pl-n" line={now().allow_projects_list ? "Ask each time" : undefined}>
      <SwitchIn id="vt-pl-n" checked={now().allow_projects_list} onChange={(on) => void write((p) => ({ ...p, allow_projects_list: on }))} />
    </SetRow>
  );
  const homePaused = () => agentWritesOn() && home().mode === "blanket" && vaultLockOn();
  return (
    <LSection
      name="Access"
      class="vt-sec"
      data={{ "data-vault": "access" }}
      note={!isCard() && props.source ? (own() ? "This login only" : `Follows ${props.source.label}`) : ""}
      action={overrides() ? { label: "Reset to source default", add: false, onPress: () => (more() ? setUnsetting(true) : void clear()) } : undefined}
    >
      <ul class="us-rows vt-set">
        <Show when={only()}>
          <SetRow name={onlyName()} line={onlyPaused() ? <Paused /> : undefined} data={{ "data-project": only()!, ...(onlyPaused() ? { "data-paused": "" } : {}) }}>
            <Seg label={`${onlyName()}, ${use()}${onlyPaused() ? ", paused" : ""}`} class="vt-seg" value={onlyGrant().mode} options={ACCESS} onChange={(v) => setProject(only()!, (g) => ({ ...g, mode: v }))} />
          </SetRow>
          <Show when={untold()}>
            <Told />
          </Show>
        </Show>
        <Show when={!only()}>
          <SetRow name="Personal Assistant" line={paused() ? <Paused /> : undefined} data={{ "data-grant": "assistant", ...(paused() ? { "data-paused": "" } : {}) }}>
            <Seg label={`Personal Assistant, ${use()}${paused() ? ", paused" : ""}`} class="vt-seg" value={now().assistant.mode} options={ACCESS} onChange={(v) => void write((p) => ({ ...p, assistant: { ...p.assistant, mode: v } }))} />
          </SetRow>
          <Show when={isCard() && now().assistant.mode === "blanket"}>
            <SetRow name="Limit per use" sub>
              <Cap id="vt-as" name="Personal Assistant" grant={now().assistant} onChange={(cap) => void write((p) => ({ ...p, assistant: { ...p.assistant, ...cap } }))} />
            </SetRow>
          </Show>
          <Show when={agentWritesOn()}>
            <SetRow name="Home threads" line={homePaused() ? <Paused brief={paused()} /> : undefined} data={{ "data-grant": "home", ...(homePaused() ? { "data-paused": "" } : {}) }}>
              <Seg label={`Home threads, ${use()}${homePaused() ? ", paused" : ""}`} class="vt-seg" value={home().mode} options={ACCESS} onChange={(v) => setHome({ mode: v })} />
            </SetRow>
            <Show when={isCard() && home().mode === "blanket"}>
              <SetRow name="Limit per use" sub>
                <Cap id="vt-hm" name="Home threads" grant={home()} onChange={setHome} />
              </SetRow>
            </Show>
          </Show>
          <Show when={isCard()}>
            <SetRow name="Approve from chat channels" id="vt-ch-n">
              <SwitchIn id="vt-ch-n" checked={now().channels_may_approve} onChange={(on) => void write((p) => ({ ...p, channels_may_approve: on }))} />
            </SetRow>
          </Show>
          <Told />
          {/* A project allowed stays allowed with the switch off: its row stands, with its way back. */}
          <For each={allowed()} keyed={(p) => str(p.id)}>
            {(p, i) => {
              const id = () => str(p().id);
              return (
                <SetRow name={str(p().name)} sub line={vaultLockOn() ? <Paused brief={paused() || homePaused() || i() > 0} /> : undefined} data={{ "data-project": id() }}>
                  <Show when={isCard()} fallback={<span class="vt-val">{ACCESS_WORDS.blanket}</span>}>
                    <Cap id={`vt-p-${id()}`} name={str(p().name)} grant={now().projects[id()] ?? ASKS} onChange={(cap) => setProject(id(), (g) => ({ ...g, ...cap }))} />
                  </Show>
                  <IconBtn icon="i-x" class="vt-x" label={`${str(p().name)}: ask each time again`} onClick={() => setProject(id(), (g) => ({ ...g, mode: "ask_each_time" }))} />
                </SetRow>
              );
            }}
          </For>
          <Show when={now().allow_projects_list && others().length}>
            <li class="vt-add-li">
              <Menu
                label="Always allow a project"
                triggerClass="u-btn vt-allow"
                trigger={
                  <>
                    <Ic i="i-plus" class="u-ic" />
                    <span>Always allow a project</span>
                  </>
                }
                items={others().map((p) => ({ value: str(p.id), label: str(p.name) }))}
                onSelect={(id) => setProject(id, (g) => ({ ...g, mode: "blanket" }))}
              />
            </li>
          </Show>
        </Show>
        <Show when={isLogin()}>
          <li>
            <TokenField id="vt-ad" name="Fill only on" domains placeholder="Any of its websites" value={now().allow_domains} onChange={(change) => write((p) => ({ ...p, allow_domains: change(p.allow_domains) }), true)} />
          </li>
        </Show>
      </ul>
      <p class="u-note fault" role="alert" hidden={!why()}>
        <Ic i="i-fault" class="u-ic" />
        <span>{why()}</span>
      </p>
      <Confirm
        open={unsetting()}
        title="Reset to source default?"
        lead={agentWritesOn() ? "Also clears Home access, project access and allowed websites." : "This login's project access and allowed websites go too."}
        ok="Reset"
        onOk={() => (setUnsetting(false), void clear())}
        onCancel={() => setUnsetting(false)}
      />
    </LSection>
  );
}

// ---- A project's own page: the vault's cards, and how this project may use each ----

/**
 * The project's settings page, Cards (VC-3): each vault card listed to projects, by brand and last four, with whether
 * this project's agents ask each time or are always allowed (`secret.set_policy`, the owner's), and its cap. Drawn
 * only when the vault holds a card.
 */
export function ProjectCards(props: { project: Row }): JSX.Element {
  if (vaultEntries() === null) void refreshVault();
  const id = () => str(props.project.id);
  const list = () => (vaultEntries() ?? []).filter((e) => e.kind === "card");
  return (
    <Show when={list().length}>
      <section class="pjs2 vt-pj" aria-labelledby="pj-vc" data-vault="project">
        <h2 id="pj-vc">Cards</h2>
        <ul class="us-rows vt-set">
          <For each={list()}>
            {(e) => {
              const { now, write, why } = usePolicy(() => e.name);
              const grant = () => now().projects[id()] ?? ASKS;
              const paused = () => grant().mode === "blanket" && vaultLockOn();
              const set = (part: Partial<PolicyGrant>) => {
                const project = id();
                void write((p) => withProject(p, project, (g) => ({ ...g, ...part })));
              };
              return (
                <Show when={now().allow_projects_list}>
                  <SetRow name={e.label || e.name} line={
                      <>
                        <CardChip meta={cardMetaOf(e.meta)} name={e.name} />
                        <Show when={paused()}>
                          <Paused />
                        </Show>
                      </>
                    } data={{ "data-secret": e.name, ...(paused() ? { "data-paused": "" } : {}) }} fault={why()}>
                    <Seg label={`${e.label || e.name}, card use${paused() ? ", paused" : ""}`} class="vt-seg" value={grant().mode} options={ACCESS} onChange={(v) => set({ mode: v })} />
                  </SetRow>
                  <Show when={grant().mode === "blanket"}>
                    <SetRow name="Limit per use" sub>
                      <Cap id={`vt-pj-${e.name}`} name={e.label || e.name} grant={grant()} onChange={set} />
                    </SetRow>
                  </Show>
                </Show>
              );
            }}
          </For>
        </ul>
      </section>
    </Show>
  );
}
