// The parts an item's own settings page is built from (an integration, a Git account, a channel), and the row that
// opens one:
//
// - NavRow: a list row that goes to a page. The whole row is one card you tap, its name and state on the left, a
//   short summary and a chevron on the far right. A quick fix the row offers (Sign in, Try now) sits under it, out
//   of the tap target.
// - PageHead: the page's summary, first: its name, its live state, what it is for in a sentence, the few facts that
//   say what it is, and the controls that act on the whole thing (an Enable switch, Test now, a link out to set it up).
// - Section: one titled card of the page (Access, Configuration...). Everything is edited where it is shown; no
//   section swaps the page for a form.
// - AccessSection: who may use it, edited in place, with Save and Reset once something changed.
// - DangerZone: removing it, set apart at the foot of the page.

import { For, Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { reachOf, tidy } from "@pill/sync";
import type { Reach, ReachTarget, Row } from "@pill/sync";
import { Ic, iso } from "../ui";
import { Help, LWords, Why, uid, useAct } from "./Form";
import { findOf } from "./find";
import { ReachPicker, UsedBy } from "./Reach";
import { Confirm } from "./Overlay";
import { plainWords } from "../shell/refusals";
import { phone } from "../kit/frame";
import { Menu } from "../kit/Menu";
import type { MenuLine } from "../kit/Menu";
import "../design/detail-pages.css";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { andNames, manyOf } from "./listWords";
import { factComma } from "./commas";

/** A row that opens an item's own page: one card, its name and state, a summary, and a chevron on the right. */
export function NavRow(props: {
  name: string;
  /** Before the name: the item's mark (a harness's logo). */
  lead?: JSX.Element;
  /** Under the name: its state or what it is, in a few words. */
  meta?: JSX.Element;
  /** On the right, before the chevron: a short summary (its health, a badge). */
  right?: JSX.Element;
  bad?: boolean;
  /** The key its page opens under (`detail.ts`), so Back returns the keyboard to this row. */
  detailKey?: string;
  onOpen: () => void;
  /** A quick fix the row offers, under it (never inside the button). */
  act?: JSX.Element;
  /** What stands under the row (a sign-in waiting on the member). */
  below?: JSX.Element;
}): JSX.Element {
  return (
    <li class="nvl">
      <div class={{ nvc: true, bad: !!props.bad }}>
        <button type="button" class={{ "an c1 ang nvr": true, nvld: !!props.lead }} data-detail-key={props.detailKey} onClick={() => props.onOpen()}>
          <Show when={props.lead}>
            <span class="nvd" aria-hidden="true">
              {props.lead}
            </span>
          </Show>
          <span class="nvn">
            <span class="one">{props.name}</span>
            <Show when={props.meta}>
              <span class="nvm">{props.meta}</span>
            </Show>
          </span>
          <Show when={props.right}>
            <span class="nvs">{props.right}</span>
          </Show>
          <Ic i="i-chev" class="ic s nvv" />
        </button>
        <Show when={props.act}>
          <div class="nva">{props.act}</div>
        </Show>
      </div>
      {props.below}
    </li>
  );
}

/** A state as a small pill: its word, toned when something is wrong. */
export function StatePill(props: { word: string; bad?: boolean; ok?: boolean }): JSX.Element {
  return (
    <span class={{ dps: true, bad: !!props.bad, ok: !!props.ok }} data-health={props.word}>
      <span class="sr">{t("settingsInline.detailParts.state")}{" "}</span>
      {props.word}
    </span>
  );
}

/** A fact as label and value. `wide`: it takes a line of its own (a command); `code`: its value is code, set in mono. */
export type Fact = [string, JSX.Element | string] | [string, JSX.Element | string, { wide?: boolean; code?: boolean }];

/** The page's summary card: name, state, what it is, and the controls that act on the whole of it. */
export function PageHead(props: {
  name: string;
  state?: { word: string; bad?: boolean; ok?: boolean };
  /** What it is for, in a sentence: under the name, the card's full width. */
  summary?: string;
  /** What is wrong, said under the name, with its fix beside it. */
  line?: string;
  fix?: JSX.Element;
  /** Facts as label and value, laid out as a strip that wraps; a wide one on a line of its own. */
  facts?: Fact[];
  /** Controls on the right of the name (an Enable switch, Test now). */
  controls?: JSX.Element;
  /** What a control said back (a refusal), on a line of its own under the name: never inside the controls' row. */
  note?: JSX.Element;
  /** Under the facts: a link out to set it up, and the like. */
  foot?: JSX.Element;
}): JSX.Element {
  const shown = () => (props.facts ?? []).filter(([, v]) => v !== "" && v !== null && v !== undefined);
  const summary = () => props.summary?.trim() ?? "";
  return (
    <div class="sec dph">
      <div class="dpt">
        <h2 class="dpn">{props.name}</h2>
        <Show when={props.state}>{(s) => <StatePill word={s().word} bad={s().bad} ok={s().ok} />}</Show>
        <Show when={props.controls}>
          <div class="dpc">{props.controls}</div>
        </Show>
      </div>
      <Show when={summary()}>
        <p class="dpd">{iso(summary())}</p>
      </Show>
      {props.note}
      <Show when={props.line}>
        <div class="dpl" role="status">
          {/* A line under a state that is not bad (waiting on the member) is said calmly, never in the fault colour. */}
          <p class={{ ms: true, calm: !props.state?.bad }}>{props.line}</p>
          {props.fix}
        </div>
      </Show>
      <Show when={shown().length}>
        <dl class="dpm">
          <For each={shown()}>
            {([k, v, how]) => (
              <div class={{ dfw: !!how?.wide, dfc: !!how?.code }}>
                <dt>{k}</dt>
                <dd>{v}</dd>
              </div>
            )}
          </For>
        </dl>
      </Show>
      <Show when={props.foot}>
        <div class="dpf">{props.foot}</div>
      </Show>
    </div>
  );
}

/** Whether an address is one a member may be sent to: https:// with a host, nothing else (no javascript:, no http:). */
export const safeHref = (href: unknown): string => {
  if (typeof href !== "string" || !href.trim()) return "";
  try {
    const u = new URL(href.trim());
    return u.protocol === "https:" && u.hostname ? u.href : "";
  } catch {
    return "";
  }
};

// The parts of a provider's address in front of its name (app.photon.codes, dashboard.linqapp.com), and the providers
// whose names are not their domains' capitalised.
const SITE_SERVICES = new Set(["app", "dashboard", "portal", "docs", "faq", "api", "beta", "console", "developers", "developer", "my", "web", "m"]);
const SITE_HOSTS: ReadonlyMap<string, string> = new Map([["t.me", "Telegram"]]);
const SITE_STEMS: ReadonlyMap<string, string> = new Map([
  ["linqapp", "Linq"],
  ["whatsapp", "WhatsApp"],
]);
/** A provider's name from its dashboard's address: `https://sendblue.com/...` is "Sendblue", `https://app.photon.codes/...` "Photon". */
export const siteName = (url: string) => {
  let host: string;
  try {
    host = new URL(url).hostname.toLowerCase().replace(/\.$/, "").replace(/^www\./, "");
  } catch {
    return t("settingsInline.detailParts.providers");
  }
  const named = SITE_HOSTS.get(host);
  if (named) return named;
  const labels = host.split(".");
  while (labels.length >= 3 && SITE_SERVICES.has(labels[0]!)) labels.shift();
  const stem = labels[0] ?? "";
  if (!stem) return t("settingsInline.detailParts.providers");
  return SITE_STEMS.get(stem) ?? stem[0]!.toUpperCase() + stem.slice(1);
};

/** A link out of the app (a provider's dashboard), in a new tab. Only an https:// address is a link; any other is nothing. */
export function OutLink(props: { href: string; children: JSX.Element; class?: string }): JSX.Element {
  const href = () => safeHref(props.href);
  return (
    <Show when={href()}>
      <a class={props.class ?? "olk"} href={href()} target="_blank" rel="noopener noreferrer">
        {props.children}
        <Ic i="i-open" class="ic s" />
        <span class="sr">{" "}{t("settingsInline.detailParts.opensNewTab")}</span>
      </a>
    </Show>
  );
}

/** One titled card of an item's page. */
export function Section(props: { title: string; help?: string; class?: string; children: JSX.Element }): JSX.Element {
  const id = uid("dsx");
  return (
    <section class={props.class ? `sec dsx ${props.class}` : "sec dsx"} aria-labelledby={id}>
      <div class="dsh">
        <h3 id={id}>{props.title}</h3>
        <Show when={props.help}>
          <Help id={`${id}-t`} label={props.title}>
            {props.help}
          </Help>
        </Show>
      </div>
      <div class="dsb">{props.children}</div>
    </section>
  );
}

/** The bar under a section's fields once something changed: Reset and Save, and the hub's refusal if it refused. */
export function SaveBar(props: { dirty: boolean; busy: boolean; can?: boolean; why: string; onReset: () => void; onSave: () => void; label: string; extra?: JSX.Element }): JSX.Element {
  return (
    <>
      <Why why={props.why} />
      <Show when={props.dirty}>
        <div class="dsv" role="group" aria-label={t("settingsInline.detailParts.unsavedChanges", { label: props.label })}>
          <span class="q">{t("settingsInline.detailParts.unsavedChanges2")}</span>
          <span class="sp" />
          {props.extra}
          <button type="button" class="btn ton" disabled={props.busy} onClick={() => props.onReset()}>
            {t("settingsInline.settings.reset")}
          </button>
          <button type="submit" class="btn pri" disabled={props.busy || props.can === false} onClick={(e) => (e.preventDefault(), props.onSave())}>
            {t("settingsInline.settings.save")}
          </button>
        </div>
      </Show>
    </>
  );
}

/** Whether a picked reach is one the record takes: a list it names is not empty. */
const complete = (r: Reach) =>
  !(r.projects.kind === "only" && !r.projects.projects.length) &&
  !(r.projects.kind === "compartments" && !r.projects.compartments.length) &&
  !(r.threads.kind === "only" && !r.threads.threads.length);
const same = (a: Reach, b: Reach) => JSON.stringify(tidy(a)) === JSON.stringify(tidy(b));

/**
 * Who may use it, edited right on the page: what it is now in a few words, the picker under it, and Save once it
 * changed. Refused for threads that only stand on it, it offers to unbind them, for that change only.
 */
export function AccessSection(props: { target: ReachTarget; row: Row; name: string }): JSX.Element {
  const [draft, setDraft] = createSignal<Reach | null>(null);
  const value = () => draft() ?? reachOf(props.row);
  const dirty = () => !!draft() && !same(draft()!, reachOf(props.row));
  const { why, busy, act, setWhy, rejected } = useAct(() => t("settingsInline.form.notChanged"), (r) => plainWords(r.replace(/\s*\([a-z]+_[0-9A-Za-z]{10,}\)/g, ""), t("settingsInline.form.notChanged")));
  const [stranded, setStranded] = createSignal(false);
  const edit = (r: Reach) => {
    setDraft(r);
    setStranded(false);
    setWhy("");
  };
  const reset = () => {
    setDraft(null);
    setStranded(false);
    setWhy("");
  };
  const save = async (force: boolean) => {
    const ok = await act("reach.set", { target: props.target, reach: tidy(value()), force });
    if (ok) setDraft(null);
    else setStranded(!force && rejected() === "stranded");
  };
  return (
    <Section title={t("settingsInline.detailParts.access")} help={t("settingsInline.detailParts.whichProjectsPersonalHomeThreads")} class="dsa">
      <p class="dsn">
        <span class="kl">{t("settingsInline.detailParts.used")}</span>
        <UsedBy row={props.row} />
      </p>
      <form
        class="stf dsf"
        aria-label={t("settingsInline.detailParts.whoUses", { name: props.name })}
        onSubmit={(e) => {
          e.preventDefault();
          if (dirty() && complete(value()) && !busy()) void save(false);
        }}
      >
        <div class="stfb">
          <ReachPicker value={value()} onChange={edit} />
        </div>
        <SaveBar
          label={t("settingsInline.detailParts.access")}
          dirty={dirty()}
          busy={busy()}
          can={complete(value())}
          why={why()}
          onReset={reset}
          onSave={() => void save(false)}
          extra={
            <Show when={stranded()}>
              <button type="button" class="btn ton" disabled={busy()} onClick={() => void save(true)}>
                {t("settingsInline.detailParts.unbindThemSave")}
              </button>
            </Show>
          }
        />
      </form>
    </Section>
  );
}

/**
 * Removing it, set apart at the foot of the page: what goes, and the button. Remove asks first (a Confirm naming what
 * goes) unless the page brings its own dialog (`confirm={false}`).
 */
export function DangerZone(props: {
  action: string;
  consequence?: string;
  why?: string;
  busy?: boolean;
  onAct: () => void;
  label?: string;
  /** What is removed, for the dialog's title. */
  name?: string;
  confirm?: boolean;
  confirmTitle?: string;
}): JSX.Element {
  const [asking, setAsking] = createSignal(false);
  const press = () => (props.confirm === false ? props.onAct() : setAsking(true));
  return (
    <section class="sec dsx dz" aria-label={t("settingsInline.detailParts.dangerZone")}>
      <div class="dzr">
        <span class="dzt">
          <b>{props.action}</b>
          <Show when={props.consequence}>
            <span class="q">{props.consequence}</span>
          </Show>
        </span>
        <button type="button" class="btn dng" aria-label={props.label} disabled={props.busy} onClick={press}>
          {t("settingsInline.settings.remove3")}
        </button>
      </div>
      <Why why={props.why ?? ""} />
      <Show when={props.confirm !== false}>
        <Confirm
          open={asking()}
          title={props.confirmTitle ?? (props.name === undefined ? t("settingsInline.detailParts.removeThis") : t("settingsInline.detailParts.remove", { name: props.name }))}
          lead={props.consequence ?? ""}
          ok={t("settingsInline.settings.remove3")}
          strong
          busy={props.busy}
          onOk={() => {
            setAsking(false);
            props.onAct();
          }}
          onCancel={() => setAsking(false)}
        />
      </Show>
    </section>
  );
}

// ------------------------------------------------------------ the ledger (UNIFIED_SPEC 7.12, "A page is a ledger")
//
// One grammar on both frames. A page is one column (`LPage`), which may start with one sentence in the second colour.
// Then sections (`LSection`): a name over a hairline, at most a short note beside it and one action, a button at the
// head's end; on the phone one that adds is the section's last row instead, behind a plus. Under the head stand flat rows
// (`LRows` of `LRow` and the controls of Form.tsx) with hairlines between them: a row's words start on the column's
// start edge, the one thing it ends with ends on the column's end edge, and a row that leads somewhere is one button
// with a chevron. Nothing is boxed. What removes the thing a page is about is its last thing, alone (`LDanger`).
// The classes are the lab's (`lab/public/more/set-1-parts.js`, `us-*`) and their look is `design/settings2.css`.

/** One Settings page's column, with its optional first sentence (64 characters wide at most). `wide`: a list or a
 *  table, on the 1200 measure rather than the 760 one (ruling 25). */
export function LPage(props: { lead?: string; label?: string; wide?: boolean; class?: string; children: JSX.Element }): JSX.Element {
  return (
    <div class={props.class ? `us-col ${props.class}` : "us-col"} data-wide={props.wide ? "" : undefined} aria-label={props.label}>
      <Show when={props.lead}>
        <p class="us-lead">{iso(props.lead)}</p>
      </Show>
      {props.children}
    </div>
  );
}

/** A section's one action: a button at the head's end; on the phone one that adds is the section's last row, behind a plus. */
export interface LAction {
  label: string;
  onPress: () => void;
  disabled?: boolean;
  /** While what it sent is out ("Looking"): said in place of the label, and pressed no more. */
  busy?: string;
  /** The button's own name where its label does not say what it changes ("Change Studio server" for "Edit"). */
  name?: string;
  /** Whether it adds, so the phone draws it as the last row behind a plus. Said, never read off its label. */
  add?: boolean;
  /** The page's main action ("Update"): the head's button takes the primary fill. At most one on a page. */
  primary?: boolean;
}

/** Whether an action adds something, as it says: the phone's last row, led by a plus. Any other stays in the head. */
const showPlus = (a: LAction) => a.add === true;

/** A name in capitals (the desktop's heads) keeps the small s of "VMs": its words are the same. */
const headWords = (name: string): JSX.Element =>
  name.split(/([A-Z]{2,}s\b)/).map((p) =>
    /^[A-Z]{2,}s$/.test(p) ? (
      <>
        {p.slice(0, -1)}
        <span class="us-lc">s</span>
      </>
    ) : (
      p
    ),
  );

/** A section: its name over a hairline, an optional note ("Not synced", a count) and one action, then what it holds. */
export function LSection(props: {
  name: string;
  /** What the search of Settings finds it by, where its name is translated. */
  find?: string;
  id?: string;
  note?: JSX.Element | string;
  action?: LAction;
  class?: string;
  /** Data attributes the section carries (`data-vm`), so a page part is found by what it is about. */
  data?: Record<`data-${string}`, string>;
  children?: JSX.Element;
}): JSX.Element {
  const hid = props.id ?? uid("us-s");
  const act = () => props.action;
  // While what it sent is out the action waits (K21): its busy word, dimmed, the focus kept, a press doing nothing.
  const press = (a: LAction) => !a.busy && !a.disabled && a.onPress();
  return (
    <section {...(props.data ?? {})} class={props.class ? `us-sec ${props.class}` : "us-sec"} aria-labelledby={hid} data-sec-name={findOf(props)} data-find={findOf(props)} data-sec-action={act() ? (showPlus(act()!) ? "add" : "head") : undefined}>
      <div class="us-sec-h">
        <h2 id={hid}>{headWords(props.name)}</h2>
        <Show when={props.note !== undefined && props.note !== ""}>
          <span class="us-sec-note" id={`${hid}-n`}>
            {props.note}
          </span>
        </Show>
        <Show when={act()}>
          {(a) => (
            <button type="button" class={["u-btn us-sec-a", { pri: !!a().primary }]} aria-label={a().name} disabled={a().disabled} aria-disabled={a().busy ? "true" : undefined} aria-busy={a().busy ? "true" : undefined} onClick={() => press(a())}>
              <span class="us-sec-al">{a().busy || a().label}</span>
            </button>
          )}
        </Show>
      </div>
      {props.children}
      <Show when={act()}>
        {(a) => (
          <button type="button" class="us-row us-add" aria-label={a().name} disabled={a().disabled} aria-disabled={a().busy ? "true" : undefined} aria-busy={a().busy ? "true" : undefined} onClick={() => press(a())}>
            <Show when={showPlus(a())}>
              <Ic i="i-plus" class="ic s" />
            </Show>
            <span class="us-row-n">{a().busy || a().label}</span>
          </button>
        )}
      </Show>
    </section>
  );
}

/** The flat rows of a section, a hairline between each. Every row part draws its own `li`. */
export function LRows(props: { label?: string; class?: string; ref?: (el: HTMLUListElement) => void; children: JSX.Element }): JSX.Element {
  return (
    <ul ref={(el) => props.ref?.(el)} class={props.class ? `us-rows ${props.class}` : "us-rows"} aria-label={props.label}>
      {props.children}
    </ul>
  );
}

/**
 * A row: a name, a second line and a value at its end, any of them left out; `end` is the one control it ends with
 * instead. With somewhere to lead (`onOpen`) it is one button that ends in a chevron. A fault is the value's colour,
 * never a fill. `help` puts the help mark at the name's end: the row is then no button of its own but the mark and
 * a press on the rest of the row, so the mark never opens the page.
 */
export function LRow(props: {
  name: JSX.Element | string;
  /** What the search of Settings finds it by, where its name is translated or is no plain words. */
  find?: string;
  line?: JSX.Element | string;
  lineFault?: boolean;
  value?: JSX.Element | string;
  fault?: boolean;
  /** Before the words: a mark, a number. */
  lead?: JSX.Element;
  end?: JSX.Element;
  help?: string;
  onOpen?: () => void;
  /** The button's own name where the words do not say it well. */
  label?: string;
  /** The key its page opens under, so Back returns the keyboard to this row. */
  detailKey?: string;
  class?: string;
  /** Data attributes its `li` carries (`data-vm-id`), so a row is found by what it is about. */
  data?: Record<`data-${string}`, string>;
  /**
   * The row's actions behind a quiet More (…), a sheet from the foot on the phone (#19458), at the row's end after
   * `end` (a screen passes one or the other); it stands in for the chevron of a row that opens its page, which the
   * row's own press (or, with `help`, its chevron button) still does. A screen passes it on the phone.
   */
  more?: LMoreProps;
  /** One press of its own beside that of a row that opens its page, where a More would stand, and in the chevron's place as it is. */
  press?: JSX.Element;
  /** A grip its row is put in order by (`useRowOrder`, whose `cls` makes room for it), before the row's own press and never inside it. */
  grip?: JSX.Element;
}): JSX.Element {
  const value = () => (props.value === undefined || props.value === "" ? null : <span class={props.fault ? "us-row-v fault" : "us-row-v"}>{iso(props.value)}</span>);
  const inner = (withChev: boolean) => (
    <>
      <Show when={props.lead}>
        <span class="us-row-l">{props.lead}</span>
      </Show>
      <LWords name={props.name} line={props.line} lineFault={props.lineFault} help={withChev ? undefined : props.help} />
      <span class="us-row-e">
        {value()}
        {props.end}
        <Show when={withChev && !props.more && !props.press}>
          <Ic i="i-chev" class="ic s" />
        </Show>
        <Show when={!props.onOpen && props.more}>{(mo) => <LMore {...mo()} />}</Show>
      </span>
    </>
  );
  // With a help mark and somewhere to lead, the mark is a control of its own and the rest of the row opens: a press
  // on the row but the mark, or its chevron, which the keyboard reaches by the row's name.
  const both = () => !!props.onOpen && !!props.help;
  // A row that opens its page and has a More: the row's press and the More side by side, never one inside the other.
  const cls = () => [props.class, props.onOpen && !props.help && (props.more || props.press) ? "us-more-r" : ""].filter(Boolean).join(" ") || undefined;
  return (
    <li {...(props.data ?? {})} class={cls()} data-find={findOf(props)}>
      {props.grip}
      <Show
        when={props.onOpen && !props.help}
        fallback={
          <div class={both() ? "us-row us-press" : "us-row"} onClick={(e) => both() && !(e.target as Element).closest(".inf, button, a") && props.onOpen!()}>
            {inner(false)}
            <Show when={both()}>
              <button type="button" class="u-ib us-row-go" data-tip={t("settingsInline.detailParts.open")} aria-label={props.label ?? (typeof props.name === "string" ? props.name : t("settingsInline.detailParts.open"))} data-detail-key={props.detailKey} onClick={() => props.onOpen!()}>
                <Ic i="i-chev" class="ic s" />
              </button>
              <Show when={props.more}>{(mo) => <LMore {...mo()} />}</Show>
            </Show>
          </div>
        }
      >
        <button type="button" class="us-row" aria-label={props.label} data-detail-key={props.detailKey} onClick={() => props.onOpen!()}>
          {inner(true)}
        </button>
        {props.press}
        <Show when={props.more}>{(mo) => <LMore {...mo()} />}</Show>
      </Show>
    </li>
  );
}

/**
 * A row that leads out of the app: one link (https only, in a new tab or the system browser), its name, an optional
 * value, and the open mark at its end where another row's chevron stands.
 */
export function LLink(props: { name: string; find?: string; href: string; value?: string }): JSX.Element {
  const href = () => safeHref(props.href);
  return (
    <Show when={href()}>
      <li data-find={findOf(props)}>
        <a class="us-row" href={href()} target="_blank" rel="noopener noreferrer" aria-label={t("settingsInline.detailParts.opensNewTab2", { v: [props.name, props.value].filter(Boolean).join(factComma()) })}>
          <LWords name={props.name} />
          <span class="us-row-e">
            <Show when={props.value}>
              <span class="us-row-v">{iso(props.value)}</span>
            </Show>
            <Ic i="i-open" class="ic s" />
          </span>
        </a>
      </li>
    </Show>
  );
}

/** A row's More: what it is called for a screen reader ("More for Atlas"), its actions, and what a choice does. */
export interface LMoreProps {
  label: string;
  items: readonly MenuLine[];
  onSelect: (value: string) => void;
  disabled?: boolean;
}

/**
 * A row's quiet More (…): its other actions as the kit's menu, a sheet of rows from the foot on the phone (spec 5.1;
 * #19458's "detail page and a menu"). A 44 square at the row's end; a danger action keeps its fault colour.
 */
export function LMore(props: LMoreProps): JSX.Element {
  // A More whose every action waits is dimmed itself (K21): never a sheet of rows that cannot be pressed.
  const idle = () => props.disabled || props.items.every((i) => i === "-" || !!i.disabled);
  return <Menu label={props.label} triggerClass="u-ib us-more" trigger={<Ic i="i-more" class="u-ic" />} items={props.items} onSelect={props.onSelect} align="end" disabled={idle()} />;
}

/** An empty section: one sentence in the second colour, as high as a row, and the button that fills it under it. */
export function LEmpty(props: { text: string; action?: LAction }): JSX.Element {
  return (
    <>
      <p class="us-none"><bdi>{props.text}</bdi></p>
      <Show when={props.action}>
        {(a) => (
          <div class="us-acts">
            <button type="button" class="u-btn" disabled={a().disabled} onClick={() => a().onPress()}>
              {a().label}
            </button>
          </div>
        )}
      </Show>
    </>
  );
}

/** A line of buttons on the column's start edge (a form's last, the buttons under a section's rows). */
export function LActs(props: { children: JSX.Element }): JSX.Element {
  return <div class="us-acts">{props.children}</div>;
}

/** What removes the thing a page is about: the page's last thing, alone, in the danger style. */
export function LDanger(props: { label: string; onPress: () => void; disabled?: boolean; why?: string }): JSX.Element {
  return (
    <div class="us-acts us-danger">
      <button type="button" class="u-btn danger" disabled={props.disabled} onClick={() => props.onPress()}>
        {props.label}
      </button>
      <Why why={props.why ?? ""} />
    </div>
  );
}

/**
 * The model row: a model chosen in the one model picker (section 5.4), whose harness, model and effort are one choice.
 * The row ends in the picker's chip (`children`); on the phone the row's words go over it and the chip runs the
 * column. While something is in the way of the chosen model's harness the second line says so in the picker's words,
 * in the fault colour unless it passes by itself.
 */
export function LModel(props: { name: string; find?: string; line?: string; lineFault?: boolean; help?: string; children: JSX.Element }): JSX.Element {
  return (
    <li data-find={findOf(props)}>
      <div class="us-row us-model">
        <LWords name={props.name} line={props.line} lineFault={props.lineFault} help={props.help} />
        <span class="us-row-e">{props.children}</span>
      </div>
    </li>
  );
}

/** A table's row: its cells (the first is its name), and what the phone's row says under the name and at its end. */
export interface LTableRow {
  key: string;
  cells: Array<string | number>;
  line?: string;
  value?: string;
  /** A fault marks the row's last cell only. */
  fault?: boolean;
  onOpen?: () => void;
  /** The row's actions behind a More (…), drawn on the phone's rows only; the desktop's table is unchanged. */
  more?: LMoreProps;
}

/**
 * A table: things with the same few facts each. On the desktop a table on the ground, 44px rows under a 32px head, a
 * row's name its one button over the whole row, the other cells words; on the phone the same things as rows.
 */
export function LTable(props: { label: string; class?: string; cols: Array<{ name: string; num?: boolean }>; rows: LTableRow[] }): JSX.Element {
  const goes = () => props.rows.some((r) => r.onOpen);
  return (
    <Show
      when={!phone()}
      fallback={
        <LRows label={props.label}>
          <For each={props.rows} keyed={(r) => r.key}>
            {(r) => <LRow name={String(r().cells[0] ?? "")} line={r().line} value={r().value} fault={r().fault} onOpen={r().onOpen} more={r().more} />}
          </For>
        </LRows>
      }
    >
      <table class={[goes() ? "us-table" : "us-table plain", props.class].filter(Boolean).join(" ")} aria-label={props.label}>
        <thead>
          <tr>
            <For each={props.cols}>
              {(c) => (
                <th scope="col" class={c.num ? "num" : undefined}>
                  {c.name}
                </th>
              )}
            </For>
            <Show when={goes()}>
              <td class="end" />
            </Show>
          </tr>
        </thead>
        <tbody>
          <For each={props.rows} keyed={(r) => r.key}>
            {(r) => (
              <tr>
                <For each={r().cells.map((c, i) => ({ c: String(c ?? ""), i }))}>
                  {(cell) =>
                    cell.i === 0 ? (
                      <th scope="row">
                        <Show when={r().onOpen} fallback={cell.c}>
                          <button type="button" class="us-table-b" title={cell.c} onClick={() => r().onOpen!()}>
                            {cell.c}
                          </button>
                        </Show>
                      </th>
                    ) : (
                      <td class={[props.cols[cell.i]?.num ? "num" : "", r().fault && cell.i === r().cells.length - 1 ? "fault" : ""].filter(Boolean).join(" ") || undefined}>{cell.c}</td>
                    )
                  }
                </For>
                <Show when={goes()}>
                  <td class="end">
                    <Show when={r().onOpen}>
                      <Ic i="i-chev" class="ic s" />
                    </Show>
                  </td>
                </Show>
              </tr>
            )}
          </For>
        </tbody>
      </table>
    </Show>
  );
}

/** A few names as words: "Atlas", "Atlas and Northwind", then "3 projects" (`many`) or "Atlas, Northwind and 2 more". */
export function saidOf(names: string[], many = ""): string {
  if (names.length < 3) return andNames(names);
  return many ? manyOf(names.length, many) : t("settingsInline.detailParts.more", { names: names[0]!, names2: names[1]!, n: names.length - 2 });
}
