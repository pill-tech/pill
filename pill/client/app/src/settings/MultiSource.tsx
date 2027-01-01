// A harness on several sources at once (OpenCode, Pi): its Sources, each on or off, and the models it has on, by the
// source each runs on. `harness.set_sources` takes the whole set, so every switch sends what the rest are too; each
// source keeps its own models whatever is switched (`routing.harness_models`). Drawn only where the hub offers the part
// (`sourcesOn`) and takes several sources (`harnessSourcesTaken`): elsewhere the page stays on one (Harnesses.tsx).

import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Btn } from "../kit/Button";
import { Row as LRow, Sec } from "../kit/Row";
import { plainWords } from "../shell/refusals";
import { str } from "../ui";
import { AccountPanel, RowSwitch, openModels, readAccounts } from "./Auth";
import { Why, uid, useAct } from "./Form";
import { SwitchSays, createModelSwitches } from "./modelSwitches";
import { VirtualRows, createFind } from "./virtualList";
import { hostOf } from "./addProvider";
import { PR_CONNECT, PR_PAGE } from "./PillRouter";
import { EntryMeta } from "./EntryMeta";
import { byName, harnessEntries, kindWord } from "./addModels";
import type { AddEntry } from "./addModels";
import { apiOnly, apiProvidersFor, harnessId, pillRouterMeta, runnable, sameSources, setSourcesArgs, sourceAuths, sourcesCount, sourcesNow, withSource } from "./harnessAuth";
import type { Auth, HarnessSources } from "./harnessAuth";
import { wireName } from "./authModel";
import { providerWords, wayWords } from "../thread/modelHarnesses";
import "../design/add-models.css";
import "../i18n/catalogs/en/fleet";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";

export interface SourcedProps {
  harness: string;
  label: string;
  accounts: Row[];
  /** How it runs by its one auth, where it is on no several sources yet. */
  auth: Auth;
  routing: Row | null;
  pillRouter: Row | null;
}

type Source = Parameters<typeof withSource>[1];
const ONLY = () => t("settings.multiSource.onlySource");

