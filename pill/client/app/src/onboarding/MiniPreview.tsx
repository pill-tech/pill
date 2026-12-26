// The guide's right-hand side: Pill itself, small. The app's Compact frame (rail, sidebar, the pane, its composer),
// filled with the tour's sample workspace while the ideas play out, and with the person's own Pill (its real assistant
// name, the harnesses that can run, the device being paired) during setup. Pill Pals stand on the window: the app's
// own figures (`RoleBotAvatar`, `StaticAvatar`). Replica controls that do nothing are hidden from assistive tech; a
// control here that is a button works, on the sample workspace only.

import { For, Match, Show, Switch, createSignal, onCleanup, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { RoleBotAvatar, StaticAvatar } from "../board/RoleBotAvatar";
import { AssistantAvatar } from "../assistant/AssistantAvatar";
import { Pg, harnessName, str } from "../ui";
import { DISCS, FACTS, HOME_THREADS, MODELS, OUTCOMES, PLUGS, ROLES, RUNS_ON, shippedHarness } from "./data";
import type { ASKS } from "./data";
import type { PalClip } from "../board/pillPal/Stage";
import { PAIR_MOVE, asksNow, pendingAsks } from "./state";
import type { PairMove, Tour } from "./state";
import type { OnboardingStep } from "./data";
import { progress } from "./live";
import type { Setup } from "./live";
import { act, clipOf, heard, sending } from "./tour";
import { I, narrow } from "./parts";

const tour = (): Tour => progress().tour;
const FACT_SLOTS = FACTS.map((_, i) => i);
/** The outcomes, numbered by rank (a closed one has none). */
const RANKED = (() => {
  let n = 0;
  return OUTCOMES.map(([lane, items]) => [lane, items.map((t) => [t, lane === "Closed" ? "" : String(++n)] as const)] as const);
})();

// ---------- frame pieces ----------
function Rail(props: { cur: "home" | "project"; act?: boolean }): JSX.Element {
  const it = (id: "home" | "project", icon: string, label: string) =>
    props.act ? (
      <button type="button" class="onb-rl" aria-label={label} aria-current={props.cur === id ? "true" : "false"} onClick={() => act.place(id)}>
        <I i={icon} />
      </button>
    ) : (
      <span class="onb-rl" aria-current={props.cur === id ? "true" : "false"}>
        <I i={icon} />
      </span>
    );
  const deco = (icon: string) => (
    <span class="onb-rl">
      <I i={icon} />
    </span>
  );
  return (
    <div class="onb-rail" aria-hidden={props.act ? undefined : "true"}>
      {it("home", "i-home", "Home")}
      {deco("i-folder")}
      {it("project", "i-harbor", "Harbor")}
      <span class="onb-sp" />
      {deco("i-laptop")}
      {deco("i-bolt")}
      {deco("i-book")}
      {deco("i-chart")}
    </div>
  );
}

function MRow(props: { label: string; n?: number; cur?: boolean; onPress?: () => void }): JSX.Element {
  return (
    <Show
      when={props.onPress}
      fallback={
        <span class="onb-mr" aria-current={props.cur ? "page" : undefined}>
          <span>{props.label}</span>
          <Show when={props.n}>
            <span class="n num">{props.n}</span>
          </Show>
        </span>
      }
    >
      <button type="button" class="onb-mr" aria-current={props.cur ? "page" : undefined} onClick={() => props.onPress?.()}>
        <span>{props.label}</span>
        <Show when={props.n}>
          <span class="n num">{props.n}</span>
        </Show>
      </button>
    </Show>
  );
}

const SbHead = (props: { title: string; more?: boolean }) => (
  <div class="onb-sbh">
    <b>{props.title}</b>
    <Show
      when={props.more}
      fallback={
        <>
          <span class="onb-ib">
            <I i="i-search" />
          </span>
          <span class="onb-ib">
            <I i="i-compose" />
          </span>
        </>
      }
    >
      <span class="onb-ib">
        <I i="i-more" />
      </span>
    </Show>
  </div>
);
const SbSec = (props: { t: string }) => (
  <div class="onb-sbs">
    <span>{props.t}</span>
    <I i="i-plus" s />
  </div>
);
const SbFoot = (props: { who: string }) => (
  <div class="onb-sbf">
    <span class="onb-av">{props.who.slice(0, 1).toUpperCase()}</span>
    <span>{props.who}</span>
    <I i="i-pulse" s />
  </div>
);

function SbProject(props: { cur?: string; act?: boolean }): JSX.Element {
  const press = (id: string) => (props.act ? () => act.b2(id) : undefined);
  return (
    <div class="onb-sb" aria-hidden={props.act ? undefined : "true"}>
      <SbHead title="Harbor" more />
      <MRow label="Inbox" n={pendingAsks(tour()).length} cur={props.cur === "needs"} onPress={press("needs")} />
      <MRow label="Routines" />
      <MRow label="Wiki" />
      <MRow label="Roles" cur={props.cur === "roles"} />
      <SbSec t="Discussions" />
      <For each={Object.entries(DISCS)}>{([id, d]) => <MRow label={d.t} cur={props.cur === id} onPress={press(id)} />}</For>
      <SbFoot who="Sam" />
    </div>
  );
}

function SbHome(props: { sample?: boolean; cur?: string; threads: string[]; who: string }): JSX.Element {
  return (
    <div class="onb-sb" aria-hidden="true">
      <SbHead title="Home" />
      <MRow label="Inbox" n={props.sample ? pendingAsks(tour()).length : undefined} />
      <MRow label="Assistant" cur={props.cur === "assistant"} />
      <MRow label="Routines" />
      <MRow label="Files" />
      <MRow label="Usage" />
      <SbSec t="Threads" />
      <Show when={props.threads.length} fallback={<div class="onb-sbe">No threads yet</div>}>
        <For each={props.threads}>{(t) => <MRow label={t} />}</For>
      </Show>
      <SbFoot who={props.who} />
    </div>
  );
}

const Head = (props: { title: string; tag?: string; back?: JSX.Element }) => (
  <div class="onb-mh">
    {props.back}
    <b>{props.title}</b>
    <Show when={props.tag}>
      <span class="onb-tag">{props.tag}</span>
    </Show>
  </div>
);
const Gh = (props: { t: string }) => <div class="onb-gh">{props.t}</div>;
const Msg = (props: { who?: string; text: string; me?: boolean; pic?: string | null }) =>
  props.me ? (
    <p class="onb-msg me">{props.text}</p>
  ) : (
    <p class="onb-msg">
      {/* The assistant's own picture before its name, where one is set, as its replies in a Home thread wear it. */}
      <b class={props.pic ? "onb-msg-who" : undefined}>
        <Show when={props.pic}>{(at) => <AssistantAvatar size={24} at={at()} />}</Show>
        {props.who}
      </b>
      {props.text}
    </p>
  );

/** The composer: a replica (hidden from assistive tech) unless it has a part that works. */
function Composer(props: { ph: string; tag?: string; chip?: string; chipOff?: boolean; note?: string; at?: boolean; area?: boolean; menu?: JSX.Element }): JSX.Element {
  const live = () => !!props.at || !!props.area;
  return (
    <>
      {props.menu}
      <div class="onb-cp" aria-hidden={live() ? undefined : "true"}>
        <Show
          when={props.area}
          fallback={
            <span class="onb-cpt">
              <Show when={props.tag}>
                <span class="onb-tag">{props.tag}</span>{" "}
              </Show>
              {props.ph}
            </span>
          }
        >
          <textarea class="onb-cpt" aria-label="Draft message" rows={3} value={tour().plugDraft} onInput={(e) => act.draft(e.currentTarget.value)} />
        </Show>
        <div class="onb-cpr">
          <span class="onb-ib" aria-hidden="true">
            <I i="i-plus" />
          </span>
          <Show
            when={props.at}
            fallback={
              <span class="onb-ib" aria-hidden="true">
                <I i="i-at" />
              </span>
            }
          >
            <AtButton />
          </Show>
          <Show when={props.chip}>
            <span class="onb-chip" aria-disabled={props.chipOff ? "true" : undefined}>
              {props.chip}
              <Show when={!props.chipOff}>
                <I i="i-down" s />
              </Show>
            </span>
          </Show>
          <Show when={props.note}>
            <span class="onb-tag">{props.note}</span>
          </Show>
          <span class="onb-sp" />
          <span class="onb-ib" aria-hidden="true">
            <I i="i-mic" />
          </span>
          <Show
            when={props.area}
            fallback={
              <span class="onb-ib onb-snd" aria-disabled="true" aria-hidden="true">
                <I i="i-up" />
              </span>
            }
          >
            <button type="button" class="onb-ib onb-snd" aria-label="Send" aria-disabled={tour().plugDraft.trim() && !sending() ? undefined : "true"} onClick={() => act.plugSend()}>
              <I i="i-up" />
            </button>
          </Show>
        </div>
      </div>
    </>
  );
}

// The @ menu: open while asked for, in the composer of beat 3.
const [atOpen, setAtOpen] = createSignal(false, { ownedWrite: true });
/** The miniature's own moment-to-moment state, put back: the tour started over. */
export function resetMini(): void {
  setAtOpen(false);
}
function AtButton(): JSX.Element {
  return (
    <button type="button" class="onb-ib" aria-label="Pick who answers" aria-expanded={atOpen() ? "true" : "false"} onClick={() => setAtOpen(!atOpen())}>
      <I i="i-at" />
    </button>
  );
}
function AtMenu(props: { options: ReadonlyArray<readonly [string, string]> }): JSX.Element {
  return (
    <Show when={atOpen()}>
      <div
        class="onb-menu"
        role="group"
        aria-label="Who answers"
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.stopPropagation();
            setAtOpen(false);
          }
        }}
      >
        <For each={props.options}>
          {(o) => (
            <button
              type="button"
              onClick={() => {
                act.mention(o[0]);
                setAtOpen(false);
              }}
            >
              {o[0]}
              <Show when={o[1]}>
                <small>{o[1]}</small>
              </Show>
            </button>
          )}
        </For>
      </div>
    </Show>
  );
}

