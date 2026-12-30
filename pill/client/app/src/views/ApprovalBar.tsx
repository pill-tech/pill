// A View's actions waiting for approval (Surface 3): one slim bar over the View that names them, and the sheet it opens
// that says what each may do before anyone says yes (what it changes, where it runs, how often, what it is given, and
// what became of an approval it had). The bar keeps one height however many wait, and the sheet stands over the View, so
// the View never moves.
//
// Only a machine's owner approves what runs on it, and a workspace owner what runs in a cloud sandbox (`approverOf`; the
// record refuses anyone else). Anyone else reads the same facts with who approves, or why nobody can, never an Approve.
//
// A yes is to what was read, by who read it. So the sheet holds still while it is open: the actions waiting as it opened,
// in that order and with those facts, whatever the View tries or an agent publishes meanwhile. One approved stays in its
// place and says so, the sheet's own button keeps its place under them, and the focus never moves to an Approve.

import { For, Show, createEffect, createMemo, createSignal, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Btn } from "../kit/Button";
import { Facts, type Fact } from "../kit/Row";
import { Sheet } from "../kit/Sheet";
import { toast } from "../kit/Toast";
import { focusAdrift, openedByKey } from "../shell/focusBack";
import { status, useRows, useRowsLoaded } from "../sync";
import { Ic, str } from "../ui";
import { approvalFacts, approvalLine, approveShown, askedFirst, needApproval, plainName, sheetOf, standsOf, whereRuns, type ApprovalSheet, type Given, type ShownAction } from "./approvals";
import { approveAction } from "./commands";
import { approverOf, pendingActions, titleOf, type Approver, type ViewAction, type ViewRow } from "./model";
import "../i18n/catalogs/en/views";
import { t } from "../i18n/t";

/** The workspace's machines and members, as who approves what is read off them. */
export interface Approvers {
  nodes: () => readonly Record<string, unknown>[];
  members: () => readonly Record<string, unknown>[];
  /** Whether the machines are all in: a machine is never called gone, or a sandbox, before. */
  read: () => boolean;
  /** Who gives the yes to an action. */
  who: (a: ViewAction) => Approver;
}

/** Read once for a View's screen: its bar says who approves, and Refresh asks whether that is the member pressing it. */
export function useApprovers(): Approvers {
  const nodes = useRowsLoaded("node", () => ({ kind: "node" }));
  const members = useRows("member", () => ({ kind: "member" }));
  // Read whole once, they stay so: a device offline for a moment loses no fact, and no button, it had.
  const read = createMemo<boolean>((was) => was === true || nodes.loaded());
  return { nodes: nodes.rows, members, read, who: (a) => approverOf(a.target_node, status()?.member, nodes.rows(), members(), read()) };
}

export interface ApprovalBarProps {
  view: ViewRow;
  approvers: Approvers;
  /** The action the View, or Refresh, just tried to run: named first. */
  asked: string | null;
  /** Whether its sheet is open. */
  open: boolean;
  onOpen: (open: boolean) => void;
  /** These are approved, by name. */
  onApproved: (names: readonly string[]) => void;
}

/** How long no Approve answers after one found its action published anew: past a second tap meant for what was there. */
const SETTLE_MS = 800;

/** The mid-dot between two facts on a line: a space beside it is too narrow in the app's face to part them, so it has the bar's room. */
const Dot = (): JSX.Element => <span class="vw-dot">{" · "}</span>;
/** A fact of more than one part, a dot between two. */
const Parts = (props: { words: string }): JSX.Element => (
  <For each={props.words.split(" · ")}>
    {(part, i) => (
      <>
        <Show when={i() > 0}>
          <Dot />
        </Show>
        {part}
      </>
    )}
  </For>
);

/** Secrets or sign-ins, a line each: the name, then who keeps it. */
const GivenList = (props: { all: readonly Given[] }): JSX.Element => (
  <ul class="vw-given">
    <For each={props.all}>
      {(g) => (
        <li>
          <bdi>{g.name}</bdi>
          <span class="vw-given-f">
            <Dot />
            {g.from}
          </span>
        </li>
      )}
    </For>
  </ul>
);

