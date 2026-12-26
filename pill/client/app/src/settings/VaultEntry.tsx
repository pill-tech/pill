// One entry's page, `#/settings/vault/<name>` (VC-3, VS-3R): what it is at its head (its mark, whose it is, that it is
// sealed), its facts as one short list with every value on the same edge, where it came from in one strip, then who may
// use it. No value is ever read back or shown: the page says "Sealed" where a password would stand.
//
// A synced login says its source, its state, its direction and when it last came in; one changed on both sides leads
// with its conflict. It is edited here only where its manager takes the change (`loginEdits`), and deleted here only
// where the delete reaches its manager too (`loginDeletes`), or where it is the owner's own.
//
// With password manager sync off (`vaultSyncEnabled`) the page is what it was before it: no Edit, no conflict, nothing of
// a source, Access for cards alone. A synced login has no Delete either: the hub would delete it in its manager.
//
// On a hub whose agents keep secrets (`agentWritesOn`, AVW-2), one an agent made says so, and who wrote it last; a login
// and an agent's one-time code say who may use them whether or not sync is on; a key says who reaches it; and one with
// earlier versions lists them (`VaultAuthor.tsx`).

import { For, Show, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { KIND_NAMES, PROVIDER_INFO, buildLoginEdit, cardMetaOf, entryFacts, entryHosts, entryTitle, lastSyncWords, loginDeletes, loginDirection, loginEdits } from "@pill/sync";
import type { VaultEntry } from "@pill/sync";
import { useModel } from "../model";
import { Ic, str } from "../ui";
import { Confirm, Sheet } from "../kit/Sheet";
import { Btn } from "../kit/Button";
import { SealedSecretField } from "../kit/SealedSecretField";
import type { SealedSecretFieldHandle } from "../kit/SealedSecretField";
import { toast } from "../kit/Toast";
import { LDanger, LEmpty, LPage } from "./DetailParts";
import type { GoTo } from "./Settings";
import { plainWords } from "../shell/refusals";
import { CardChip, Fact, HubAway, KindChip, NO_LINE, agentMade, agentWritesOn, lineUp, refreshVault, syncStateBad, syncStateWords, useLineAway, useNow, useSourcesIn, vaultEntries, vaultSourcesOf, vaultSyncEnabled } from "./vaultParts";
import { vaultSend } from "./vaultLock";
import { EntryMark, ManagerGlyph } from "./vaultMarks";
import { FieldWhy } from "./vaultForm";
import { AccessSection } from "./VaultAccess";
import { AuthorFacts, HistorySection, ScopeSection } from "./VaultAuthor";
import { VaultConflictSheet } from "./VaultConflictSheet";

/**
 * Edit password: a login's username, password and websites, and a new one-time code key where it has one (left blank,
 * the hub keeps the one it has, and its notes), sealed as v2 and sent once (`secret.save`, `replace: true`). A two-way synced
 * login's change is owed to its manager, and its row says Pending until it is written back.
 */
function EditLoginSheet(props: { entry: VaultEntry | null; /** Its manager takes a new password and nothing else (Apple Passwords). */ passwordOnly?: boolean; onClose: () => void }): JSX.Element {
  let pw: SealedSecretFieldHandle | undefined;
  let code: SealedSecretFieldHandle | undefined;
  let user: HTMLInputElement | undefined;
  let urls: HTMLTextAreaElement | undefined;
  const [busy, setBusy] = createSignal(false);
  const [problems, setProblems] = createSignal<Record<string, string>>({});
  const [why, setWhy] = createSignal("");
  const meta = () => ((props.entry?.meta ?? {}) as Record<string, unknown>);
  const hasCode = () => meta().has_totp === true;
  const wipe = () => {
    pw?.clear();
    code?.clear();
  };
  // Which opening a save belongs to: the sheet closes at any time, and an answer that comes after changes nothing in the next.
  let session = 0;
  onCleanup(() => (session++, wipe()));
  const close = () => {
    session++;
    wipe();
    setBusy(false);
    setProblems({});
    setWhy("");
    props.onClose();
  };
  const save = async () => {
    const e = props.entry;
    if (!e || busy()) return;
    setWhy("");
    const built = buildLoginEdit({ username: props.passwordOnly ? str(meta().username) : (user?.value ?? ""), password: pw?.read() ?? "", urls: props.passwordOnly ? kept().join("\n") : (urls?.value ?? ""), totp: props.passwordOnly ? "" : (code?.read() ?? "") }, kept());
    if (!built.ok) {
      setProblems(built.problems);
      // What is wrong with a field this sheet does not show is said at its foot: Save never does nothing unexplained.
      if (props.passwordOnly) setWhy(Object.entries(built.problems).find(([k, v]) => k !== "password" && v)?.[1] ?? "");
      return;
    }
    setProblems({});
    // Never held to be sent later: what was typed stays, and nothing goes out.
    if (!lineUp()) return void setWhy(NO_LINE);
    const mine = session;
    setBusy(true);
    let no = "Not saved";
    try {
      const a = await vaultSend("secret.save", { name: e.name, kind: "password", ...(e.label ? { label: e.label } : {}), value: built.value, replace: true }).answer;
      if (a.ok) {
        void refreshVault(true);
        toast({ text: e.source_id ? `Sending to ${e.provider ? PROVIDER_INFO[e.provider].name : "your password manager"}` : `${entryTitle(e)} saved` });
        if (mine === session) close();
        return;
      }
      no = plainWords(str((a as { reason?: unknown }).reason), no) || no;
    } catch {
      no = "Not sent. Enter it again.";
    }
    if (mine !== session) return;
    wipe();
    setBusy(false);
    setWhy(no);
  };
  /** The addresses it has. An entry may keep its first one twice (`url`, and in `urls`): said once. */
  const kept = () => [...new Set([...(Array.isArray(meta().urls) ? (meta().urls as string[]) : []), str(meta().url)])].filter(Boolean);
  return (
    <Sheet
      open={!!props.entry}
      title="Edit login"
      onClose={close}
      class="vt-add vt-edit"
      initialFocus={props.passwordOnly ? ".vt-edit textarea" : ".vt-edit #vt-ed-user"}
      foot={
        <>
          <Btn onClick={close}>Cancel</Btn>
          <Btn kind="pri" aria-busy={busy() ? "true" : undefined} aria-disabled={busy() ? "true" : undefined} onClick={() => void save()}>
            {busy() ? "Saving" : "Save"}
          </Btn>
        </>
      }
    >
      <div class="vt-add-f">
        <Show when={props.entry?.source_id ? props.entry.provider : undefined}>
          {(p) => (
            <p class="vt-whose">
              <EntryMark entry={props.entry!} size={28} />
              <span class="vt-whose-n">{entryTitle(props.entry!)}</span>
              <span class="vt-whose-s">{`Saved to ${PROVIDER_INFO[p()].name} too`}</span>
            </p>
          )}
        </Show>
        <Show when={!props.passwordOnly}>
          <div class="u-field vf-f" data-state={problems().username ? "error" : undefined}>
            <label for="vt-ed-user">Username</label>
            <div class="vf-box">
              <input id="vt-ed-user" ref={(el) => (user = el)} class="u-input vf-in" value={str(meta().username)} maxlength={512} autocomplete="off" autocapitalize="off" autocorrect="off" spellcheck="false" readonly={busy()} data-1p-ignore="true" data-lpignore="true" data-bwignore="true" />
            </div>
          </div>
        </Show>
        <div class="u-field vf-f vt-wz-sealed" data-key="password" data-state={problems().password ? "error" : undefined}>
          <span class="vt-wz-l">New password</span>
          <SealedSecretField name="New password" id="vt-ed-pw" placeholder="Paste or type it" busy={busy()} handleRef={(h) => (pw = h)} onMetaChange={() => setProblems((x) => ({ ...x, password: "" }))} />
          <FieldWhy id="vt-ed-pw-h" why={problems().password} />
        </div>
        <Show when={!props.passwordOnly}>
          <div class="u-field vf-f" data-state={problems().urls ? "error" : undefined}>
            <label for="vt-ed-urls">Websites</label>
            <textarea id="vt-ed-urls" ref={(el) => (urls = el)} class="u-input vf-in vt-urls" data-u-plain="" rows={3} value={kept().join("\n")} autocomplete="off" autocapitalize="off" autocorrect="off" spellcheck="false" readonly={busy()} placeholder="github.com" aria-describedby="vt-ed-urls-h" />
            <FieldWhy id="vt-ed-urls-h" why={problems().urls} />
          </div>
        </Show>
        <Show when={hasCode() && !props.passwordOnly}>
          <div class="u-field vf-f vt-wz-sealed" data-key="totp" data-state={problems().totp ? "error" : undefined}>
            <span class="vt-wz-l">
              Replace code key
              <span class="vf-opt">Optional</span>
            </span>
            <SealedSecretField name="Replace code key" id="vt-ed-totp" placeholder="Leave blank to keep current" busy={busy()} handleRef={(h) => (code = h)} onMetaChange={() => setProblems((x) => ({ ...x, totp: "" }))} />
            <FieldWhy id="vt-ed-totp-h" why={problems().totp} />
          </div>
        </Show>
        <p class="u-note fault" role="alert" hidden={!why()}>
          <Ic i="i-fault" class="u-ic" />
          <span>{why()}</span>
        </p>
      </div>
    </Sheet>
  );
}

export function VaultEntryPage(props: { name: string; go: GoTo }): JSX.Element {
  const m = useModel();
  if (vaultEntries() === null) void refreshVault();
  // Agents write in the background: opened with what was read before, it is read again, by the app's own doing.
  else if (agentWritesOn()) void refreshVault(true, { passive: true });
  const entry = createMemo(() => (vaultEntries() ?? []).find((e) => e.name === props.name) ?? null);
  const source = createMemo(() => {
    const id = entry()?.source_id;
    return id ? (vaultSourcesOf(m.workspace()).find((x) => x.id === id) ?? null) : null;
  });
  const isLogin = () => entry()?.kind === "password";
  const isCard = () => entry()?.kind === "card";
  const synced = () => !!entry()?.source_id;
  const gone = () => entry()?.sync_state === "tombstoned" || entry()?.upstream_deleted === true;
  const conflict = () => vaultSyncEnabled() && entry()?.sync_state === "conflict";
  const sourcesIn = useSourcesIn();
  const away = useLineAway();
  // A synced login whose source is gone is the owner's own again (gone, never only not read yet); one its manager will not
  // take a delete of (pull only, Apple Passwords) is deleted there alone.
  const deletable = () => !synced() || (vaultSyncEnabled() && (source() ? !entry()!.read_only && loginDeletes(source()) : sourcesIn()));
  const clock = useNow();
  // Changed here: a login kept by hand, or one whose manager takes the change back (`loginEdits`: never pull only, live
  // fetched, or 1Password's, which a write would cost its passkey). What the sheet cannot show (notes, a code key), the hub
  // carries over.
  const editable = () => vaultSyncEnabled() && isLogin() && !gone() && !conflict() && (!synced() || (!entry()!.read_only && loginEdits(source()) !== "none"));
  // The entry as it was when Edit was pressed: one read again meanwhile (its page just opened, a source that synced) never
  // writes over what is being typed.
  const [editing, setEditing] = createSignal<VaultEntry | null>(null);
  const [resolving, setResolving] = createSignal(false);
  const [deleting, setDeleting] = createSignal(false);
  const [delBusy, setDelBusy] = createSignal(false);
  const [delWhy, setDelWhy] = createSignal("");
  // Which opening of Delete an answer belongs to: one that comes after Cancel, or once the page is left, is said where the
  // person is now and takes them nowhere.
  let session = 0;
  onCleanup(() => session++);
  const shut = () => {
    session++;
    setDeleting(false);
    setDelBusy(false);
    setDelWhy("");
  };
  const del = async () => {
    const e = entry();
    if (!e) return;
    if (!lineUp()) return void setDelWhy(NO_LINE);
    const called = entryTitle(e);
    let mine = session;
    setDelBusy(true);
    setDelWhy("");
    let no = "Not deleted";
    try {
      const a = await vaultSend("secret.delete", { name: e.name }).answer;
      if (a.ok) {
        const read = refreshVault(true);
        if (mine === session) {
          shut();
          mine = session;
          // The list it goes to is read first, so the login is never seen in it again.
          await read;
        }
        if (mine === session) props.go("vault");
        else toast({ text: `${called} deleted` });
        return;
      }
      no = plainWords(str((a as { reason?: unknown }).reason), no) || no;
    } catch {
      /* said below */
    }
    if (mine !== session) return void toast({ text: `${called} not deleted`, tone: "fault" });
    setDelBusy(false);
    setDelWhy(no);
  };
  const meta = () => (entry()?.meta ?? {}) as Record<string, unknown>;
  const hosts = () => (entry() ? entryHosts(entry()!) : []);
  // The page's title says its name: the head says whose it is or which (a username, a card), then where or until when.
  const facts = createMemo(() => (entry() ? entryFacts(entry()!) : { account: "", detail: "", code: false }));
  const main = () => facts().account || (isLogin() ? facts().detail : "") || KIND_NAMES[entry()!.kind];
  const under = () => (isCard() && facts().detail ? `Expires ${facts().detail}` : facts().detail !== main() ? facts().detail : "");
  // Who may use it: a card's, a login's, and an agent's one-time code's. A synced login follows its source's default: it is
  // drawn once that is known, never guessed.
  const granted = () => {
    const e = entry();
    if (!e) return false;
    // With sync off its source is not known here, though the hub still goes by it: nothing is said of a synced one.
    if (isLogin()) return synced() ? vaultSyncEnabled() && (!!source() || sourcesIn()) : vaultSyncEnabled() || agentWritesOn();
    return isCard() || (e.kind === "totp" && agentMade(e));
  };
  // A key has no grants: who reaches it is who may use it. A synced one is the workspace's, and stays so.
  const scope = () => {
    const e = entry();
    return e && agentWritesOn() && !synced() && ["api_key", "generic", "custom"].includes(e.kind) ? e.owner : undefined;
  };
  const noun = () => (isCard() ? "card" : isLogin() ? "login" : "secret");
  return (
    <LPage label={props.name} wide>
      <div class="vt-col">
        <Show when={entry()} fallback={<Show when={vaultEntries() !== null} fallback={<Show when={away()}>{<HubAway />}</Show>}>{<LEmpty text="Not found" />}</Show>}>
          {(e) => (
            <>
              <header class="vt-head" data-vault="entry-head">
                <EntryMark entry={e()} size={44} />
                <div class="vt-head-t">
                  <h2 class="vt-head-n">{main()}</h2>
                  <Show when={under()}>
                    <p class="vt-head-s">{under()}</p>
                  </Show>
                </div>
                <div class="vt-head-a">
                  <Show when={conflict()}>
                    <Btn kind="pri" class="vt-resolve" onClick={() => setResolving(true)}>
                      Resolve conflict
                    </Btn>
                  </Show>
                  <Show when={editable()}>
                    <Btn icon="i-edit" class="vt-edit-b" onClick={() => setEditing(e())}>
                      Edit
                    </Btn>
                  </Show>
                </div>
              </header>

              <dl class="vt-facts" data-vault="facts">
                <Fact name="Kind">
                  <KindChip kind={e().kind} />
                </Fact>
                <Show when={isCard() && cardMetaOf(e().meta)}>
                  {(c) => (
                    <Show when={c().cardholder}>
                      <Fact name="Cardholder">{c().cardholder}</Fact>
                    </Show>
                  )}
                </Show>
                <Show when={isLogin()}>
                  <Fact name="Password">
                    <Sealed />
                  </Fact>
                  <Show when={meta().has_totp === true}>
                    <Fact name="One-time code">
                      <Sealed />
                    </Fact>
                  </Show>
                  <Show when={hosts().length > 1}>
                    <Fact name="Websites">
                      <ul class="vt-sites">
                        <For each={hosts()}>{(h) => <li>{h}</li>}</For>
                      </ul>
                    </Fact>
                  </Show>
                </Show>
                <Show when={e().kind === "totp"}>
                  <Show when={str(meta().issuer)}>
                    <Fact name="Issuer">{str(meta().issuer)}</Fact>
                  </Show>
                  <Fact name="Code">
                    <span class="num">{`${Number(meta().digits) || 6} digits, every ${Number(meta().period) || 30}s`}</span>
                  </Fact>
                </Show>
                <Show when={e().kind === "custom" && Array.isArray(meta().field_keys)}>
                  <Fact name="Fields">{(meta().field_keys as string[]).join(", ")}</Fact>
                </Show>
                <Show when={!isLogin()}>
                  <Fact name={isCard() ? "Card number" : e().kind === "totp" ? "Key" : "Value"}>
                    <Sealed />
                  </Fact>
                </Show>
                <Fact name="Agents ask for">
                  <code class="vt-nm">{e().name}</code>
                </Fact>
                <AuthorFacts entry={e()} />
              </dl>

              <Show when={vaultSyncEnabled() && synced()}>
                <dl class="vt-stats" data-vault="provenance" aria-label="Sync">
                  <div>
                    <dt>Source</dt>
                    <dd>
                      <Show when={source()} fallback={e().provider ? PROVIDER_INFO[e().provider!].name : "Gone"}>
                        {(s) => (
                          <button type="button" class="vt-stat-b" data-detail-key={`vault:src:${s().id}`} onClick={() => props.go("vault", ["sources", s().id])}>
                            <ManagerGlyph provider={s().provider} />
                            <span class="vt-stat-t">{s().label}</span>
                            <Ic i="i-chev" class="ic s" />
                          </button>
                        )}
                      </Show>
                    </dd>
                  </div>
                  <div>
                    <dt>Status</dt>
                    <dd class={syncStateBad(e().sync_state) ? "fault" : undefined}>{syncStateWords(e().sync_state) || "Synced"}</dd>
                  </div>
                  <div>
                    <dt>Direction</dt>
                    <dd>{loginDirection(source(), e())}</dd>
                  </div>
                  <div>
                    <dt>Last sync</dt>
                    <dd class="num">{lastSyncWords(e().synced_at, clock())}</dd>
                  </div>
                </dl>
              </Show>

              <Show when={granted()}>
                <AccessSection entry={e()} source={source()} />
              </Show>
              <Show when={scope()}>{(owner) => <ScopeSection entry={e()} owner={owner()} />}</Show>
              <Show when={agentWritesOn() && e().history_count}>
                <HistorySection entry={e()} />
              </Show>

              {/* A pull-only synced login is deleted in its manager, never here (the hub refuses it). */}
              <Show when={deletable()}>
                <LDanger label={`Delete ${noun()}`} onPress={() => setDeleting(true)} />
              </Show>
              <Confirm
                open={deleting()}
                title={`Delete ${entryTitle(e())}?`}
                lead={synced() && source() ? `It leaves the vault and ${PROVIDER_INFO[source()!.provider].name}.` : "It leaves the vault with its permissions. Nothing can bring it back."}
                ok={`Delete ${noun()}`}
                danger
                busy={delBusy()}
                why={delWhy()}
                onOk={() => void del()}
                onCancel={shut}
              >
                <Show when={isCard() && cardMetaOf(e().meta)}>
                  {(c) => (
                    <p class="vt-del-c">
                      <CardChip meta={c()} />
                    </p>
                  )}
                </Show>
              </Confirm>
              <EditLoginSheet entry={editing()} passwordOnly={synced() && loginEdits(source()) === "password"} onClose={() => setEditing(null)} />
              <VaultConflictSheet entry={resolving() ? e() : null} onClose={() => setResolving(false)} />
            </>
          )}
        </Show>
      </div>
    </LPage>
  );
}

/** Where a secret value would stand: that it is kept, and never shown. */
function Sealed(): JSX.Element {
  return (
    <span class="vt-sealed">
      <Ic i="i-lock" class="u-ic" />
      Sealed
    </span>
  );
}