/**
 * A pane of the miniature. A thread (`log`) reads as one: its newest message at the foot, kept there as messages come
 * and as it is resized, unless the person scrolled up to read; a reply that lands is brought into view.
 */
function Main(props: { head: JSX.Element; children: JSX.Element; composer?: JSX.Element; log?: boolean; quiet?: boolean }): JSX.Element {
  let body: HTMLDivElement | undefined;
  onSettled(() => {
    if (!props.log || !body) return;
    const el = body;
    let pinned = true;
    const toFoot = () => (el.scrollTop = el.scrollHeight);
    toFoot();
    const onScroll = () => (pinned = el.scrollHeight - el.scrollTop - el.clientHeight < 24);
    el.addEventListener("scroll", onScroll, { passive: true });
    const keep = () => pinned && toFoot();
    const ro = typeof ResizeObserver === "function" ? new ResizeObserver(keep) : null;
    ro?.observe(el);
    // A message appended: kept at the foot, or (scrolled up) the new one brought into view when it is a reply.
    const mo = new MutationObserver((changes) => {
      if (pinned) return toFoot();
      const added = changes.flatMap((c) => [...c.addedNodes]).filter((n): n is HTMLElement => n instanceof HTMLElement && n.classList.contains("onb-msg") && !n.classList.contains("me"));
      // Brought into view in the thread alone: `scrollIntoView` would scroll the guide around it as well.
      const last = added[added.length - 1];
      if (!last) return;
      const m = last.getBoundingClientRect();
      const b = el.getBoundingClientRect();
      if (m.bottom > b.bottom) el.scrollTop += Math.min(m.bottom - b.bottom, m.top - b.top);
      else if (m.top < b.top) el.scrollTop -= b.top - m.top;
    });
    mo.observe(el, { childList: true, subtree: true });
    onCleanup(() => {
      el.removeEventListener("scroll", onScroll);
      ro?.disconnect();
      mo.disconnect();
    });
  });
  return (
    <div class="onb-mm">
      {props.head}
      <div class="onb-mb" ref={(el: HTMLDivElement) => (body = el)} role={props.log && !props.quiet ? "log" : undefined} aria-label={props.log && !props.quiet ? "Thread" : undefined}>
        {props.children}
      </div>
      {props.composer}
    </div>
  );
}

