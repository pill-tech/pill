// What an entry's page says of a secret an agent made (AVW-2; wiki `security/agent-vault-writes`): who made it and who
// wrote it last, each a chip, a name and a time; who reaches it (`secret.set_owner`); and its earlier versions, each put
// back in one press and a yes (`secret.restore_version`).
//
// Drawn only for a hub that says agents may keep secrets (`agentWritesOn`), so none of these is ever sent to one that
// does not know it. All of it is metadata: no version's value is read, here or by the hub.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { lastSyncWords, ownerOf, readSecretHistory, restoreSecretVersion, setSecretOwner, versionDiffers, versionRemoves } from "@pill/sync";
import type { SecretAuthor, SecretHistoryVersion, SecretOwner, VaultEntry, VersionFact } from "@pill/sync";
import { useModel } from "../model";
import { lineDown, link } from "../sync";
import { fullTime } from "../times";
import { Ic, str } from "../ui";
import { Select } from "../Select";
import { EntityChip } from "../attach/EntityChip";
import { Btn } from "../kit/Button";
import { Confirm } from "../kit/Sheet";
import { toast } from "../kit/Toast";
import { plainWords } from "../shell/refusals";
import { LActs, LSection } from "./DetailParts";
import { AuthorChip, Fact, NO_LINE, agentMade, lineUp, makerOf, refreshVault, useNow } from "./vaultParts";
import { uid } from "./Form";
import { SetRow } from "./vaultForm";
import { vaultReadOne, vaultSend } from "./vaultLock";

/** When something was, short, its whole time on hover. */
function When(props: { at: number | undefined; now: number }): JSX.Element {
  return (
    <Show when={props.at}>
      {(at) => (
        <time class="vt-when num" datetime={new Date(at()).toISOString()} title={fullTime(at())}>
          {lastSyncWords(at(), props.now)}
        </time>
      )}
    </Show>
  );
}

/** Who made it, and who wrote it last once a version was written over the first: rows of the entry's facts. */
export function AuthorFacts(props: { entry: VaultEntry }): JSX.Element {
  const m = useModel();
  const now = useNow();
  return (
    <Show when={agentMade(props.entry)}>
      <Fact name="Origin">
        <span class="vt-by" data-vault="origin">
          <span class="vt-by-l">
            <AuthorChip by="agent" />
            <span class="vt-by-n">{makerOf(props.entry, m.projects())}</span>
            <When at={props.entry.created_at} now={now()} />
          </span>
          <Show when={props.entry.created_by_thread}>{(id) => <EntityChip kind="thread" id={id()} />}</Show>
        </span>
      </Fact>
      <Show when={props.entry.updated_by_kind}>
        {(by) => (
          <Fact name="Updated">
            <span class="vt-by" data-vault="updated">
              <span class="vt-by-l">
                <AuthorChip by={by() as SecretAuthor} />
                <Show when={props.entry.version}>{(v) => <span class="vt-by-n num">{`v${v()}`}</span>}</Show>
                <When at={props.entry.updated_at} now={now()} />
              </span>
              <Show when={props.entry.updated_by_thread}>{(id) => <EntityChip kind="thread" id={id()} />}</Show>
            </span>
          </Fact>
        )}
      </Show>
    </Show>
  );
}

