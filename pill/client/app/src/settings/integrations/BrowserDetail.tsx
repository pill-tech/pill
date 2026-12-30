// Settings → Integrations: Your Browser's page, Dia among its browsers (wiki
// `architecture/integrations/your-browser-and-dia-unification` 3.3).
//
// Two backends underneath, one page above them: the Chromium browsers paired with BrowserSkill (`your-browser`) and Dia
// (`dia`, a local permission on a Mac). Each keeps its own connection, profiles, access, health and tools; the page
// reads both. Health is their worst state, and its fix opens the backend that needs it (Pair again, Allow again);
// Profiles lists every browser in one list; Access is one row per place, its sheet writing to each; Runs on and What
// runs name what each runs; Disconnect takes off every browser connected, named in its confirm.
//
// Before either is connected it is Your Browser's offer, with Dia's tool under What runs too.

import { For, Show, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Confirm, Spin, dismissToast, isToastOpen, toast } from "../../kit";
import { useRows } from "../../sync";
import { LDanger, LEmpty, LPage, LRow, LRows, LSection } from "../DetailParts";
import type { GoTo } from "../areaPage";
import { plainWords } from "../../shell/refusals";
import { asSentence } from "./sentence";
import { browserIdOf, browserOnline, connectionOf, disconnectAll, integrationRows, lastTested, leftSays, noteTested, pairPoll, pairStep, profilesOf, testProfiles, useCatalog, useMachines } from "./api";
import { OTHER_BROWSERS, STATUS_WORD, accessAcross, accessKeyAcross, accessLevelSays, backendName, checkedAt, checkedSays, combinedHealth, entryOf, health, healthAcross, namedApart, osWord, policyFor, profileMachine, profilesNow, said, shownProfileName, shownProfiles, unifiedChildrenOf, statusShort, withReason } from "./catalog";
import type { ConnectionRow, Entry, Health, ProfileRow } from "./types";
import { openSetup } from "./launch";
import { REFUSED_MS, lateAnswer, refusedId, refusedToast, whySays } from "./lateAnswer";
import type { Refused } from "./lateAnswer";
import { AccessRows } from "./AccessRows";
import { AccessSheet, placesUsing, usePlaces } from "./AccessSheet";
import type { PlaceRef } from "./AccessSheet";
import { Head, Offer, PAIR_LOOK_MS, RunsOn, StopsRows, WhatRuns, endsOf, healthDetailLine, healthFix, hostsIn, lastErrorOf, listedIn, listedName, profileState, stopsWith, wakesOf, wokenNames } from "./Detail";
import { ErrorDetailsRow, FactRows } from "./parts";
import "../../i18n/catalogs/en/settingsInline";
import { noteAfter } from "../../i18n/join";
import { joined } from "../../i18n/spacing";
import { t } from "../../i18n/t";
import { nameComma } from "../commas";
import { andNames } from "../listWords";

/** One backend connected under the page: its entry, connection, profiles and state. */
export interface Side {
  e: Entry;
  k: ConnectionRow;
  ps: ProfileRow[];
  /** `ps` as a sentence names them (`namedApart`): two of one name by their machines. */
  named: ProfileRow[];
  h: Health;
}

// ------------------------------------------------------------------ words (pure: the unit tests read them)

/**
 * A backend's profiles as the page lists them: each with its own name ("Dia" for Dia's first, once "Default"), and a
 * Dia connected before profiles were kept, with no row, as one "Dia" row of its own (on the connection's machine).
 */
export function sideRows(sides: readonly Pick<Side, "e" | "k" | "ps">[]): Array<{ key: string; integration: string; name: string; node: string; p?: ProfileRow; slug?: string }> {
  return sides.flatMap((s) =>
    s.ps.length
      ? s.ps.map((p) => ({ key: p.id, integration: s.e.id, name: shownProfileName(s.e.id, p), node: profileMachine(s.k, p), p, slug: p.slug || p.id }))
      : s.e.auth === "extension_pair"
        ? []
        : [{ key: `${s.e.id}:none`, integration: s.e.id, name: backendName(s.e), node: s.k.default_node_id ?? "" }],
  );
}

/** The browsers of `sides`, each name once: Dia on two Macs is "Dia" (their machines are said beside it). */
export const browserNames = (sides: readonly Pick<Side, "e" | "k" | "ps">[]): string[] => [...new Set(sideRows(sides).map((r) => r.name))];