export function ApprovalBar(props: ApprovalBarProps): JSX.Element {
  const { nodes, members, read, who } = props.approvers;
  const waiting = createMemo(() => askedFirst(pendingActions(props.view), props.asked));
  const where = (a: ViewAction) => whereRuns(a.target_node, nodes(), read());
  // Counted apart: the row is new with every change of the View, and a button drawn anew would drop the focus.
  const left = createMemo(() => waiting().length);
  const yours = createMemo(() => waiting().some((a) => who(a) === "you"));
  const line = createMemo(() => approvalLine(props.view, waiting(), where, who));

  // What the sheet shows, taken as it opens. A press that finds one published anew since has it read again (`newer`).
  const [newer, setNewer] = createSignal<readonly string[]>([]);
  const sheet = createMemo<ApprovalSheet | null>((was) => {
    const again = newer();
    return props.open ? untrack(() => sheetOf(was, props.view, waiting(), again)) : null;
  });
  const all = () => sheet()?.all ?? [];
  const say = (name: string) => sheet()?.say(name) ?? plainName(name);
  const stands = (x: ShownAction) => standsOf(props.view, waiting(), x.a);
  /** Whether a yes is still wanted of it: one published anew says so only to a press, as its facts may read the same. */
  const waits = (x: ShownAction) => stands(x) === "waits" || stands(x) === "changed";
  const still = createMemo(() => all().filter(waits));
  const mine = createMemo(() => still().filter((x) => who(x.a) === "you"));
  const many = createMemo(() => all().length > 1);
  // Its button stays for as long as the sheet is open: a centred sheet that lost its foot would move every Approve in it.
  const footed = createMemo<boolean>((was) => !!sheet() && (was === true || mine().length > (many() ? 1 : 0)));

  const paired = (a: ViewAction) => str(nodes().find((n) => n.id === a.target_node)?.paired_by);
  const facts = (x: ShownAction): Fact[] =>
    approvalFacts(x.of, x.a, where(x.a), who(x.a), str(members().find((m) => m.id === paired(x.a))?.name)).map((f) => ({ k: f.k, v: typeof f.v === "string" ? <Parts words={f.v} /> : <GivenList all={f.v} /> }));

  let body: HTMLDivElement | undefined;
  /** Gives the focus to one's name, or to its facts where it is alone: read from there, with nothing to press. */
  const focusOn = (name: string, how?: FocusOptions) => [...(body?.querySelectorAll<HTMLElement>("[data-action]") ?? [])].find((e) => e.dataset.action === name)?.focus(how);

  const [busy, setBusy] = createSignal(false);
  // What the last Approve pressed was for, and whether a key pressed it, read at the press: the hub answers later, and
  // another key or press may come first, or somebody else's approval. Once it has answered, only what it said yes to; and
  // nothing once the sheet is closed.
  let pressed: readonly string[] = [];
  let byKey = false;
  /** Approves each in turn, as it is shown; one published anew since is shown as it is now, for another look. */
  const approve = async (these: readonly ShownAction[]) => {
    if (untrack(busy) || !these.length) return;
    setBusy(true);
    pressed = these.map((x) => x.a.name);
    byKey = openedByKey();
    const page = untrack(() => props.view.id);
    const named = untrack(() => sheet()?.say) ?? plainName;
    const { yes, anew, why } = await approveShown(these, { stands: (x) => untrack(() => stands(x)), say: named, approve: (a) => approveAction(page, a) });
    // Never set to `yes`: the sheet may have closed meanwhile.
    pressed = pressed.filter((name) => yes.includes(name));
    if (yes.length) props.onApproved(yes);
    toast(why || t("views.about.approved"));
    if (anew.length) {
      setNewer(anew);
      requestAnimationFrame(() => focusOn(anew[0]!));
      await new Promise((r) => setTimeout(r, SETTLE_MS));
    }
    setBusy(false);
  };

  // Nothing it showed waits any more: it is done. One of several approved: the button pressed is gone, and the focus
  // stays where it was, on that action's own name. By the next frame the sheet may have taken it on its own box already
  // (`focusAdrift`), where Safari leaves it at every press too: so nothing is scrolled to what is approved, but for a key,
  // whose focus must be seen (the sheet's own button approves what may be scrolled away).
  createEffect(
    () => (props.open ? still().map((x) => x.a.name) : null),
    (now, was) => {
      if (!now) {
        pressed = [];
        byKey = false;
        return;
      }
      if (!now.length) return props.onOpen(false);
      // A yes is to a script on a machine, so one can approve two: the one pressed is the one read from.
      const gone = was?.filter((name) => !now.includes(name)) ?? [];
      const done = gone.find((name) => pressed.includes(name)) ?? gone[0];
      if (done === undefined) return;
      const scrolls = byKey && pressed.includes(done);
      requestAnimationFrame(() => focusAdrift(body) && focusOn(done, { preventScroll: !scrolls }));
    },
  );

  const Approve = (p: { of: readonly ShownAction[]; kind?: "pri"; named?: string; children: JSX.Element }): JSX.Element => (
    <Btn kind={p.kind} aria-label={p.named} aria-busy={busy() ? "true" : undefined} aria-disabled={busy() || !p.of.length ? "true" : undefined} onClick={() => void approve(p.of)}>
      {p.children}
    </Btn>
  );
  /** The sheet's own button: all that is the viewer's to approve, then Done where some still wait for somebody else. */
  const Foot = (): JSX.Element => (
    <Show when={!many() || mine().length > 0} fallback={<Btn onClick={() => props.onOpen(false)}>{t("views.change.done")}</Btn>}>
      <Approve of={mine()} kind="pri">
        {!many() ? t("views.screen.approve") : mine().length === still().length ? t("views.approve.all") : t("views.approve.some", { n: String(mine().length) })}
      </Approve>
    </Show>
  );

  return (
    <>
      <Show when={left()}>
        <div class="vw-approve" data-asked={waiting().some((a) => a.name === props.asked) ? "" : undefined}>
          <div class="vw-approve-in">
            <Ic i="i-shield" class="u-ic" />
            <span class="vw-approve-t" role="status">
              <b>{line().title}</b>
              <span class="vw-approve-d">
                <For each={line().detail}>{(fact) => <span class="vw-approve-f">{fact}</span>}</For>
              </span>
              <span class="vw-approve-s">
                <For each={line().short}>{(fact) => <span class="vw-approve-f">{fact}</span>}</For>
              </span>
            </span>
            <Btn kind={yours() ? "" : "quiet"} aria-haspopup="dialog" onClick={() => props.onOpen(true)}>
              {yours() ? t("views.approve.review") : t("views.approve.details")}
            </Btn>
          </div>
        </div>
      </Show>
      <Sheet
        open={props.open && still().length > 0}
        title={many() ? needApproval(still().length) : say(all()[0]?.a.name ?? "")}
        label={t("views.approve.neededIn", { view: titleOf(props.view) })}
        onClose={() => props.onOpen(false)}
        // Refresh opens it too, and cannot take the focus back while it runs: the bar's button does, and once the last
        // approval takes the bar away, the View's menu.
        returnTo={() => document.querySelector<HTMLElement>(left() ? ".vw-approve .u-btn" : ".vw-screen .vw-more")}
        class={footed() ? "vw-sheet vw-approval" : "vw-sheet vw-approval vw-approval-read"}
        foot={footed() && <Foot />}
      >
        <div ref={(el) => (body = el)}>
          <Show
            when={many()}
            fallback={
              <Show when={all()[0]}>
                {(x) => (
                  <div class="vw-set u-on-float" tabindex="-1" data-action={x().a.name}>
                    <Facts facts={facts(x())} label={say(x().a.name)} />
                  </div>
                )}
              </Show>
            }
          >
            <ul class="vw-asks" aria-label={t("views.about.actions")}>
              <For each={all()} keyed={(x) => x.a.name}>
                {(x) => (
                  <li class="vw-set u-on-float" data-done={waits(x()) ? undefined : ""}>
                    <div class="vw-ask-h">
                      <h3 tabindex="-1" data-action={x().a.name}>
                        {say(x().a.name)}
                      </h3>
                      <Show
                        when={waits(x())}
                        fallback={
                          <span class="vw-ask-s">
                            <Show when={stands(x()) === "approved"} fallback={t("views.approve.removed")}>
                              <Ic i="i-check" class="u-ic" />
                              {t("views.about.approved")}
                            </Show>
                          </span>
                        }
                      >
                        <Show when={who(x().a) === "you"}>
                          <Approve of={[x()]} named={t("views.approve.named", { name: say(x().a.name) })}>
                            {t("views.screen.approve")}
                          </Approve>
                        </Show>
                      </Show>
                    </div>
                    <Facts facts={facts(x())} label={say(x().a.name)} />
                  </li>
                )}
              </For>
            </ul>
          </Show>
        </div>
      </Sheet>
    </>
  );
}