/** Who reaches a secret that has no grants of its own (an API key, a plain or custom one): every project, Home, or one project. */
export function ScopeSection(props: { entry: VaultEntry; owner: SecretOwner }): JSX.Element {
  const m = useModel();
  const [ahead, setAhead] = createSignal<SecretOwner | null>(null);
  const [why, setWhy] = createSignal("");
  const shown = () => ahead() ?? props.owner;
  const open = createMemo(() => m.projects().filter((p) => str(p.state) !== "archived"));
  const groups = () => [{ label: "Projects", options: open().map((p) => ({ value: `project:${str(p.id)}`, name: str(p.name) })) }];
  // One kept for a project no longer offered still says which.
  const missing = () => {
    const at = shown();
    if (!at.startsWith("project:") || open().some((p) => `project:${str(p.id)}` === at)) return undefined;
    return { value: at, name: str(m.projects().find((p) => `project:${str(p.id)}` === at)?.name) || "Removed project" };
  };
  // Picks go out one at a time, in the order they were made; the last one's answer settles what is shown.
  let turn = 0;
  let left = false;
  let last: Promise<unknown> = Promise.resolve();
  // Taken by the hub and not yet read back: the pick stands till a read brings the entry anew, never the scope before it.
  let taken = false;
  createEffect(
    () => props.entry,
    () => {
      if (!taken) return;
      taken = false;
      setAhead(null);
      setWhy("");
    },
  );
  onCleanup(() => (left = true));
  const pick = (value: string, el: HTMLSelectElement) => {
    const to = ownerOf(value);
    if (!to || to === shown()) return;
    if (!lineUp()) {
      // Nothing changed for the select to follow, so it is put back by hand.
      el.value = shown();
      return void setWhy(NO_LINE);
    }
    const name = props.entry.name;
    const mine = ++turn;
    taken = false;
    setWhy("");
    setAhead(to);
    last = last.then(async () => {
      let no = "";
      try {
        const a = await setSecretOwner({ send: vaultSend }, { name, owner: to }).answer;
        if (!a.ok) no = plainWords(str((a as { reason?: unknown }).reason), "Not changed") || "Not changed";
      } catch {
        no = "Couldn't reach your hub. Try again.";
      }
      const newest = mine === turn && !left;
      // Left as its entry went, there is none to read: only what became of the pick is said.
      const was = left ? null : untrack(() => props.entry);
      const reading = refreshVault(true);
      if (newest && !no) taken = true;
      const read = await reading;
      if (left) return void (no && toast({ text: `Scope of ${name} not changed`, tone: "fault" }));
      if (mine !== turn) return;
      if (no) return setAhead(null), void setWhy(no);
      // A read that failed gives back what was read before: the very entry this page has.
      if (read.find((e) => e.name === name) === was) setWhy("Changed. Couldn't refresh this page");
    });
  };
  return (
    <LSection name="Access" class="vt-sec" data={{ "data-vault": "scope" }}>
      <ul class="us-rows vt-set">
        <SetRow name="Scope" id="vt-scope-n" fault={why()}>
          <Select
            class="vt-scope"
            aria-labelledby="vt-scope-n"
            value={shown()}
            options={[
              { value: "workspace", name: "Workspace" },
              { value: "home", name: "Home" },
            ]}
            groups={open().length ? groups() : []}
            missing={missing()}
            onChange={pick}
          />
        </SetRow>
      </ul>
    </LSection>
  );
}

/** What of a version is not as it is now, each under its name. */
function Was(props: { facts: VersionFact[] }): JSX.Element {
  return (
    <span class="vt-was">
      <For each={props.facts}>
        {(f) => (
          <span>
            <span class="vt-was-k">{f.name}</span> {f.words}
          </span>
        )}
      </For>
    </span>
  );
}

/** How many earlier versions stand open before Show all. */
const SHOWN = 5;

