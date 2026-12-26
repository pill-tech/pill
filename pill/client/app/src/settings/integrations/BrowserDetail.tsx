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
import { Confirm, Spin, toast } from "../../kit";
import { useRows } from "../../sync";
import { LDanger, LPage, LRow, LRows, LSection } from "../DetailParts";
import type { GoTo } from "../areaPage";
import { plainWords } from "../../shell/refusals";
import { browserIdOf, browserOnline, connectionOf, disconnectAll, integrationRows, lastTested, leftSays, noteTested, pairPoll, pairStep, profilesOf, testProfiles, useCatalog, useMachines } from "./api";
import { AUTH_STATE_WORD, STATUS_WORD, accessAcross, accessKeyAcross, accessLevelSays, authStateOf, checkedAt, checkedSays, combinedHealth, entryOf, health, machineIn, machineName, nameAll, osWord, policyFor, profileMachine, said, shownProfileName, shownProfiles, unifiedChildrenOf, statusShort, withReason } from "./catalog";
import type { ConnectionRow, Entry, Fact, Health, ProfileRow } from "./types";
import { openSetup } from "./launch";
import { AccessRows } from "./AccessRows";
import { AccessSheet, placesUsing, usePlaces } from "./AccessSheet";
import type { PlaceRef } from "./AccessSheet";
import { Head, Offer, PAIR_LOOK_MS, RunsOn, StopsRows, WhatRuns, endsOf, healthDetailLine, healthFix, lastErrorOf, profileState, stopsWith, wakesOf, wokenNames } from "./Detail";
import { ErrorDetailsRow, FactRows } from "./parts";

/** One backend connected under the page: its entry, connection, profiles and state. */
export interface Side {
  e: Entry;
  k: ConnectionRow;
  ps: ProfileRow[];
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
        : [{ key: `${s.e.id}:none`, integration: s.e.id, name: s.e.name.replace(/ Browser$/, ""), node: s.k.default_node_id ?? "" }],
  );
}