function Dock(props: { cur: string; act?: boolean }): JSX.Element {
  const it = (id: string, icon: string, label: string) =>
    props.act && (id === "home" || id === "needs") ? (
      <button type="button" aria-current={props.cur === id ? "true" : "false"} onClick={() => act.b2(id === "home" ? "list" : "needs")}>
        <I i={icon} />
        {label}
      </button>
    ) : (
      <span aria-current={props.cur === id ? "true" : "false"}>
        <I i={icon} />
        {label}
      </span>
    );
  return (
    <div class="onb-dock" aria-hidden={props.act ? undefined : "true"}>
      {it("home", "i-home", "Home")}
      {it("needs", "i-help", "Inbox")}
      {it("search", "i-search", "Search")}
      {it("more", "i-more", "More")}
    </div>
  );
}

// ---------- the sample workspace, one view per idea ----------

function VMemory(): JSX.Element {
  const who = () => [
    { role: "hive", name: "Hive", n: tour().facts.length, harness: tour().runsOn.hive },
    { role: "workhorse", name: "Workhorse", n: heard().w, harness: tour().runsOn.workhorse },
    { role: "assistant", name: "Pill-E", n: heard().a, harness: null },
  ];
  return (
    <Main head={<Head title="Memory" />}>
      <Gh t="What Pill knows" />
      <Show when={tour().facts.length} fallback={<div class="onb-empty">Nothing here yet. Tell an agent something.</div>}>
        <For each={tour().facts}>
          {(i) => (
            <div class="onb-fact">
              <I i="i-memory" s />
              <span>{FACTS[i]}</span>
            </div>
          )}
        </For>
      </Show>
      <Gh t="Who knows" />
      <For each={who()}>
        {(w) => (
          <div class="onb-who">
            <StaticAvatar role={w.role} harness={w.harness} size={32} label={w.name} />
            <span>{w.name}</span>
            <span class="trk" aria-hidden="true">
              <For each={FACT_SLOTS}>{(i) => <i class={i < w.n ? "k" : undefined} />}</For>
            </span>
            <small class="num">{w.n === 0 ? "Knows nothing yet" : w.n === 1 ? "Knows 1 thing" : `Knows ${w.n} things`}</small>
          </div>
        )}
      </For>
    </Main>
  );
}