/** The earlier versions kept of a secret, newest first: when, by whom, what of its metadata was another, and Restore. */
export function HistorySection(props: { entry: VaultEntry }): JSX.Element {
  const now = useNow();
  const rid = uid("vt-re");
  const [list, setList] = createSignal<SecretHistoryVersion[] | null>(null);
  const [fault, setFault] = createSignal(false);
  const [all, setAll] = createSignal(false);
  const [asking, setAsking] = createSignal<SecretHistoryVersion | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [why, setWhy] = createSignal("");
  let reads = 0;
  let left = false;
  // Which opening of Restore an answer belongs to: one that comes after Cancel, or once the page is left, is said where
  // the person is now.
  let session = 0;
  onCleanup(() => {
    left = true;
    reads++;
    session++;
  });
  const load = async (passive: boolean) => {
    const mine = ++reads;
    const name = untrack(() => props.entry.name);
    try {
      const got = await readSecretHistory({ read: (n, args) => vaultReadOne(n, args, { passive }) }, { name });
      if (mine !== reads) return;
      setList(got);
      setFault(false);
    } catch (e) {
      // With the line down nothing is wrong: it is read again as the next one opens.
      if (mine === reads && !lineDown(e)) setFault(true);
    }
  };
  // Read as the page opens, and again as a version is written or a line opens: only the first is its owner's own doing.
  // Its own memo: the vault read again with nothing new of this secret asks for no history.
  const owed = createMemo(() => `${props.entry.version ?? 0} ${props.entry.history_count ?? 0} ${link()}`);
  let first = true;
  createEffect(owed, () => {
    void load(!first);
    first = false;
  });
  const rows = () => (all() ? (list() ?? []) : (list() ?? []).slice(0, SHOWN));
  const shut = () => {
    session++;
    setAsking(null);
    setBusy(false);
    setWhy("");
  };
  const restore = async () => {
    const at = asking();
    if (!at || busy()) return;
    if (!lineUp()) return void setWhy(NO_LINE);
    const mine = session;
    setBusy(true);
    setWhy("");
    let no = "Not restored";
    try {
      const a = await restoreSecretVersion({ send: vaultSend }, { name: props.entry.name, version: at.version }).answer;
      if (a.ok) {
        const made = Number(((a as { output?: { version?: unknown } }).output ?? {}).version);
        await refreshVault(true);
        toast({ text: made ? `v${at.version} restored as v${made}` : `v${at.version} restored` });
        if (mine === session) shut();
        return;
      }
      no = plainWords(str((a as { reason?: unknown }).reason), no) || no;
    } catch {
      no = "Couldn't reach your hub. Try again.";
    }
    if (left || mine !== session) return void toast({ text: `v${at.version} not restored`, tone: "fault" });
    setBusy(false);
    setWhy(no);
  };
  return (
    <LSection name="Version history" class="vt-sec" data={{ "data-vault": "history" }}>
      {/* Said over the versions read before too: those may have changed since. */}
      <Show when={fault()}>
        <div class="vt-none" role="alert">
          <p>{list() ? "Couldn't refresh its versions" : "Couldn't read its versions"}</p>
          <Btn onClick={() => void load(false)}>Retry</Btn>
        </div>
      </Show>
      <Show when={list()}>
        <ul class="us-rows vt-set" aria-label="Earlier versions">
          <For each={rows()} keyed={(v) => v.version}>
            {(v) => {
              const was = createMemo(() => versionDiffers(v(), props.entry));
              return (
                <SetRow
                  name={
                    <span class="vt-by">
                      <span class="vt-ver num">{`v${v().version}`}</span>
                      <AuthorChip by={v().by_kind} />
                      <When at={v().set_at || undefined} now={now()} />
                    </span>
                  }
                  line={was().length ? <Was facts={was()} /> : undefined}
                  data={{ "data-version": String(v().version) }}
                >
                  <Btn class="vt-restore" aria-label={`Restore v${v().version}`} onClick={() => setAsking(v())}>
                    Restore
                  </Btn>
                </SetRow>
              );
            }}
          </For>
        </ul>
        <Show when={!all() && list()!.length > SHOWN}>
          <LActs>
            <Btn class="vt-more" onClick={() => setAll(true)}>
              {`Show all ${list()!.length}`}
            </Btn>
          </LActs>
        </Show>
      </Show>
      <Confirm
        open={!!asking()}
        title={`Restore v${asking()?.version ?? ""}?`}
        lead=""
        describedBy={rid}
        ok="Restore"
        busy={busy()}
        why={why()}
        onOk={() => void restore()}
        onCancel={shut}
      >
        <Show when={asking()}>
          {(at) => (
            <dl class="vt-facts vt-re" id={rid}>
              <Fact name="Restores">
                <span class="vt-by">
                  <span class="num">{`v${at().version}`}</span>
                  <AuthorChip by={at().by_kind} />
                  <When at={at().set_at || undefined} now={now()} />
                </span>
              </Fact>
              <Show when={props.entry.version}>
                {(v) => (
                  <Fact name="Replaces">
                    <span class="vt-by">
                      <span class="num">{`v${v()}`}</span>
                      <Show when={props.entry.updated_by_kind}>{(by) => <AuthorChip by={by() as SecretAuthor} />}</Show>
                      <When at={props.entry.updated_at} now={now()} />
                    </span>
                  </Fact>
                )}
              </Show>
              <For each={versionDiffers(at(), props.entry)}>{(f) => <Fact name={f.name}>{f.words}</Fact>}</For>
              <Show when={versionRemoves(at(), props.entry).length}>
                <Fact name="Removes">{versionRemoves(at(), props.entry).join(", ")}</Fact>
              </Show>
            </dl>
          )}
        </Show>
      </Confirm>
    </LSection>
  );
}