/** The browsers connected, as Disconnect's confirm names them, each once: "Chrome and Dia", "Chrome, Brave and Dia". */
export function browsersSay(sides: readonly Pick<Side, "e" | "k" | "ps">[]): string {
  const names = browserNames(sides);
  return andNames(names);
}

/** A backend's state, worst first as `combinedHealth` reads it: a fault, not usable yet, Disconnected otherwise, Connected. */
const severity = (h: Health): number => (!h.word ? 4 : h.fault ? 0 : h.notYet ? 1 : h.word === STATUS_WORD.disconnected ? 2 : 3);

/**
 * Health's action: the fix of the backend whose state the page says (`combinedHealth`, the worst), else of the next
 * worst that has one, opening that backend's sheet; else none. Never the healthy one's while the other is broken
 * (Review 1 P2-3).
 */
export function sidesFix(sides: readonly Side[]): { label: string; integration: string; profile?: string } | null {
  const worst = combinedHealth(sides.map((s) => s.h));
  const order = sides.map((s, i) => ({ s, i })).sort((a, b) => Number(b.s.h === worst) - Number(a.s.h === worst) || severity(a.s.h) - severity(b.s.h) || a.i - b.i);
  for (const { s } of order) {
    const f = healthFix(s.e, s.h, s.ps);
    if (f) return { label: f.label, integration: s.e.id, profile: f.profile?.id };
  }
  return null;
}

/**
 * Whether Health's fix is to pair a first browser: the very sheet "Add browser" opens. Then it is the page's one way to
 * it, and Profiles offers no second.
 */
export function pairsFirst(sides: readonly Side[]): boolean {
  const f = sidesFix(sides);
  return !!f && !f.profile && sides.some((s) => s.e.id === f.integration && s.e.auth === "extension_pair" && !s.ps.length);
}

/** What disconnecting one backend left behind: its browsers' names, and `leftSays`'s sentence ("" where nothing was). */
export interface Gone {
  /** "" for Your Browser with none paired yet: there is no browser to say is gone. */
  names: string;
  /** Whether `names` is one browser's: its sentence says "its". */
  one: boolean;
  left: string;
  /** Its integration, by id. */
  of?: string;
  /** Connected again since: what it left behind still stands, but it is not said to be disconnected. */
  again?: boolean;
}

/**
 * What was left on machines once several backends were disconnected in turn, each said once. Beside another browser's
 * (`named`), "its sign-in" says whose: "Dia's sign-in is still on Mac Studio, which is not connected."
 */
export const leftAcross = (gone: readonly Gone[], named = gone.length > 1): string =>
  [...new Set(gone.map((g) => (g.one && named ? whoseLeft(g) : g.left)))].join("");

/** One browser's sentence of what was left, "its sign-in" said by its name: "Dia's sign-in is still on Mac Studio, …". */
function whoseLeft(g: Gone): string {
  const its = t("settingsInline.browserDetail.itsSign");
  const at = g.left.toLowerCase().indexOf(its.toLowerCase());
  return at < 0 ? g.left : joined(joined(g.left.slice(0, at), t("settingsInline.browserDetail.sSign", { names: g.names })), g.left.slice(at + its.length));
}

/**
 * Disconnect before it is pressed: what goes, where, and what stops with it. `names`: the browsers, else Your Browser
 * itself. `host`: "" where it is on no machine. `extension`: a browser is paired, so one has the extension.
 */
export const disconnectSays = (names: string, host: string, extension: boolean): string =>
  t(extension ? "settingsInline.browserDetail.disconnectsStopsAnyWorkAgents.yes" : "settingsInline.browserDetail.disconnectsStopsAnyWorkAgents.no", { names, v: host ? t("settingsInline.browserDetail.on", { host }) : "" });

/** Disconnect stopped part way: how things stand (`lead`), why (`why`), and the press that finishes it (`ok`). */
export interface Stopped {
  lead: string;
  why: string;
  ok: string;
}

/** Who is gone, by name, and who is not (`names`): "Chrome is disconnected. Dia is still connected." */
function standSays(gone: readonly Gone[], names: string): string {
  // Two or more take the plural, where the language has one.
  const many = (n: string) => n.includes(" and ");
  const done = andNames(gone.flatMap((g) => (g.again ? [] : g.names || [])));
  const still = t(many(names) ? "settingsInline.browserDetail.stillConnected.many" : "settingsInline.browserDetail.stillConnected.one", { names });
  return done ? t(many(done) ? "settingsInline.browserDetail.disconnectedThen.many" : "settingsInline.browserDetail.disconnectedThen.one", { names: done, still }) : still;
}