function AskCard(props: { a: (typeof ASKS)[number] }): JSX.Element {
  const res = () => tour().asks[props.a.id];
  return (
    <Show
      when={!res()}
      fallback={
        <div class="onb-ask done">
          <div>
            <b>
              {res() === "approved" ? "Approved" : "Denied"}: {props.a.t}
            </b>
          </div>
        </div>
      }
    >
      <div class="onb-ask">
        <div>
          <b>{props.a.t}</b>
          <small>
            {props.a.by}. {props.a.why}.
          </small>
        </div>
        <div class="ar">
          <button type="button" class="onb-btn sm q" aria-label={`Deny: ${props.a.t}`} onClick={() => act.ask(props.a.id, "denied")}>
            Deny
          </button>
          <button type="button" class="onb-btn sm" aria-label={`Approve: ${props.a.t}`} onClick={() => act.ask(props.a.id, "approved")}>
            Approve
          </button>
        </div>
      </div>
    </Show>
  );
}

function VNeeds(): JSX.Element {
  const view = () => (!narrow() && tour().b2 === "list" ? "needs" : tour().b2);
  const open = () => asksNow(tour()).filter((a) => !tour().asks[a.id]);
  const closed = () => asksNow(tour()).filter((a) => tour().asks[a.id]);
  const disc = () => DISCS[view()];
  return (
    <Switch
      fallback={
        <Main head={<Head title="Inbox" tag={open().length ? `${open().length} waiting` : undefined} />}>
          <Show when={open().length} fallback={<div class="onb-empty"><b>Nothing needs you</b>Agents carry on by themselves.</div>}>
            <For each={open()}>{(a) => <AskCard a={a} />}</For>
          </Show>
          <Show when={closed().length}>
            <Gh t="Answered" />
            <For each={closed()}>{(a) => <AskCard a={a} />}</For>
          </Show>
        </Main>
      }
    >
      <Match when={view() === "list"}>
        <Main head={<Head title="Harbor" />}>
          <Gh t="Discussions" />
          <For each={Object.entries(DISCS)}>{([id, d]) => <MRow label={d.t} onPress={() => act.b2(id)} />}</For>
        </Main>
      </Match>
      <Match when={disc()}>
        <Main
          log
          head={
            <Head
              title={disc()!.t}
              back={
                narrow() ? (
                  <button type="button" class="onb-ib" aria-label="Back to discussions" onClick={() => act.b2("list")}>
                    <I i="i-back" />
                  </button>
                ) : undefined
              }
            />
          }
          composer={<Composer ph="Message Hive" chip="Any place" />}
        >
          <For each={disc()!.say}>{(m) => <Msg who={m[0]} text={m[1]} />}</For>
          <Show
            when={tour().steered[view()]}
            fallback={
              <div class="onb-chips" style={{ "margin-top": "16px" }}>
                <button type="button" class="onb-btn sm" onClick={() => act.steer(view())}>
                  <I i="i-steer" s />
                  {disc()!.steer}
                </button>
              </div>
            }
          >
            <Msg text={disc()!.steer} me />
            <Msg who={disc()!.back[0]} text={disc()!.back[1]} />
          </Show>
        </Main>
      </Match>
    </Switch>
  );
}