/** "Sources": its own account (never Pi's), pill-router and each API provider that can serve it, any of them on at once. */
export function SourcesSection(props: SourcedProps & { onAdd: () => void; onManage?: (account: string) => void }): JSX.Element {
  const id = uid("mss");
  const { why, busy, act } = useAct(() => t("settingsInline.form.notChanged"), (r) => plainWords(r, ""));
  const held = createMemo(() => sourcesNow(props.harness, props.accounts, props.routing, props.auth), { equals: sameSources });
  // What was sent last, until the hub's rows say anything new: a second switch builds on it, never on rows still behind.
  const [sent, setSent] = createSignal<HarnessSources | null>(null, { ownedWrite: true });
  createEffect(held, () => void setSent(null));
  const now = () => sent() ?? held();
  let sending = false;
  const set = async (source: Source, on: boolean) => {
    const next = withSource(now(), source, on);
    const args = setSourcesArgs(props.harness, next);
    if (sending || !args) return;
    sending = true;
    const was = sent();
    setSent(next);
    try {
      if (await act("harness.set_sources", args)) void readAccounts();
      else setSent(was);
    } finally {
      sending = false;
    }
  };
  // The hub takes no harness off its last source: that switch waits, saying so.
  const last = (on: boolean) => on && sourcesCount(now()) === 1;
  const router = () => (props.pillRouter ? pillRouterMeta(props.pillRouter) : null);
  const providers = () => apiProvidersFor(props.harness, props.accounts);

  const flip = (name: string, on: () => boolean, source: Source, hint: string) => <RowSwitch checked={on()} label={t("settings.multiSource.for", { name, label: props.label })} describedBy={hint} disabled={busy() || last(on())} onCheckedChange={(v) => void set(source, v)} />;
  const line = (o: { name: string; on: () => boolean; says: () => { tier?: string; words: readonly string[]; bad?: boolean }; source: Source; act?: JSX.Element }): JSX.Element => {
    const hint = uid("msh");
    return (
      <LRow
        name={o.name}
        second={
          <span class="ms-says" id={hint}>
            <Show when={o.says().tier}>{(t) => <span class="u-chip">{t()}</span>}</Show>
            <For each={o.says().words}>{(w) => <span class={o.says().bad && o.on() ? "ms-tok fault" : "ms-tok"}>{w}</span>}</For>
            <Show when={last(o.on())}>
              <span class="ms-tok">{ONLY()}</span>
            </Show>
          </span>
        }
        trail={
          <span class="u-set-acts">
            {o.act}
            {flip(o.name, o.on, o.source, hint)}
          </span>
        }
      />
    );
  };
  const acct = uid("msh");
  return (
    <Sec title={t("settings.multiSource.sources")} id={id} class="u-set-sec ms-src">
      <div class="u-set-head-act">
        <Btn icon="i-plus" onClick={props.onAdd}>
          {t("settings.harnesses.addProvider")}
        </Btn>
      </div>
      <ul class="u-list acx-rows" aria-labelledby={id}>
        <Show when={!apiOnly(props.harness)}>
          <li data-source="account">
            <AccountPanel
              harness={props.harness}
              label={props.label}
              accounts={props.accounts}
              onManageAccount={props.onManage}
              source={{ name: t("settingsInline.harnesses.account"), id: acct, on: now().account, notes: last(now().account) ? [ONLY()] : [], end: flip(t("settingsInline.harnesses.account"), () => now().account, "account", acct) }}
            />
          </li>
        </Show>
        <li data-source="pill_router">
          <Show
            when={router()}
            fallback={<LRow name={t("settings.harnessAuth.pillRouter")} second={<span class="ms-says"><span class="ms-tok">{t("settingsInline.harnesses.notConnected")}</span></span>} trail={<Btn onClick={() => openModels(PR_CONNECT, t("settings.harnesses.connectPillRouter"))}>{t("settingsInline.pillRouter.connect")}</Btn>} />}
          >
            {(r) =>
              line({
                name: t("settings.harnessAuth.pillRouter"),
                on: () => now().pill_router,
                says: () => ({ words: [r().words], bad: r().bad || r().words === t("fleet.placesWords.off") }),
                source: "pill_router",
                act: (
                  <Btn kind="quiet" aria-label={t("settings.multiSource.managePillRouter")} onClick={() => openModels(PR_PAGE, t("settings.harnessAuth.pillRouter"))}>
                    {t("settingsInline.multiSource.manage")}
                  </Btn>
                ),
              })
            }
          </Show>
        </li>
        <For each={providers()} keyed={(p) => str(p.name)}>
          {(p) => (
            <li data-source={`api:${str(p().name)}`}>
              {line({
                name: providerWords(p(), props),
                on: () => now().providers.includes(str(p().name)),
                says: () => (p().state === "off" ? { words: [t("settingsInline.advancedWords.off")], bad: true } : { tier: "API", words: [(p().api as Row).preset === "custom" ? hostOf(p().address) : "", wireName((p().api as Row | undefined)?.wire)].filter(Boolean) }),
                source: { provider: str(p().name) },
                act: (
                  <Show when={props.onManage}>
                    <Btn kind="quiet" aria-label={t("settings.multiSource.manage2", { providerWords: providerWords(p(), props) })} onClick={() => props.onManage?.(str(p().name))}>
                      {t("settingsInline.multiSource.manage")}
                    </Btn>
                  </Show>
                ),
              })}
            </li>
          )}
        </For>
      </ul>
      <Why why={why()} />
    </Sec>
  );
}

/** Whether a source of a harness can serve it now: signed in, on, and answering. */
const serving = (auth: Auth, pillRouter: Row | null) => runnable(auth, pillRouter) && (auth.mode !== "pill_router" || !pillRouterMeta(pillRouter).bad);

/** A harness's row in Harnesses: each source it is on, its API providers counted. */
export function SourceWords(props: SourcedProps): JSX.Element {
  const auths = createMemo(() => sourceAuths(props.harness, props.accounts, props.routing, props.auth));
  const words = createMemo(() => {
    const out: Array<{ words: string; bad: boolean }> = [];
    for (const a of auths()) if (a.mode === "account" || a.mode === "pill_router") out.push({ words: wayWords(a, props), bad: !serving(a, props.pillRouter) });
    const apis = auths().filter((a) => a.mode === "api");
    if (apis.length) out.push({ words: apis.length === 1 ? t("settings.multiSource.n1Api") : t("settings.multiSource.apis", { n: apis.length }), bad: apis.some((a) => !serving(a, props.pillRouter)) });
    return out;
  });
  return (
    <span class="ms-says">
      <For each={words()}>{(w) => <span class={w.bad ? "ms-tok fault" : "ms-tok"}>{w.words}</span>}</For>
    </span>
  );
}

/** And at that row's end, where the others say how they stand: the models it has on, over the sources that can serve. */
export function SourceCount(props: SourcedProps & { models: readonly Row[] }): JSX.Element {
  const auths = createMemo(() => sourceAuths(props.harness, props.accounts, props.routing, props.auth).filter((a) => serving(a, props.pillRouter)));
  const on = createMemo(() => harnessEntries({ harness: props.harness, auths: auths(), models: props.models, accounts: props.accounts, pillRouter: props.pillRouter, routing: props.routing }).filter((e) => e.on).length);
  return <span class="u-set-v num">{on() === 1 ? t("settings.pillRouter.n1Model") : t("settings.multiSource.models", { on: on() })}</span>;
}