/**
 * Where Disconnect stopped with some already disconnected: those by name, `names` still connected, and any sign-in left
 * behind; then why alone. `reason`: plain words, or "" where the hub gave none.
 */
export function stoppedSays(gone: readonly Gone[], names: string, reason: string): Stopped {
  return {
    lead: `${standSays(gone, names)}${leftAcross(gone, true)}`,
    why: reason ? asSentence(reason) : t("settingsInline.browserDetail.didNotDisconnect", { names }),
    ok: t("settingsInline.browserDetail.disconnect", { names }),
  };
}

/**
 * A refusal that came once the confirm was closed (Cancel, or the page left, while it ran), as a toast: how things
 * stand, then any sign-in left behind and why. `name`: Your Browser, where nothing had gone yet.
 */
export function refusedSays(name: string, gone: readonly Gone[], names: string, reason: string): Refused {
  return refusedToast(gone.some((g) => !g.again) ? standSays(gone, names) : t("settingsInline.browserDetail.didNotDisconnect2", { name }), leftAcross(gone, true), reason);
}

/**
 * Every browser disconnected, as its one toast: that, and under it any sign-in left behind, whose it is, by this
 * Disconnect or by one that stopped part way before it. It stays up as long as a refusal then: nothing else says it.
 */
export function doneSays(name: string, gone: readonly Gone[]): Refused & { duration?: number; data?: Record<string, string> } {
  const text = t("settingsInline.detail.disconnected.yes", { name });
  const left = leftAcross(gone, true).trim();
  return left ? { text, subtitle: left, heard: noteAfter(text, left), duration: REFUSED_MS, data: { full: "1" } } : { text, heard: text };
}

/** The toast a refused Disconnect goes up under. */
const REFUSED = "your-browser-refused";
/**
 * What had gone as that toast went up, kept past the page, which is made again each time it is come to: read only while
 * the toast is up, by the Disconnect that takes its place, there or on a browser's own page (`takeRefused`).
 */
let kept: readonly Gone[] = [];

/**
 * That toast taken down, as one of the browsers it called still connected has gone by its own page (Profile.tsx), and what
 * it alone still said: each sign-in left behind, for the toast that takes its place (`doneSays`).
 */
export function takeRefused(): Gone[] {
  const was = isToastOpen(REFUSED) ? kept.filter((g) => g.left) : [];
  dismissToast(REFUSED);
  kept = [];
  return was;
}

// ------------------------------------------------------------------ the page

export function BrowserDetail(props: { entry: Entry; go: GoTo }): JSX.Element {
  const catalog = useCatalog();
  const rows = integrationRows();
  const machines = useMachines();
  const kids = createMemo(() => unifiedChildrenOf(props.entry.id).flatMap((id) => entryOf(catalog(), id) ?? []));
  const sides = createMemo((): Side[] =>
    [props.entry, ...kids()].flatMap((e) => {
      const k = connectionOf(rows.connections(), e.id);
      if (!k) return [];
      const ps = shownProfiles(e.id, profilesNow(e, k, profilesOf(rows.profiles(), e.id), machines()));
      const named = namedApart(ps, (p) => listedName(machines, profileMachine(k, p)));
      return [{ e, k, ps, named, h: health(e, k, named, machines(), Date.now(), (p) => browserOnline(e.id, p), false, machines.loaded()) }];
    }),
  );
  /** What the offer names beside Your Browser's own tool: a child some machine here can run (Dia's, only with a Mac). */
  const runnable = () => kids().filter((e) => !e.os?.length || machines().some((m) => e.os!.includes(osWord(m.os))));
  return (
    <Show when={sides().length > 0} fallback={rows.loaded() ? <Offer entry={props.entry} go={props.go} also={runnable()} /> : null}>
      <Both entry={props.entry} kids={kids()} sides={sides()} go={props.go} />
    </Show>
  );
}