function VHome(): JSX.Element {
  const who = () => (tour().place === "home" ? tour().mention : "");
  const model = () => (who() ? who().slice(1) : "Claude");
  return (
    <Main
      head={<Head title="Home" tag="New thread" />}
      composer={<Composer ph={`Message ${model()}`} tag={who()} chip={model()} at menu={<AtMenu options={HOME_AT} />} />}
    >
      <Gh t="Threads" />
      <For each={HOME_THREADS}>
        {(t) => (
          <div class="onb-li">
            <b>{t[0]}</b>
            <small>{t[1]}</small>
          </div>
        )}
      </For>
    </Main>
  );
}

function VProject(props: { at?: boolean }): JSX.Element {
  const who = () => (tour().place === "project" ? tour().mention : "");
  return (
    <Main
      head={<Head title="Harbor" tag="New discussion" />}
      composer={<Composer ph="Message Hive" tag={who()} chip="Any place" at={props.at} menu={props.at ? <AtMenu options={PROJECT_AT} /> : undefined} />}
    >
      <For each={RANKED}>
        {([lane, items]) => (
          <>
            <Gh t={lane} />
            <For each={items}>
              {([t, rank]) => (
                <div class="onb-li">
                  <span class="rk num">{rank}</span>
                  <b>{t}</b>
                </div>
              )}
            </For>
          </>
        )}
      </For>
    </Main>
  );
}
const PROJECT_AT = ["hive", "workhorse", "reviewer"].map((r) => [`@${r}`, ""] as const);
const HOME_AT = MODELS.map(([m, via]) => [`@${m}`, via] as const);