/** The browsers connected, as Disconnect's confirm names them: "Chrome and Dia", "Chrome, Brave and Dia". */
export function browsersSay(sides: readonly Pick<Side, "e" | "k" | "ps">[]): string {
  const names = sideRows(sides).map((r) => r.name);
  return names.length < 3 ? names.join(" and ") : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`;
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

/** The states whose words are the names of the profiles in them: each backend's names are said together. */
const NAMED_STATES: ReadonlyArray<[string, (p: ProfileRow) => boolean]> = [
  [AUTH_STATE_WORD.unchecked, (p) => authStateOf(p) === "unchecked"],
  [AUTH_STATE_WORD.unreachable, (p) => authStateOf(p) === "unreachable"],
  [AUTH_STATE_WORD.missing_binary, (p) => authStateOf(p) === "missing_binary"],
];

/** The row that says which browsers a state is about; none where it is about no browser yet. */
const affects = (names: string): Fact[] => (names ? [{ name: "Affects", value: names }] : []);

/**
 * A backend's browsers among `ps`, by name. With no profile of its own, a Dia from before profiles is still "Dia"; a
 * paired browser is its profile, so there is none to name yet (as `sideRows` lists them).
 */
const browsersOf = (s: Pick<Side, "e">, ps: readonly ProfileRow[]): string[] =>
  ps.length ? ps.map((p) => shownProfileName(s.e.id, p)) : s.e.auth === "extension_pair" ? [] : [shownName(s.e)];

/**
 * A backend's rows (`Health.facts`) as the page says them. Its one browser is named where the page lists others: the
 * backend alone leaves that out, its own page being about it already. A machine that is away names itself instead.
 */
function factsOf(s: Pick<Side, "e" | "ps" | "h">, many: boolean): readonly Fact[] {
  const facts = s.h.facts ?? [];
  const away = facts.length > 0 && !s.h.line;
  if (!many || away || !s.h.word || s.h.word === STATUS_WORD.connected || facts.some((f) => f.name === "Affects")) return facts;
  return [...affects(nameAll(browsersOf(s, s.ps), "browsers")), ...facts];
}

/**
 * The page's one state, its line and its rows: the worst (`combinedHealth`), "Affects" naming every browser in that state
 * across both backends ("Brave, Chrome and Dia", never Your Browser's alone while Dia is Unchecked too); a state each
 * backend says its own way keeps each one's rows, said once where they are the same.
 */
export function healthAcross(sides: readonly Pick<Side, "e" | "ps" | "h">[]): Health {
  const worst = combinedHealth(sides.map((s) => s.h));
  const same = sides.filter((s) => s.h.word && s.h.word === worst.word && s.h.fault === worst.fault && s.h.status === worst.status);
  const many = sides.reduce((n, s) => n + Math.max(1, s.ps.length), 0) > 1;
  if (!same.length) return worst;
  if (same.length < 2) return withFacts(worst, factsOf(same[0]!, many));
  const named = NAMED_STATES.find(([w]) => w === worst.status)?.[1];
  if (named) {
    const names = same.flatMap((s) => browsersOf(s, s.ps.filter(named)));
    const why = nameAll([...new Set(names)], "browsers");
    return withFacts({ ...worst, why }, affects(why));
  }
  const whys = [...new Set(same.map((s) => s.h.why).filter(Boolean))];
  const each = same.map((s) => factsOf(s, many));
  const facts = each.filter((f, i) => each.findIndex((g) => JSON.stringify(g) === JSON.stringify(f)) === i).flat();
  // The line is one backend's own ("Closed, or its extension is off."): never said of another that did not say it.
  const { line, ...rest } = worst;
  return withFacts({ ...rest, ...(line && same.every((s) => s.h.line === line) ? { line } : {}), why: whys.join(" ") }, facts);
}

/** A state with its rows, or as it was with none. */
const withFacts = (h: Health, facts: readonly Fact[]): Health => (facts.length ? { ...h, facts } : h);

/** A backend's name where it is one browser among Your Browser's: "Dia", never "Dia Browser". */
export const shownName = (e: Pick<Entry, "name">): string => e.name.replace(/ Browser$/, "");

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
      const ps = shownProfiles(e.id, profilesOf(rows.profiles(), e.id));
      return [{ e, k, ps, h: health(e, k, ps, machines(), Date.now(), (p) => browserOnline(e.id, p)) }];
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
    const name = (p: ProfileRow) => shownProfileName(p.integration_id, p);
    if (mute.length > 1 || (mute.length === 1 && tried.length > 1)) toast({ text: `${said(mute.map(name), "browsers")} did not answer`, tone: "fault" });
    else if (mute.length) toast({ text: plainWords(why.trim(), "Not tested") || "Not tested", tone: "fault" });
    else if (tried.length) toast(`${said(tried.map(name), "browsers")} answered`);
  };
  const action = () => {
    if (testing()) return undefined;
    const f = sidesFix(props.sides);
    if (f) return { label: f.label, onPress: () => openSetup({ integration: f.integration, ...(f.profile ? { again: f.profile } : {}) }) };
    if (all().length) return { label: "Test connection", onPress: () => void test() };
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
  const accessIn = (pl: PlaceRef) => props.sides.map((s) => ({ policy: policyFor(rows.policies(), pl.place, s.e.id), profiles: s.ps }));
  const first = () => props.sides[0]!;

  // ---------------------------------------------------------------- runs on
  const hosts = () => [...new Set(listed().map((r) => r.node).filter(Boolean))];
  const names = () => hosts().map((id) => machineIn(machines(), id));

  // ---------------------------------------------------------------- disconnect
  const [asking, setAsking] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const host = () => said(names(), "machines") || "this machine";
  const wakes = () => props.sides.flatMap((s) => wokenNames(wakesOf(routines(), s.e, places())));
  const groups = () => stopsWith([...new Set(props.sides.flatMap((s) => placesUsing(places(), rows.policies(), s.e.id, s.ps).map((pl) => pl.name)))], wakes());
  const leave = async () => {
    setBusy(true);
    let left = "";
    for (const s of props.sides) {
      // Each browser's pairing revoked and each profile's secrets forgotten on its machine, then its connection.
      const a = await disconnectAll(s.e.id, s.k.id, s.ps, { pair: s.e.auth === "extension_pair", node: s.k.default_node_id });
      if (!a.ok) {
        setBusy(false);
        return void setWhy(plainWords(a.reason, "Not disconnected") || "Not disconnected");
      }
      left ||= a.left ? leftSays(a, host(), s.ps.length === 1) : "";
    }
    setBusy(false);
    setAsking(false);
    toast(left ? `${e().name} disconnected.${left}` : `${e().name} disconnected`);
    props.go("integrations");
  };

  return (
    <LPage>
      <Head entry={e()} go={props.go} />
      <LSection name="Health" id="int-health" action={action()}>
        <LRows label="Health">
          <LRow
            name="Status"
            line={testing() ? undefined : healthDetailLine(h(), all().length)}
            value={testing() ? <Spin label="Testing" /> : h().word}
            fault={!testing() && h().fault}
          />
          <FactRows facts={h().facts ?? []} />
          <LRow name="Last checked" value={testing() ? undefined : checked()} />
          <Show when={!testing() && lastErrorOf(all())}>
            {(x) => (
              <>
                <LRow name={x().name} line={x().text} class="um-int-err" />
                <ErrorDetailsRow details={x().details} />
              </>
            )}
          </Show>
          <FactRows facts={ends()} />
          <Show when={accessLevelSays(e(), all())}>{(l) => <LRow name="Access level" value={l()} />}</Show>
        </LRows>
      </LSection>
      <LSection name="Profiles" id="int-profiles" action={can() ? { label: "Add browser", add: true, onPress: () => openSetup({ integration: e().id }) } : undefined}>
        <LRows label="Profiles">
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
                  line={withReason(machineName(machines(), r().node), s().detail) || undefined}
                  value={s().word || undefined}
                  fault={s().fault}
                  onOpen={slug() ? () => props.go("integrations", [r().integration, slug()!]) : undefined}
                  detailKey={`intp:${r().key}`}
                />
              );
            }}
          </For>
        </LRows>
      </LSection>
      <LSection name="Access" id="int-access">
        <AccessRows
          of={e().name}
          places={places()}
          says={(pl) => accessAcross(accessIn(pl))}
          alike={(pl) => accessKeyAcross(accessIn(pl))}
          onOpen={(pl, row) => {
            placeRow = row;
            setPlace(pl);
            setPlaceOpen(true);
          }}
        />
      </LSection>
      <Show when={props.sides.length > 1} fallback={<RunsOn entry={first().e} k={first().k} profiles={first().ps} along={[]} />}>
        <LSection name="Runs on" id="int-host">
          <LRows label="Runs on">
            <For each={[...props.sides]} keyed={(s) => s.e.id}>
              {(s) => <RunsOn entry={s().e} k={s().k} profiles={s().ps} along={[]} as={browsersSay([s()])} />}
            </For>
          </LRows>
        </LSection>
      </Show>
      <WhatRuns entry={first().e} go={props.go} also={props.sides.slice(1).map((s) => s.e)} />
      <LDanger
        label={`Disconnect ${e().name}`}
        onPress={() => {
          setWhy("");
          setAsking(true);
        }}
      />
      <Confirm
        open={asking()}
        title={`Disconnect ${e().name}?`}
        lead={`${browsersSay(props.sides)} ${listed().length === 1 ? "is" : "are"} disconnected on ${host()}, and work agents have open there stops.${pair() ? " The extension stays in each browser until you remove it there." : ""}`}
        ok="Disconnect"
        danger
        busy={busy()}
        why={why()}
        onOk={() => void leave()}
        onCancel={() => setAsking(false)}
      >
        <StopsRows groups={groups()} />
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
            companions={props.sides.slice(1).map((s) => ({ integration: s.e.id, levels: s.e.levels, profiles: s.ps }))}
          />
        )}
      </Show>
    </LPage>
  );
}