/**
 * "Models" of a harness on several sources: those it has on, under the source each runs on, each with its switch, and
 * Add models over everything its sources list. One switched off here stays in place, off, until the page is left.
 */
export function SourcedModels(props: SourcedProps & { models: readonly Row[]; /** The workspace row's revision: its routing says what each harness has on. */ rev: number; /** Opens the Add models sheet, which the area draws. */ onPick: () => void }): JSX.Element {
  const id = uid("msm");
  const [touched, setTouched] = createSignal<ReadonlySet<string>>(new Set<string>());
  const auths = createMemo(() => sourceAuths(props.harness, props.accounts, props.routing, props.auth));
  const entries = createMemo(() => harnessEntries({ harness: props.harness, auths: auths(), models: props.models, accounts: props.accounts, pillRouter: props.pillRouter, routing: props.routing }));
  const byKey = createMemo(() => new Map(entries().map((e) => [e.key, e] as const)));
  const switches = createModelSwitches({
    lane: () => `harness:${harnessId(props.harness)}`,
    command: (key, on) => ({ name: "harness.set_model", args: { harness: harnessId(props.harness), source: byKey().get(key)?.source, model: byKey().get(key)?.model, enabled: on } }),
    rev: () => props.rev,
    named: (key) => byKey().get(key)?.label ?? "",
  });
  const kept = createMemo(() => entries().filter((e) => e.on || touched().has(e.key)));
  const { q, type, asked, found: shown } = createFind(kept, (e) => `${e.label} ${e.model}`);
  const groups = createMemo(() => {
    const by = new Map<string, { source: string; from: string; tier: AddEntry["origins"][number] | ""; rows: AddEntry[] }>();
    for (const e of shown()) {
      // An account's or a provider's models are all paid for one way: said once, over them. pill-router's each say theirs.
      if (!by.has(e.source)) by.set(e.source, { source: e.source, from: e.from, tier: e.source === "pill_router" ? "" : (e.origins[0] ?? ""), rows: [] });
      by.get(e.source)!.rows.push(e);
    }
    // By name, never those on first (`harnessEntries`): one switched off would leave from under the hand.
    for (const g of by.values()) g.rows.sort(byName);
    return [...by.values()];
  });
  const set = (e: AddEntry, enabled: boolean) => {
    setTouched((t) => new Set(t).add(e.key));
    switches.press(e.key, enabled);
  };
  return (
    <Show when={auths().length}>
      <Sec title={t("settings.harnesses.models2")} id={id} class="u-set-sec ms-models">
        <div class="u-set-head-act">
          <Btn kind="pri" icon="i-plus" aria-haspopup="dialog" onClick={props.onPick}>
            {t("settings.pillRouter.addModels")}
          </Btn>
        </div>
        <Show when={kept().length > 8}>
          <div class="u-set-bar">
            <label class="u-set-find">
              <span class="sr">{t("settings.harnesses.searchModels")}</span>
              <input class="u-input" type="search" autocorrect="off" spellcheck="false" value={q()} placeholder={t("settings.harnesses.searchModels")} onInput={(e) => type(e.currentTarget.value)} />
            </label>
          </div>
        </Show>
        <Show when={groups().length} fallback={<p class="u-set-none">{asked() ? t("settings.harnesses.noModelCalled", { q: asked() }) : t("settings.harnesses.noModel")}</p>}>
          <For each={groups()} keyed={(g) => g.source}>
            {(g) => (
              <section class="ms-group" aria-label={g().from} data-source={g().source}>
                <h3>
                  {g().from}
                  <Show when={g().tier}>{(k) => <span class="u-chip">{kindWord(k() as Exclude<ReturnType<typeof k>, "">)}</span>}</Show>
                  <span class="ms-tok">{t("settings.multiSource.on", { n: switches.tally(new Map(g().rows.map((e) => [e.key, e.on] as const))) })}</span>
                </h3>
                <ul class="u-list" data-models aria-label={t("settings.multiSource.models2", { from: g().from })}>
                  <VirtualRows each={g().rows} by={(e) => e.key}>
                    {(e) => {
                      const said = uid("mss");
                      return (
                      <li data-model={e().key}>
                        <LRow
                          name={<span title={e().model}>{e().label}</span>}
                          second={
                            <>
                              <EntryMeta e={e()} tier={!g().tier} />
                              <SwitchSays of={switches} model={e().key} id={said} />
                            </>
                          }
                          trail={<RowSwitch checked={switches.on(e().key, e().on)} label={t("settings.multiSource.on2", { label: e().label, from: g().from })} describedBy={switches.why(e().key) ? said : undefined} onCheckedChange={(v) => set(e(), v)} />}
                        />
                      </li>
                      );
                    }}
                  </VirtualRows>
                </ul>
              </section>
            )}
          </For>
        </Show>
      </Sec>
    </Show>
  );
}