const runsLabel = (id: string) => RUNS_ON.find((r) => r[0] === id)?.[1] ?? harnessName(id);

/**
 * A role added: its Add turns into its harness, so the keyboard goes on to the next role still to add, or once none is
 * left, to the step's own Next.
 */
function addRole(id: string): void {
  act.role(id);
  requestAnimationFrame(() => {
    const next = [...document.querySelectorAll<HTMLButtonElement>(".onb .onb-rr button.onb-chip")].find((b) => b.getAttribute("aria-label") !== `Add ${ROLES.find((r) => r.id === id)?.name}`);
    (next ?? (document.querySelector(".onb .onb-acts .onb-btn.pri") as HTMLElement | null))?.focus();
  });
}

function VRoles(): JSX.Element {
  const one = (r: (typeof ROLES)[number]) => {
    const added = () => !!r.core || tour().roles.includes(r.id);
    const on = () => (r.core ? tour().runsOn[r.id as "hive" | "workhorse"] : r.on!);
    return (
      <div class="onb-rr" data-role={r.id} data-on={on()}>
        <StaticAvatar role={r.id} hue={r.hue ?? null} harness={on()} size={40} label={r.name} />
        <div>
          <b>{r.name}</b>
          <small>{r.does}</small>
        </div>
        <Show
          when={added()}
          fallback={
            <button type="button" class="onb-chip" aria-label={`Add ${r.name}`} onClick={() => addRole(r.id)}>
              <I i="i-plus" s />
              Add
            </button>
          }
        >
          <span class="onb-tag">
            <Pg harness={on()} />
            {runsLabel(on())}
          </span>
        </Show>
      </div>
    );
  };
  return (
    <Main head={<Head title="Roles" />}>
      <For each={ROLES.filter((r) => r.core)}>{one}</For>
      <Gh t="Add when you need them" />
      <For each={ROLES.filter((r) => !r.core)}>{one}</For>
    </Main>
  );
}

function VPlug(): JSX.Element {
  const drafting = () => !!tour().plug && !sending();
  return (
    <Main
      log
      head={<Head title="Harbor" tag="New discussion" />}
      composer={drafting() ? <Composer ph="" area note="Not sent" chip="Any place" /> : <Composer ph="Message Hive" chip="Any place" />}
    >
      <Gh t="Connected" />
      <Show when={tour().plugged.length} fallback={<div class="onb-empty">Nothing connected yet</div>}>
        <For each={tour().plugged}>
          {(id) => (
            <div class="onb-li">
              <I i={PLUGS[id]!.icon} s />
              <b>{PLUGS[id]!.label}</b>
              <small>{PLUGS[id]!.row}</small>
            </div>
          )}
        </For>
      </Show>
      <For each={tour().plugLog}>{(m) => <Msg who={m[0]} text={m[1]} me={m[0] === "me"} />}</For>
      <Show when={sending()}>
        <p class="onb-msg">
          <b>Hive</b>
          <span class="onb-wait">Working on it</span>
        </p>
      </Show>
    </Main>
  );
}

// ---------- the person's own Pill, filling in as they set it up ----------

function firstModel(s: Setup): string {
  const h = s.ready()[0];
  return h ? (shippedHarness(str(h.name))?.model ?? harnessName(str(h.name))) : "";
}

/** `quiet`: a second copy on screen (the phone beside the desk's own), kept a thread but not a second log to read out. */
function VYours(props: { s: Setup; quiet?: boolean }): JSX.Element {
  const name = () => props.s.name();
  const model = () => firstModel(props.s);
  return (
    <Main log quiet={props.quiet} head={<Head title={name()} tag="New thread" />} composer={<Composer ph={`Message ${name()}`} chip={model() || "No model yet"} chipOff={!model()} />}>
      <Msg who={name()} pic={props.s.picture()} text={`Hi, I'm ${name()}. Ask me anything, or tell me what to remember.`} />
    </Main>
  );
}

