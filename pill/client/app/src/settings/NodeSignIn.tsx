// Muse Code's own account on each of the member's machines, on its page in Settings, Harnesses: how it stands on
// every paired machine, a device-code sign-in started there (its page and code, read again every two seconds until
// it is approved), its usage, and signing out. The hub asks each machine (`harness_sign_in`); the account lives in
// the harness's home inside that machine's node folder, never the person's own.

import { For, Show, createEffect, createMemo, createSignal, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { HarnessSignInAction, NodeHarnessSignIn } from "@pill/sync";
import { copyText } from "../clipboard";
import { plainWords } from "../shell/refusals";
import { link, the, useHealth } from "../sync";
import { now } from "../ui";
import { Why, uid } from "./Form";
import { Confirm } from "./Overlay";
import { Fact, until } from "./Auth";
import { Btn } from "../kit/Button";
import { harnessId } from "./harnessAuth";
import { awaySaid, awayWord, backUp, machineHealth } from "./placesWords";
import {
  COPIED_MS,
  POLL_MS,
  beginNodeSignInMutation,
  beginNodeSignInRead,
  canRetry,
  canSignIn,
  canSignOut,
  cliHint,
  emptyNodeSignIn,
  isWaiting,
  nodeSignInAuthWords,
  nodeSignInMutationDone,
  nodeSignInOn,
  nodeSignInPollDone,
  nodeSignInPollMark,
  nodeSignInReadDone,
  nodeSignInReadFailed,
  nodeSignInReadSettled,
  ownSignInOn,
  pollableWaitingNodes,
  safeSignInHref,
  shouldFetchNodeSignIn,
  showsCliHint,
  stateWords,
  tierWords,
  usageMeters,
} from "./nodeSignIn";
import type { NodeSignInEntry } from "./nodeSignIn";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { Within, asPart } from "./Within";

type SignInGot = { harness: string; nodes: NodeHarnessSignIn[] };

// Each harness's rows, shared by the Harnesses list and the harness's page, by its id. `entries` is what the answers
// are weighed against (set at once); the signal is what the screens read.
let entries: ReadonlyMap<string, NodeSignInEntry> = new Map();
const [nodeSignIns, setNodeSignIns] = createSignal<ReadonlyMap<string, NodeSignInEntry>>(entries, { ownedWrite: true });

function put(id: string, next: NodeSignInEntry): void {
  if (entries.get(id) === next) return;
  const all = new Map(entries);
  all.set(id, next);
  entries = all;
  setNodeSignIns(all);
}

/** An answer weighed against the entry as it stands now; one never begun is left alone. */
function change(id: string, step: (entry: NodeSignInEntry) => NodeSignInEntry): void {
  const was = entries.get(id);
  if (was) put(id, step(was));
}

const errorWords = (err: unknown) => plainWords(err instanceof Error ? err.message : err, t("settings.nodeSignIn.couldntReachHub"));

/** Asks the hub, a hub not started yet failing as the answer would. */
function askHub(harness: string, action: HarnessSignInAction, node?: string): Promise<SignInGot> {
  try {
    return the().harnessSignIn(harness, action, node);
  } catch (err) {
    return Promise.reject(err);
  }
}

/** The words for a harness's row in the Harnesses list; Checking until its rows are first read on this line. */
export function nodeSignInWordsOf(harness: string): { words: string; bad: boolean } {
  const e = nodeSignIns().get(harnessId(harness));
  if (!e || e.link !== link()) return nodeSignInAuthWords(null, { reading: true });
  return nodeSignInAuthWords(e.rows, { reading: e.reading, failed: e.failed });
}

/**
 * Reads a harness's rows on every node again, unless a read is under way on this line. Fails as the read did (said on
 * the entry too), so a caller that does not say why catches it.
 */
export function refreshNodeSignIn(harness: string): Promise<void> {
  const id = harnessId(harness);
  const reqLink = link();
  if (nodeSignInOn(entries.get(id), reqLink).reading) return Promise.resolve();
  const { entry, seq } = beginNodeSignInRead(entries.get(id), reqLink);
  put(id, entry);
  return askHub(id, "status")
    .then(
      (got) => change(id, (e) => nodeSignInReadDone(e, link(), reqLink, seq, got.nodes, Date.now())),
      (err: unknown) => {
        change(id, (e) => nodeSignInReadFailed(e, link(), reqLink, seq, errorWords(err)));
        throw err;
      },
    )
    .finally(() => change(id, (e) => nodeSignInReadSettled(e, reqLink, seq)));
}

/** Reads a harness's rows when what is shown is not fresh; a failure is said on the entry alone. */
export function ensureNodeSignIn(harness: string): Promise<void> {
  if (!shouldFetchNodeSignIn(entries.get(harnessId(harness)), link(), Date.now())) return Promise.resolve();
  return refreshNodeSignIn(harness).catch(() => {});
}

/**
 * A harness no longer installed: its rows go, so a new install never shows them. What stays is its count of asks, on
 * no line (`-1`), so an answer to one asked before is never taken; read, it is as none.
 */
export function clearNodeSignIn(harness: string): void {
  const id = harnessId(harness);
  const was = entries.get(id);
  if (was) put(id, emptyNodeSignIn(-1, was.seq));
}

// The actions under way, by harness: no waiting node is read again while one is.
const activeActions = new Map<string, number>();

/** An action on one node: its answer takes that node's place, over any read asked before it. */
function mutateNodeSignIn(harness: string, run: () => Promise<SignInGot>): Promise<SignInGot> {
  const id = harnessId(harness);
  const reqLink = link();
  const { entry, seq } = beginNodeSignInMutation(entries.get(id), reqLink);
  put(id, entry);
  activeActions.set(id, (activeActions.get(id) ?? 0) + 1);
  // `run` throwing at once (no hub yet) fails the promise, never leaving the action counted.
  return Promise.resolve()
    .then(run)
    .then((got) => {
      change(id, (e) => nodeSignInMutationDone(e, link(), reqLink, seq, got.nodes, Date.now()));
      return got;
    })
    .finally(() => {
      const left = (activeActions.get(id) ?? 1) - 1;
      if (left > 0) activeActions.set(id, left);
      else activeActions.delete(id);
    });
}

/** The waiting nodes read again together; each answer taken only when nothing was asked since. */
function pollNodeSignIn(harness: string, nodes: readonly string[], run: (node: string) => Promise<SignInGot>): Promise<unknown> {
  const id = harnessId(harness);
  const mark = nodeSignInPollMark(entries.get(id), link());
  return Promise.all(nodes.map((node) => run(node).then((got) => change(id, (e) => nodeSignInPollDone(e, link(), mark, got.nodes, Date.now())), () => {})));
}

// Who shows each harness's rows (the list, its page), counted; one timer reads their waiting nodes again while any does.
const watchers = new Map<string, number>();
// The harnesses whose waiting nodes are being read again: one read at a time each.
const polling = new Set<string>();
let pollTimer: ReturnType<typeof setInterval> | undefined;

function pollTick(): void {
  for (const id of watchers.keys()) {
    if (polling.has(id)) continue;
    const waiting = pollableWaitingNodes(entries.get(id), link(), activeActions.get(id) ?? 0);
    if (!waiting.length) continue;
    polling.add(id);
    void pollNodeSignIn(id, waiting, (node) => askHub(id, "status", node)).finally(() => polling.delete(id));
  }
}

/**
 * A view shows a harness's rows: while any does, a sign-in waiting on one of its nodes is read again every [`POLL_MS`]
 * until it is approved, fails or is called off. The stop it gives back may be called more than once.
 */
export function watchNodeSignIn(harness: string): () => void {
  const id = harnessId(harness);
  watchers.set(id, (watchers.get(id) ?? 0) + 1);
  if (pollTimer === undefined) pollTimer = setInterval(pollTick, POLL_MS);
  let stopped = false;
  return () => {
    if (stopped) return;
    stopped = true;
    const left = (watchers.get(id) ?? 1) - 1;
    if (left > 0) watchers.set(id, left);
    else watchers.delete(id);
    if (watchers.size === 0 && pollTimer !== undefined) {
      clearInterval(pollTimer);
      pollTimer = undefined;
    }
  };
}

/** Whether any node reports a sign-in of its own for a harness, as its rows were last read here (`ownSignInOn`). */
export function nodeOwnSignIn(harness: string): boolean {
  const e = nodeSignIns().get(harnessId(harness));
  return !!e && e.link === link() && ownSignInOn(e.rows);
}

/** A harness's sign-in on each node. `title` names its section where another Account section is above it. */
export function NodeSignInPanel(props: { harness: string; label: string; title?: string; hubHolds?: boolean }): JSX.Element {
  const id = uid("hxn");
  const entry = () => nodeSignInOn(nodeSignIns().get(harnessId(props.harness)), link());
  const rows = () => entry().rows;
  const reading = () => entry().reading;
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  // The machine an action waits on, one at a time.
  const [busy, setBusy] = createSignal<string | null>(null, { ownedWrite: true });
  const [leaving, setLeaving] = createSignal<NodeHarnessSignIn | null>(null, { ownedWrite: true });
  let gone = false;
  const ask = (action: HarnessSignInAction, node?: string) => the().harnessSignIn(props.harness, action, node);
  const failed = (err: unknown) => !gone && setWhy(errorWords(err));
  // Why the rows could not be read at all, when nothing else is said.
  const shownWhy = () => why() || (entry().rows === null && entry().failed ? entry().error : "");

  const refresh = () => {
    if (reading() || busy()) return;
    setWhy("");
    void refreshNodeSignIn(props.harness).catch(failed);
  };
  createEffect(
    () => `${link()}|${props.harness}`,
    () => void ensureNodeSignIn(props.harness),
  );

  // A machine read while it was away and up since (its update over) is asked again: its row never stays "Offline".
  const health = useHealth();
  const back = createMemo(() => backUp(health(), (rows() ?? []).filter((r) => r.state === "offline").map((r) => ({ id: r.node, name: r.name }))));
  createEffect(back, (some) => void (some && refreshNodeSignIn(props.harness).catch(() => {})));

  // A sign-in that waits is read again while this page (or the list) shows it.
  createEffect(
    () => harnessId(props.harness),
    (id) => watchNodeSignIn(id),
  );
  onSettled(() => () => {
    gone = true;
  });

  // True only when the machine did it: a refusal, or its row coming back as an error, is false (a sign-out's error is
  // said in its dialog, which stays open).
  const act = (row: NodeHarnessSignIn, action: HarnessSignInAction): Promise<boolean> => {
    if (busy()) return Promise.resolve(false);
    setBusy(row.node);
    setWhy("");
    return mutateNodeSignIn(props.harness, () => ask(action, row.node))
      .then((got) => {
        const mine = got.nodes.find((n) => n.node === row.node);
        if (mine?.state !== "error") return true;
        if (action === "logout" && !gone) setWhy(mine.error || t("settings.nodeSignIn.couldntSignOut"));
        return false;
      })
      .catch((err: unknown) => {
        failed(err);
        return false;
      })
      .finally(() => !gone && setBusy(null));
  };
  const signOut = () => {
    const row = leaving();
    if (row) void act(row, "logout").then((done) => done && !gone && setLeaving(null));
  };

  // Flat rows of the page it stands on (section 7.12, "A page is a ledger"): its name over a row for each machine, how
  // the account stands there at the row's end with the one thing to press now, then Refresh under them.
  return (
    <div class="acx-panel hx-nsi" role="group" aria-labelledby={id} aria-busy={reading() ? "true" : "false"}>
      <h3 id={id} class="acx-sub hx-h">
        {props.title ?? t("settingsInline.harnesses.account")}
      </h3>
      <Show when={rows()} fallback={<div class="u-set-none">{reading() ? t("settings.nodeSignIn.checkingEachMachine") : ""}</div>}>
        {(all) => (
          <Show
            when={all().length}
            fallback={
              <div class="u-set-none">
                {/* One run of words: the line lays its children out, so the space before the command stays in the span. */}
                <span>
                  {t("settings.nodeSignIn.noMachinesYet")}
                  <Show when={!props.hubHolds}>
                    {" "}<Within words={t("settings.nodeSignIn.onMachine", { command: asPart(cliHint(props.harness)) })} draw={(v) => <code>{v}</code>} />
                  </Show>
                </span>
              </div>
            }
          >
            <ul class="u-list acx-rows">
              <For each={all()} keyed={(row) => row.node}>
                {(row) => <NodeRow row={row()} away={awaySaid(awayWord(machineHealth(health(), { id: row().node, name: row().name })))} harness={props.harness} label={props.label} busy={busy()} hubHolds={!!props.hubHolds} onAct={act} onSignOut={(leave) => setLeaving(leave)} />}
              </For>
            </ul>
          </Show>
        )}
      </Show>
      <Show when={!leaving()}>
        <Why why={shownWhy()} />
      </Show>
      <div class="u-set-foot">
        <Btn disabled={reading() || !!busy()} onClick={refresh}>
          {t("settings.nodeStorage.refresh")}
        </Btn>
      </div>
      <Confirm
        open={!!leaving()}
        title={t("settings.nodeSignIn.signOut", { label: props.label, name: leaving()?.name ?? t("settings.nodeSignIn.machine") })}
        lead={t("settings.nodeSignIn.turnsThereStopUntilSigns")}
        ok={t("settingsInline.devices.signOut")}
        strong
        busy={!!busy()}
        why={leaving() ? why() : ""}
        onCancel={() => setLeaving(null)}
        onOk={signOut}
      />
    </div>
  );
}

/** One machine: its name and how the account stands there, then what it offers. */
function NodeRow(props: { row: NodeHarnessSignIn; away: string; harness: string; label: string; busy: string | null; hubHolds: boolean; onAct: (row: NodeHarnessSignIn, action: HarnessSignInAction) => Promise<unknown>; onSignOut: (row: NodeHarnessSignIn) => void }): JSX.Element {
  const r = () => props.row;
  const busy = () => props.busy !== null;
  const codeId = uid("hxc");
  const href = () => safeSignInHref(r().verification_url);
  // "Copied" for a moment once the code is on the clipboard.
  const [copied, setCopied] = createSignal(false, { ownedWrite: true });
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;
  onSettled(() => () => clearTimeout(copiedTimer));
  const copy = (code: string) =>
    void copyText(code).then((ok) => {
      if (!ok) return;
      clearTimeout(copiedTimer);
      setCopied(true);
      copiedTimer = setTimeout(() => setCopied(false), COPIED_MS);
    });
  // Under the machine's name: why its sign-in failed, or why the hub could not ask it, in the fault colour.
  const second = () => {
    const e = (canSignIn(r()) || canRetry(r())) && r().error ? r().error : "";
    return e ? <span class="fault">{e}</span> : undefined;
  };
  return (
    <>
      <Fact
        class="hx-node"
        name={r().name}
        second={second()}
        trail={
          <span class="u-set-acts">
            <span class={r().state === "error" ? "u-set-v fault" : "u-set-v"} role="status">
              {stateWords(r(), props.away)}
            </span>
            <Show when={canSignIn(r()) && !props.hubHolds}>
              <Btn kind="pri" disabled={busy()} onClick={() => void props.onAct(r(), "start")}>
                {t("settingsInline.harnesses.sign2")}
              </Btn>
            </Show>
            <Show when={canSignOut(r()) && !props.hubHolds}>
              <Btn disabled={busy()} onClick={() => props.onSignOut(r())}>
                {t("settingsInline.devices.signOut")}
              </Btn>
            </Show>
            <Show when={canRetry(r())}>
              <Btn disabled={busy()} onClick={() => void props.onAct(r(), "status")}>
                {t("settings.updates.retry")}
              </Btn>
            </Show>
          </span>
        }
      />
      {/* The hub's hold goes before the code: the code is what the group is handed. */}
      <Show when={isWaiting(r()) && !props.hubHolds && r().user_code}>
        {(code) => (
          <li class="acx-li-block">
            <div class="acx-dev" role="group" aria-label={t("settings.nodeSignIn.finishSigning", { label: props.label, name: r().name })}>
              <span class="kl" id={codeId}>
                {t("settings.auth.enterCodeSignPage")}
              </span>
              <div class="acx-code-row">
                <output class="acx-code num" aria-labelledby={codeId}>
                  {code()}
                </output>
                <Btn icon="i-copy" aria-label={copied() ? t("settingsInline.auth.codeCopied") : t("settings.auth.copyCode", { code: code() })} onClick={() => copy(code())}>
                  {copied() ? t("settingsInline.auth.copied") : t("settingsInline.nodeSignIn.copyCode")}
                </Btn>
              </div>
              <div class="u-set-acts acx-dev-acts">
                <Show when={href()}>
                  {(url) => (
                    <a class="u-btn pri" href={url()} target="_blank" rel="noopener noreferrer">
                      <span>{t("settings.nodeSignIn.openSignPage")}</span>
                    </a>
                  )}
                </Show>
                <Btn disabled={busy()} onClick={() => void props.onAct(r(), "cancel")}>
                  {t("settingsInline.form.cancel")}
                </Btn>
              </div>
            </div>
          </li>
        )}
      </Show>
      <Show when={canSignOut(r())}>
        <Show when={tierWords(r().usage?.tier)}>{(tier) => <Fact class="hx-node-sub" name={t("settings.nodeSignIn.plan")} value={tier()} />}</Show>
        <For each={usageMeters(r().usage)}>
          {(m) => (
            <Fact
              class="hx-node-sub acx-uw"
              name={m.label}
              second={m.resetsAt ? t("settings.auth.resets", { until: until(m.resetsAt, now()) }) : undefined}
              trail={
                <span class="acx-meter">
                  <span class="ub" role="meter" aria-label={t("settings.nodeSignIn.used", { label: m.label, name: r().name })} aria-valuemin={0} aria-valuemax={100} aria-valuenow={m.fill}>
                    <i style={{ width: `${m.fill}%` }} />
                  </span>
                  <span class={m.over ? "u-set-v num fault" : "u-set-v num"}>{m.percent}%</span>
                </span>
              }
            />
          )}
        </For>
      </Show>
      <Show when={showsCliHint(r()) && !props.hubHolds}>
        <li class="acx-li-block">
          <div class="u-set-lead">
            <span>
              <Within words={t("settings.nodeSignIn.orOnMachine", { command: asPart(cliHint(props.harness)) })} draw={(v) => <code>{v}</code>} />
            </span>
          </div>
        </li>
      </Show>
    </>
  );
}