function Both(props: { entry: Entry; kids: readonly Entry[]; sides: readonly Side[]; go: GoTo }): JSX.Element {
  const rows = integrationRows();
  const machines = useMachines();
  const places = usePlaces();
  const routines = useRows("routine", () => ({ kind: "routine", order: [{ field: "name" }] }));
  const e = () => props.entry;
  const h = createMemo(() => healthAcross(props.sides));
  const all = createMemo(() => props.sides.flatMap((s) => s.ps));
  const pair = () => props.sides.find((s) => s.e.auth === "extension_pair");

  // ---------------------------------------------------------------- health
  const [testing, setTesting] = createSignal(false);
  // Each paired browser's machine asked which browsers answer, as the page opens and every 10 seconds.
  const look = () => {
    const s = pair();
    for (const p of s?.ps ?? []) void pairPoll(s!.e.id, p.id);
  };
  look();
  const looking = setInterval(look, PAIR_LOOK_MS);
  onCleanup(() => clearInterval(looking));
  /** Every browser tested in turn: a paired one opens and closes a window, Dia checks its permission. */
  const test = async () => {
    if (testing()) return;
    setTesting(true);
    const mute: ProfileRow[] = [];
    let why = "";
    const tried: ProfileRow[] = [];
    for (const s of props.sides) {
      const ps = s.ps.filter((p) => p.auth_state !== "expired");
      tried.push(...ps);
      if (s.e.auth === "extension_pair") {
        for (const p of ps) {
          const id = browserIdOf(p);
          const a = await pairStep(s.e.id, "test", { profile: p.id, ...(id ? { browser_id: id } : {}) });
          if (!a.ok) {
            mute.push(p);
            why ||= a.reason || " ";
          }
        }
        noteTested(s.e.id, ps.filter((p) => mute.includes(p)).map(browserIdOf), Date.now(), ps.map(browserIdOf).filter(Boolean));
      } else {
        const failed = await testProfiles(s.e, s.k, ps);
        for (const f of failed) {
          mute.push(f.profile);
          why ||= f.reason || " ";
        }
      }
    }
    setTesting(false);
    const names = new Map(props.sides.flatMap((s) => s.named.map((p) => [p.id, p.name] as const)));
    const name = (p: ProfileRow) => names.get(p.id) ?? shownProfileName(p.integration_id, p);
    if (mute.length > 1 || (mute.length === 1 && tried.length > 1)) toast({ text: t("settingsInline.detail.didNotAnswer", { said: said(mute.map(name), "browsers") }), tone: "fault" });
    else if (mute.length) toast({ text: plainWords(why.trim(), t("settingsInline.auth.notTested")) || t("settingsInline.auth.notTested"), tone: "fault" });
    else if (tried.length) toast(t("settingsInline.detail.answered", { said: said(tried.map(name), "browsers") }));
  };
  /** No browser is known of before the profiles have come: until then none is said to be missing. */
  const reading = () => !all().length && !rows.profilesLoaded();
  const firstPair = () => pairsFirst(props.sides);
  const action = () => {
    if (testing() || reading()) return undefined;
    const f = sidesFix(props.sides);
    if (f) return { label: firstPair() ? t("settingsInline.browserDetail.pairBrowser") : f.label, onPress: () => openSetup({ integration: f.integration, ...(f.profile ? { again: f.profile } : {}) }) };
    if (all().length) return { label: t("settingsInline.auth.testConnection"), onPress: () => void test() };
    return undefined;
  };
  const checked = () => checkedSays(Math.max(0, ...props.sides.map((s) => lastTested(s.e.id, Math.max(s.k.last_tested_at ?? 0, ...s.ps.map(checkedAt))))));

  /** The access given to threads for once, on any of the browsers: one row, whichever backend it is on. */
  const ends = () => endsOf(e(), undefined, all(), rows.grants().flatMap((g) => (props.sides.some((s) => s.e.id === g.integration_id) ? [{ ...g, integration_id: e().id }] : [])));

  // ---------------------------------------------------------------- profiles
  const listed = createMemo(() => sideRows(props.sides));
  const can = () => machines().some((m) => m.connected && m.screen);

  // ---------------------------------------------------------------- access
  const [place, setPlace] = createSignal<PlaceRef | null>(null);
  const [placeOpen, setPlaceOpen] = createSignal(false);
  let placeRow: (() => HTMLElement | null) | undefined;
  /** A place's access to each backend, read together: its words, and which places have the same. */
  const accessIn = (pl: PlaceRef) => props.sides.map((s) => ({ e: s.e, policy: policyFor(rows.policies(), pl.place, s.e.id), profiles: s.ps, on: (p: ProfileRow) => listedName(machines, profileMachine(s.k, p)) }));
  const first = () => props.sides[0]!;

  // ---------------------------------------------------------------- runs on
  const hosts = () => [...new Set(listed().map((r) => r.node).filter(Boolean))];

  // ---------------------------------------------------------------- disconnect
  const [asking, setAsking] = createSignal(false);
  const [why, setWhy] = createSignal("");
  /** It stopped part way: who is gone and who is not, and the press that finishes it. */
  const [stopped, setStopped] = createSignal<Stopped | null>(null);
  /** What went before it stopped, kept while the confirm is open: a second refusal, or the end, says it too. */
  let gone: Gone[] = [];
  const late = lateAnswer({ id: () => REFUSED, open: asking });
  const [busy, setBusy] = createSignal(false);
  /** The browsers' machines; with none paired and no Dia, the connection's own. */
  const host = () => {
    const at = props.sides.find((s) => s.k.default_node_id)?.k.default_node_id;
    return hostsIn(machines, hosts()) || (at ? listedIn(machines, at) : "");
  };
  const wakes = () => props.sides.flatMap((s) => wokenNames(wakesOf(routines(), s.e, places())));
  const groups = () => stopsWith([...new Set(props.sides.flatMap((s) => placesUsing(places(), rows.policies(), s.e.id, s.ps).map((pl) => pl.name)))], wakes());
  const leave = async () => {
    // Never over a list still on its way: a browser not known of yet would keep its pairing, and Dia its sign-in.
    if (!rows.profilesLoaded()) return;
    setBusy(true);
    const stayed = late.pressed();
    const over = props.sides;
    // Left behind by one that stopped part way before the page was left, where its toast still says so.
    const earlier = (isToastOpen(REFUSED) ? kept : []).map((g) => ({ ...g, again: g.again || over.some((s) => s.e.id === g.of) }));
    for (const s of over) {
      const names = browsersSay([s]);
      const one = s.ps.length === 1;
      const at = one ? listedIn(machines, profileMachine(s.k, s.ps[0]!)) : host();
      // Each browser's pairing revoked and each profile's secrets forgotten on its machine, then its connection.
      const a = await disconnectAll(s.e.id, s.k.id, s.ps, { pair: s.e.auth === "extension_pair", node: s.k.default_node_id });
      if (!a.ok) {
        stayed();
        setBusy(false);
        const reason = plainWords(a.reason, "");
        const all = [...earlier, ...gone];
        // The toast that goes up takes the earlier one's place, so it says both; and so does the confirm, opened again.
        if (late.refused(over.map((x) => x.k.id), refusedSays(e().name, all, names, reason))) {
          kept = all;
          gone = [...all];
        }
        const part = gone.some((g) => !g.again) ? stoppedSays(gone, names, reason) : null;
        setStopped(part);
        setWhy(part?.why ?? whySays(a.reason, t("settingsInline.agentManagedSandboxes.notDisconnected")));
        return;
      }
      gone.push({ names, one, left: leftSays(a, at, one), of: s.e.id });
      // Its browsers went with it, and so what a Revoke or a Remove of theirs was refused.
      for (const p of s.ps) dismissToast(refusedId(p.id));
    }
    const still = stayed();
    setBusy(false);
    setAsking(false);
    // None is still connected, so an earlier refusal's toast goes; what it said was left behind is said here instead.
    late.done();
    toast(doneSays(e().name, [...earlier, ...gone]));
    kept = [];
    if (still) props.go("integrations");
  };

  return (
    <LPage>
      <Head entry={e()} go={props.go} />
      <LSection find="Health" name={t("settingsInline.detail.health")} id="int-health" action={action()}>
        <LRows label={t("settingsInline.detail.health")}>
          <LRow
            find="Status" name={t("settingsInline.updates.status")}
            line={testing() || reading() ? undefined : healthDetailLine(h(), all().length)}
            value={testing() ? <Spin label={t("settingsInline.deviceConnections.testing")} /> : reading() ? undefined : h().word}
            fault={!testing() && !reading() && h().fault}
          />
          <FactRows facts={reading() ? [] : (h().facts ?? [])} />
          <LRow find="Last checked" name={t("settingsInline.detail.lastChecked")} value={testing() || reading() ? undefined : checked()} />
          <Show when={!testing() && lastErrorOf(all(), healthDetailLine(h(), all().length))}>
            {(x) => (
              <>
                <LRow name={x().name} line={x().text} class="um-int-err" />
                <ErrorDetailsRow details={x().details} />
              </>
            )}
          </Show>
          <FactRows facts={ends()} />
          <Show when={accessLevelSays(e(), all())}>{(l) => <LRow find="Access level" name={t("settingsInline.detail.accessLevel")} value={l()} />}</Show>
        </LRows>
      </LSection>
      <LSection find="Profiles" name={t("settingsInline.detail.profiles")} id="int-profiles" action={can() && !reading() && !firstPair() ? { label: t("settingsInline.browserDetail.addBrowser"), add: true, onPress: () => openSetup({ integration: e().id }) } : undefined}>
        <Show when={!reading() && listed().length} fallback={reading() ? null : <LEmpty text={t("settingsInline.accessSheet.nonePairedYet")} />}>
          <LRows label={t("settingsInline.detail.profiles")}>
            <For each={listed()} keyed={(r) => r.key}>
              {(r) => {
                const side = () => props.sides.find((s) => s.e.id === r().integration);
                const s = () => {
                  const x = side();
                  const p = r().p;
                  return x && p ? profileState(x.e, x.k, p, machines(), browserOnline(x.e.id, p)) : { word: x?.h.word ?? "", fault: !!x?.h.fault, detail: x ? statusShort(x.h) : "" };
                };
                const slug = () => r().slug;
                return (
                  <LRow
                    name={r().name}
                    line={withReason(listedName(machines, r().node), s().detail) || undefined}
                    value={s().word || undefined}
                    fault={s().fault}
                    onOpen={slug() ? () => props.go("integrations", [r().integration, slug()!]) : undefined}
                    detailKey={`intp:${r().key}`}
                  />
                );
              }}
            </For>
          </LRows>
        </Show>
      </LSection>
      <LSection find="Access" name={t("settingsInline.detailParts.access")} id="int-access">
        <AccessRows
          of={e().name}
          places={places()}
          says={(pl) => accessAcross(accessIn(pl), !reading())}
          alike={(pl) => accessKeyAcross(accessIn(pl), !reading())}
          onOpen={(pl, row) => {
            placeRow = row;
            setPlace(pl);
            setPlaceOpen(true);
          }}
        />
      </LSection>
      <Show when={props.sides.length > 1} fallback={<RunsOn entry={first().e} k={first().k} profiles={first().ps} along={[]} />}>
        <LSection find="Runs on" name={t("settingsInline.channels.runs")} id="int-host">
          {/* Each named by its browsers, so none before they are known: never "Other browsers" on the way to "Chrome". */}
          <Show when={!reading()}>
            <LRows label={t("settingsInline.channels.runs")}>
              <For each={[...props.sides]} keyed={(s) => s.e.id}>
                {(s) => <RunsOn entry={s().e} k={s().k} profiles={s().ps} along={[]} as={browsersSay([s()]) || OTHER_BROWSERS()} />}
              </For>
            </LRows>
          </Show>
        </LSection>
      </Show>
      <WhatRuns entry={first().e} go={props.go} also={props.sides.slice(1).map((s) => s.e)} />
      <LDanger
        label={t("settingsInline.area.disconnect", { name: e().name })}
        disabled={!rows.profilesLoaded()}
        onPress={() => {
          if (!rows.profilesLoaded()) return;
          // Cancelled and opened again while it runs: it is the same disconnect, and its end still says what was left. One
          // refused while this was closed says so now, unless a browser was connected since: that is another disconnect.
          const news = late.opened(props.sides.map((s) => s.k.id));
          if (!busy() && !news) {
            setWhy("");
            setStopped(null);
            gone = [];
          }
          setAsking(true);
        }}
      />
      <Confirm
        open={asking()}
        title={t("settingsInline.profile.disconnect", { name: e().name })}
        lead={stopped()?.lead ?? disconnectSays(browsersSay(props.sides) || e().name, host(), !!pair()?.ps.length)}
        ok={stopped()?.ok ?? t("settingsInline.agentManagedSandboxes.disconnect2")}
        danger
        busy={busy() || !rows.profilesLoaded()}
        why={why()}
        onOk={() => void leave()}
        onCancel={() => setAsking(false)}
      >
        {/* Said before the press: once it stopped part way, what is left and why are the whole of it. */}
        <Show when={!stopped()}>
          <StopsRows groups={groups()} />
        </Show>
      </Confirm>
      <Show when={place()}>
        {(pl) => (
          <AccessSheet
            open={placeOpen()}
            onClose={() => setPlaceOpen(false)}
            integration={first().e.id}
            name={e().name}
            levels={first().e.levels}
            profiles={first().ps}
            place={pl()}
            returnTo={() => placeRow?.() ?? null}
            companions={props.sides.slice(1).map((s) => ({ integration: s.e.id, name: backendName(s.e), levels: s.e.levels, profiles: s.ps }))}
          />
        )}
      </Show>
    </LPage>
  );
}