function VModels(props: { s: Setup }): JSX.Element {
  const rows = () => {
    const seen = new Set<string>();
    const out: Array<{ id: string; model: string; how: string; ready: boolean }> = [];
    for (const r of [...props.s.added()]) {
      const sh = shippedHarness(str(r.name));
      const id = sh?.id ?? str(r.name);
      if (seen.has(id)) continue;
      seen.add(id);
      const ready = props.s.isReady(id);
      out.push({ id, model: sh?.model ?? harnessName(id), how: ready ? `In ${sh?.label ?? harnessName(id)}` : `Set up ${sh?.label ?? harnessName(id)} to use it`, ready });
    }
    for (const i of props.s.installed()) {
      const sh = shippedHarness(i.harness);
      const id = sh?.id ?? i.harness;
      if (seen.has(id)) continue;
      seen.add(id);
      out.push({ id, model: sh?.model ?? harnessName(id), how: `Add ${sh?.label ?? harnessName(id)} to use it`, ready: false });
    }
    return out;
  };
  const model = () => firstModel(props.s);
  return (
    <Main head={<Head title="New thread" />} composer={<Composer ph={model() ? `Message ${model()}` : "Add a harness to start a thread"} chip={model() || "No model yet"} chipOff={!model()} />}>
      <Gh t="Models you can use" />
      <Show when={rows().length} fallback={<div class="onb-empty">No harness yet</div>}>
        <For each={rows()}>
          {(r) => (
            <div class="onb-li" data-model={r.id}>
              <b>{r.model}</b>
              <small>{r.how}</small>
              <Show when={r.ready}>
                <I i="i-check" s />
              </Show>
            </div>
          )}
        </For>
      </Show>
    </Main>
  );
}

/** The device being paired, as the workspace says: waiting to be let in, paired, or showing where to scan. */
function PhoneFrame(props: { s: Setup; canPair: boolean; move: PairMove }): JSX.Element {
  const s = props.s;
  const last = (): Row | undefined => s.others()[s.others().length - 1];
  return (
    <div class="onb-phone" role="group" aria-label="The device being paired">
      <Switch
        fallback={
          <div class="onb-pstate">
            <div class="onb-finder" aria-hidden="true">
              <i />
              <i />
              <i />
              <i />
            </div>
            <b>{props.canPair ? "Scan to pair" : "Your phone"}</b>
            <p>{props.canPair ? "Point the camera at the code." : `${PAIR_MOVE[props.move]} to add it.`}</p>
          </div>
        }
      >
        <Match when={s.waiting().length}>
          <div class="onb-pstate">
            <I i="i-phone" />
            <b>Pairing</b>
            <p>Approve {str(s.waiting()[0]?.name) || "it"} on this computer.</p>
          </div>
        </Match>
        <Match when={last()}>
          <div class="onb-mini ph">
            <VYours s={s} quiet />
            <Dock cur="home" />
          </div>
        </Match>
      </Switch>
    </div>
  );
}

// ---------- the desk ----------

function Desk(props: { tour: boolean; beat: number; s: Setup }): JSX.Element {
  const size = () => (narrow() ? 84 : 96);
  const tourClip = (key: string): PalClip => (sending() ? (key === "hive" ? "thinking" : "tool") : props.beat === 2 && key === "hive" && pendingAsks(tour()).length ? "approval" : "idle");
  const setupClip = (): PalClip => (props.s.waiting().length ? "approval" : props.s.signInHarnesses().length ? "thinking" : "idle");
  return (
    <div class="onb-desk">
      <Show
        when={props.tour}
        fallback={
          // The assistant's pal on the preview's floor, as ever; a picture, where one is set, is worn inside the
          // preview instead (beside its greeting), never perched outside the window.
          <Show when={!props.s.picture()}>
            <RoleBotAvatar role="assistant" harness={str(props.s.ready()[0]?.name) || null} size={size()} live edge clip={clipOf("assistant", setupClip())} label={props.s.name()} />
          </Show>
        }
      >
        <RoleBotAvatar role="hive" harness={tour().runsOn.hive} size={size()} live edge interactive clip={clipOf("hive", tourClip("hive"))} label="Hive" />
        <RoleBotAvatar role="workhorse" harness={tour().runsOn.workhorse} size={size()} live edge interactive clip={clipOf("workhorse", tourClip("workhorse"))} label="Workhorse" />
        <For each={ROLES.filter((r) => tour().roles.includes(r.id))}>
          {(r) => <RoleBotAvatar role={r.id} hue={r.hue ?? null} harness={r.on ?? null} size={size()} live edge spawn label={r.name} />}
        </For>
      </Show>
    </div>
  );
}

// ---------- the side ----------

export function Side(props: { step: OnboardingStep; beat: number; s: Setup; canPair: boolean; move: PairMove }): JSX.Element {
  const isTour = () => props.step === "welcome" || props.step === "how";
  const devices = () => props.step === "devices" || (props.step === "agent" && (props.s.waiting().length > 0 || props.s.conn().relayReady) && props.s.others().length === 0);
  const view = (): JSX.Element => {
    if (isTour()) {
      if (props.step === "how" && props.beat === 1) return <VMemory />;
      if (props.step === "how" && props.beat === 2) return <VNeeds />;
      if (props.step === "how" && props.beat === 3) return tour().place === "project" ? <VProject at /> : <VHome />;
      if (props.step === "how" && props.beat === 4) return <VRoles />;
      if (props.step === "how" && props.beat === 5) return <VPlug />;
      return <VProject />;
    }
    if (props.step === "harnesses") return <VModels s={props.s} />;
    return <VYours s={props.s} />;
  };
  const railCur = () => (isTour() && props.beat === 3 && tour().place === "project") || (isTour() && props.beat !== 1 && props.beat !== 3) ? "project" : "home";
  const sb = (): JSX.Element => {
    if (!isTour()) return <SbHome cur="assistant" threads={[]} who="You" />;
    if (props.beat === 1) return <SbHome sample threads={HOME_THREADS.map((t) => t[0])} who="Sam" />;
    if (props.beat === 2) return <SbProject cur={tour().b2 === "list" ? "" : tour().b2} act />;
    if (props.beat === 3 && tour().place === "home") return <SbHome sample threads={HOME_THREADS.map((t) => t[0])} who="Sam" />;
    if (props.beat === 4) return <SbProject cur="roles" />;
    return <SbProject />;
  };
  const dockCur = () => (isTour() && props.beat === 2 && tour().b2 === "needs" ? "needs" : "home");
  return (
    <aside class="onb-side" aria-label={isTour() ? "A sample workspace" : "Your Pill"}>
      <Desk tour={isTour()} beat={props.beat} s={props.s} />
      <Show
        when={devices() && narrow()}
        fallback={
          <div class="onb-wrap">
            <Show
              when={narrow()}
              fallback={
                <div class="onb-mini" data-view={isTour() ? `how-${props.beat}` : props.step}>
                  <Rail cur={railCur()} act={isTour() && props.beat === 3} />
                  {sb()}
                  {view()}
                </div>
              }
            >
              <div class="onb-mini ph" data-view={isTour() ? `how-${props.beat}` : props.step}>
                {view()}
                <Dock cur={dockCur()} act={isTour() && props.beat === 2} />
              </div>
            </Show>
            <Show when={devices()}>
              <PhoneFrame s={props.s} canPair={props.canPair} move={props.move} />
            </Show>
          </div>
        }
      >
        <div class="onb-wrap onb-solo">
          <PhoneFrame s={props.s} canPair={props.canPair} move={props.move} />
        </div>
      </Show>
      <div class="onb-foot">
        <span>{isTour() ? "A sample workspace" : "Your Pill"}</span>
        <span class="onb-sp" />
        <Show when={isTour()}>
          <span>Nothing here is sent anywhere.</span>
        </Show>
      </div>
    </aside>
  );
}

