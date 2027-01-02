// One entry in full (VC-3, VS-3R, VUX-1): `EntryDetail`, in the panel beside the vault's table and, on a phone, on a page of
// its own (`VaultEntryPage`, `#/settings/vault/<name>`). What it is at its head; then its facts as one list on three
// edges, each a name, a value and what a press does with that value (Copy; Edit or Replace beside the one that is sealed);
// then who may use it. No value is ever read back or shown: "Sealed" stands where one would.
//
// A synced login says its source, its state, its direction and when it last came in; one changed on both sides leads
// with its conflict. It is changed here only where its manager takes the change (`loginEdits`), and deleted here only
// where the delete reaches its manager too (`loginDeletes`). What Pill keeps itself is the owner's to change and delete
// whatever its kind, with password manager sync on or off.
//
// With sync off (`vaultSyncEnabled`) there is no conflict, nothing of a source, and Access for cards alone. A synced login
// has no Edit and no Delete either: the hub would delete it in its manager.
//
// One the hub could not read the sync of (`provenance_unread`) says so where its state would stand, and nothing it would have
// to guess: no time, no direction. In their place it says that agents can't use it: the hub gives it to none till it is read,
// whatever Access under it is set to. Where neither its source nor a policy of its own is known, Access is Unknown, and nothing
// is set there (`accessUnknown`). It is never changed here; it is deleted here only where no source the hub has would hold it,
// and then its manager keeps it. Where a source it may be of is connected, it is synced again from there (`VaultRetake.tsx`).
//
// On a hub whose agents keep secrets (`agentWritesOn`, AVW-2), one an agent made says so, and who wrote it last; a login
// and an agent's one-time code say who may use them whether or not sync is on; a key says who reaches it; and one with
// earlier versions lists them (`VaultAuthor.tsx`).

import { For, Show, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { KIND_NAMES, PROVIDER_INFO, buildLoginEdit, buildPayload, cardMetaOf, entryFacts, entryHosts, entryTitle, fromManager, lastSyncWords, loginDeletes, loginDirection, loginEdits, payloadText } from "@pill/sync";
import type { SecretFieldSpec, VaultEntry } from "@pill/sync";
import { useModel } from "../model";
import { phone } from "../route";
import { Ic, str } from "../ui";
import { Confirm, Sheet } from "../kit/Sheet";
import { Btn } from "../kit/Button";
import { Menu } from "../kit/Menu";
import type { MenuLine } from "../kit/Menu";
import { SealedSecretField } from "../kit/SealedSecretField";
import type { SealedSecretFieldHandle } from "../kit/SealedSecretField";
import { toast } from "../kit/Toast";
import { LEmpty, LPage } from "./DetailParts";
import type { GoTo } from "./Settings";
import { plainWords } from "../shell/refusals";
import { CardChip, Fact, HubAway, noLine, agentWritesOn, lineUp, refreshVault, syncStateBad, syncStateWords, useLineAway, useNow, useSourcesIn, vaultEntries, vaultSourcesOf, vaultSyncEnabled } from "./vaultParts";
import { vaultSend } from "./vaultLock";
import { saveRefused } from "./vaultRefusal";
import { EntryMark, ManagerGlyph } from "./vaultMarks";
import { FieldWhy } from "./vaultForm";
import { TypedSecretFields } from "../secret-form/TypedSecretFields";
import type { TypedSecretHandle } from "../secret-form/TypedSecretFields";
import { CopyBtn, VaultItem } from "./vaultItem";
import { AccessSection, accessUnknown, hasGrants } from "./VaultAccess";
import { AuthorFacts, HistorySection, ScopeSection } from "./VaultAuthor";
import { VaultConflictSheet } from "./VaultConflictSheet";
import { retakeOffered, retakenFrom, useRetake } from "./VaultRetake";
import { notFound } from "./shared";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { syncSaid } from "./syncSaid";
import { nameComma } from "./commas";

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
  const [problems, setProblems] = createSignal<Record<string, string>>({}, { ownedWrite: true });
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
    if (!lineUp()) return void setWhy(noLine());
    const mine = session;
    setBusy(true);
    let no = t("settingsInline.settings.notSaved");
    try {
      const a = await vaultSend("secret.save", { name: e.name, kind: "password", ...(e.label ? { label: e.label } : {}), value: built.value, replace: true }).answer;
      if (a.ok) {
        void refreshVault(true);
        toast({ text: e.source_id ? t("settings.vaultEntry.sending", { name: e.provider ? PROVIDER_INFO[e.provider].name : t("settings.vaultEntry.passwordManager") }) : t("settings.vaultEntry.saved", { entryTitle: entryTitle(e) }) });
        if (mine === session) close();
        return;
      }
      no = saveRefused(str((a as { reason?: unknown }).reason), e);
    } catch {
      no = t("settings.vaultEntry.notSentEnterAgain");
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
      title={t("settings.vaultEntry.editLogin")}
      onClose={close}
      class="vt-add vt-edit"
      initialFocus={props.passwordOnly ? ".vt-edit textarea" : ".vt-edit #vt-ed-user"}
      foot={
        <>
          <Btn onClick={close}>{t("settingsInline.form.cancel")}</Btn>
          <Btn kind="pri" aria-busy={busy() ? "true" : undefined} aria-disabled={busy() ? "true" : undefined} onClick={() => void save()}>
            {busy() ? t("settingsInline.sandboxes.saving") : t("settingsInline.settings.save")}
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
              <span class="vt-whose-s">{t("settings.vaultEntry.savedToo", { name: PROVIDER_INFO[p()].name })}</span>
            </p>
          )}
        </Show>
        <Show when={!props.passwordOnly}>
          <div class="u-field vf-f" data-state={problems().username ? "error" : undefined}>
            <label for="vt-ed-user">{t("settings.vaultEntry.username")}</label>
            <div class="vf-box">
              <input id="vt-ed-user" ref={(el) => (user = el)} class="u-input vf-in" value={str(meta().username)} maxlength={512} autocomplete="off" autocapitalize="off" autocorrect="off" spellcheck="false" readonly={busy()} data-1p-ignore="true" data-lpignore="true" data-bwignore="true" />
            </div>
          </div>
        </Show>
        <div class="u-field vf-f vt-wz-sealed" data-key="password" data-state={problems().password ? "error" : undefined}>
          <span class="vt-wz-l">{t("settings.vaultEntry.newPassword")}</span>
          <SealedSecretField name={t("settings.vaultEntry.newPassword")} id="vt-ed-pw" placeholder={t("settings.vaultEntry.pasteType")} busy={busy()} handleRef={(h) => (pw = h)} onMetaChange={() => setProblems((x) => ({ ...x, password: "" }))} />
          <FieldWhy id="vt-ed-pw-h" why={problems().password} />
        </div>
        <Show when={!props.passwordOnly}>
          <div class="u-field vf-f" data-state={problems().urls ? "error" : undefined}>
            <label for="vt-ed-urls">{t("settings.vaultEntry.websites")}</label>
            <textarea id="vt-ed-urls" ref={(el) => (urls = el)} class="u-input vf-in vt-urls" data-u-plain="" rows={3} value={kept().join("\n")} autocomplete="off" autocapitalize="off" autocorrect="off" spellcheck="false" readonly={busy()} placeholder="github.com" aria-describedby="vt-ed-urls-h" />
            <FieldWhy id="vt-ed-urls-h" why={problems().urls} />
          </div>
        </Show>
        <Show when={hasCode() && !props.passwordOnly}>
          <div class="u-field vf-f vt-wz-sealed" data-key="totp" data-state={problems().totp ? "error" : undefined}>
            <span class="vt-wz-l">
              {t("settings.vaultEntry.replaceCodeKey")}
              <span class="vf-opt">{t("settings.places.optional")}</span>
            </span>
            <SealedSecretField name={t("settings.vaultEntry.replaceCodeKey")} id="vt-ed-totp" placeholder={t("settings.vaultEntry.leaveBlankKeepCurrent")} busy={busy()} handleRef={(h) => (code = h)} onMetaChange={() => setProblems((x) => ({ ...x, totp: "" }))} />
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

/** The fields a custom secret was kept with, by their keys: its labels are not kept, nor how each was typed. */
const customFields = (e: VaultEntry): SecretFieldSpec[] => {
  const keys = (e.meta as { field_keys?: unknown } | null)?.field_keys;
  return (Array.isArray(keys) ? keys : []).filter((k): k is string => typeof k === "string" && !!k).map((key) => ({ key, label: key, input: "secret" }));
};

/** What a new value starts from: a one-time code's issuer and account, which the hub keeps as they are sent. Nothing sealed. */
const startOf = (e: VaultEntry): Record<string, string> => {
  const m = (e.meta ?? {}) as Record<string, unknown>;
  return e.kind === "totp" ? { issuer: str(m.issuer), account: str(m.account) } : {};
};

/** A new value in place of the one kept, for every kind but a login (`EditLoginSheet`): sealed fields, sent once, under the same name and label. */
function ReplaceSheet(props: { entry: VaultEntry | null; onClose: () => void }): JSX.Element {
  let fields: TypedSecretHandle | undefined;
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  // Which opening a save belongs to, as `EditLoginSheet`'s.
  let session = 0;
  onCleanup(() => (session++, fields?.wipe()));
  const close = () => {
    session++;
    fields?.wipe();
    setBusy(false);
    setWhy("");
    props.onClose();
  };
  const save = async () => {
    const e = props.entry;
    if (!e || busy()) return;
    const built = buildPayload(e.kind, fields?.read() ?? {}, customFields(e));
    if (!built.ok) return void fields?.show(built.problems);
    if (!lineUp()) return void setWhy(noLine());
    const mine = session;
    setBusy(true);
    setWhy("");
    let no = t("settingsInline.settings.notSaved");
    try {
      const a = await vaultSend("secret.save", { name: e.name, kind: e.kind, ...(e.label ? { label: e.label } : {}), value: payloadText(built.payload), replace: true }).answer;
      if (a.ok) {
        void refreshVault(true);
        toast({ text: t("settings.vaultEntry.replaced", { entryTitle: entryTitle(e) }) });
        if (mine === session) close();
        return;
      }
      no = saveRefused(str((a as { reason?: unknown }).reason), e);
    } catch {
      no = t("settings.vaultEntry.notSentEnterAgain");
    }
    if (mine !== session) return void toast({ text: t("settings.vaultEntry.notReplaced", { entryTitle: entryTitle(e) }), tone: "fault" });
    fields?.wipe();
    setBusy(false);
    setWhy(no);
  };
  return (
    <Sheet
      open={!!props.entry}
      title={t("settings.vaultEntry.replaceValue")}
      onClose={close}
      class="vt-add vt-replace"
      initialFocus=".vt-replace .vf-in"
      foot={
        <>
          <Btn onClick={close}>{t("settingsInline.form.cancel")}</Btn>
          <Btn kind="pri" aria-busy={busy() ? "true" : undefined} aria-disabled={busy() ? "true" : undefined} onClick={() => void save()}>
            {busy() ? t("settings.skills.replacing") : t("settings.desktopIntegrationSection.replace")}
          </Btn>
        </>
      }
    >
      <div class="vt-add-f">
        <Show when={props.entry}>
          {(e) => (
            <>
              <p class="vt-whose">
                <VaultItem e={e()} size={32} />
              </p>
              <TypedSecretFields kind={e().kind} fields={customFields(e())} start={startOf(e())} id="vt-rp" busy={busy()} handleRef={(h) => (fields = h)} onEnter={() => void save()} />
            </>
          )}
        </Show>
        <p class="u-note fault" role="alert" hidden={!why()}>
          <Ic i="i-fault" class="u-ic" />
          <span>{why()}</span>
        </p>
      </div>
    </Sheet>
  );
}

/** Where a secret value would stand: that it is kept, and never shown. */
function Sealed(): JSX.Element {
  return (
    <span class="vt-sealed">
      <Ic i="i-lock" class="u-ic" />
      {t("settings.skills.sealed")}
    </span>
  );
}

/** A username read whole. An address too long for its line goes on after its @, never in the middle of a word. */
function Address(props: { text: string }): JSX.Element {
  const at = () => props.text.indexOf("@") + 1;
  return (
    <span>
      {props.text.slice(0, at())}
      <wbr />
      {props.text.slice(at())}
    </span>
  );
}

/** What deleting one whose sync could not be read does: gone here alone, as no source is known to take it from its manager. */
export const leavesUnread = (e: Pick<VaultEntry, "provider">): string => t("settings.vaultEntry.leavesVaultMayReturn", { name: e.provider ? PROVIDER_INFO[e.provider].name : t("settings.vaultEntry.source") });

/** The name agents ask for, read whole: too long for its line, it goes on after a slash, a part of it broken only where the line can't hold that part. */
function Name(props: { text: string }): JSX.Element {
  return (
    <code class="vt-nm" dir="ltr">
      <For each={props.text.match(/[^/]+\/?|\//g)}>{(part) => <span>{part}</span>}</For>
    </code>
  );
}

/** An entry in full. `tools`: what ends its head where it stands beside the table (the one before, the one after, Close). */
export function EntryDetail(props: { entry: VaultEntry; go: GoTo; tools?: JSX.Element }): JSX.Element {
  const m = useModel();
  const entry = () => props.entry;
  const source = createMemo(() => {
    const id = entry().source_id;
    return id ? (vaultSourcesOf(m.workspace()).find((x) => x.id === id) ?? null) : null;
  });
  const isLogin = () => entry().kind === "password";
  const isCard = () => entry().kind === "card";
  const synced = () => !!entry().source_id;
  const unread = () => entry().provenance_unread === true;
  const gone = () => entry().sync_state === "tombstoned" || entry().upstream_deleted === true;
  const conflict = () => vaultSyncEnabled() && entry().sync_state === "conflict";
  // Taken again from its manager where it can be; gone from there, its page goes with it, the address first (as `del`).
  const retakes = createMemo(() => unread() && retakeOffered(entry(), vaultSourcesOf(m.workspace())));
  const retake = useRetake(() => props.go("vault", [], { replace: !phone() }));
  const sourcesIn = useSourcesIn();
  // A synced login whose source is gone is the owner's own again (gone, never only not read yet); one its manager will not
  // take a delete of (pull only, Apple Passwords) is deleted there alone.
  const deletable = () => !synced() || (vaultSyncEnabled() && (source() ? !entry().read_only && loginDeletes(source()) : sourcesIn()));
  const clock = useNow();
  // Changed here: whatever Pill keeps itself, of any kind; a synced login only where its manager takes the change back
  // (`loginEdits`: never pull only, live fetched, or 1Password's, which a write would cost its passkey). What a login's or a
  // card's sheet cannot show (notes, a code key, billing details), the hub carries over; of any other kind it keeps what is
  // sent (`startOf`).
  const editable = () => !unread() && !gone() && !conflict() && (!synced() || (vaultSyncEnabled() && !entry().read_only && loginEdits(source()) !== "none"));
  const [sheet, setSheet] = createSignal<"" | "resolve" | "delete">("");
  // The entry as it was when Edit or Replace was pressed: one read again meanwhile (an agent's write, a source that synced)
  // never writes over what is being typed.
  const [changing, setChanging] = createSignal<VaultEntry | null>(null);
  // A key has no grants: who reaches it is who may use it. A synced one is the workspace's, and stays so.
  const scope = () => (agentWritesOn() && !fromManager(entry()) && ["api_key", "generic", "custom"].includes(entry().kind) ? entry().owner : undefined);
  const [delBusy, setDelBusy] = createSignal(false);
  const [delWhy, setDelWhy] = createSignal("");
  // What a delete does, and to whom: with its source, in its manager too; one of no source known, here alone.
  const lead = () => {
    const s = source();
    if (s) return t("settings.vaultEntry.leavesVault", { name: PROVIDER_INFO[s.provider].name });
    return unread() && !synced() ? leavesUnread(entry()) : t("settings.vaultEntry.leavesVaultPermissionsNothingCan");
  };
  // Which opening of Delete an answer belongs to: one that comes after Cancel, or once the page is left, is said where the
  // person is now and takes them nowhere.
  let session = 0;
  onCleanup(() => session++);
  const shut = () => {
    session++;
    setSheet("");
    setDelBusy(false);
    setDelWhy("");
  };
  const del = async () => {
    const e = entry();
    if (!lineUp()) return void setDelWhy(noLine());
    const called = entryTitle(e);
    let mine = session;
    setDelBusy(true);
    setDelWhy("");
    let no = t("settings.skills.notDeleted");
    try {
      const a = await vaultSend("secret.delete", { name: e.name }).answer;
      if (a.ok) {
        const read = refreshVault(true);
        if (mine === session) {
          shut();
          mine = session;
          // Gone from the list only once that is read again; the address goes first, so it is never one that is not found.
          props.go("vault", [], { replace: !phone() });
          await read;
        } else toast({ text: t("settings.vaultEntry.deleted", { called }) });
        return;
      }
      no = plainWords(str((a as { reason?: unknown }).reason), no) || no;
    } catch {
      /* said below */
    }
    if (mine !== session) return void toast({ text: t("settings.vaultEntry.notDeleted", { called }), tone: "fault" });
    setDelBusy(false);
    setDelWhy(no);
  };
  const meta = () => (entry().meta ?? {}) as Record<string, unknown>;
  const hosts = () => entryHosts(entry());
  const facts = createMemo(() => entryFacts(entry()));
  const kind = () => syncSaid(KIND_NAMES[entry().kind]);
  // On a page of its own the bar over it says its name: the head says what it is, and whose or which is said once, below.
  const main = () => (phone() ? kind() : entryTitle(entry()));
  const noun = () => (isCard() ? "card" : isLogin() ? "login" : "secret");
  const more = (): MenuLine[] => [
    ...(source() ? [{ value: "source", label: t("settingsInline.vaultEntry.open", { label: source()!.label }), icon: "i-loop" }] : []),
    ...(source() && deletable() ? (["-"] as const) : []),
    ...(deletable() ? [{ value: "delete", label: t("settings.vaultEntry.delete", { noun: noun() }), icon: "i-trash", danger: true }] : []),
  ];
  const act = (v: string) => (v === "delete" ? setSheet("delete") : props.go("vault", ["sources", source()!.id]));
  /** The press beside what is sealed: a new one in its place. */
  const change = () => (
    <Show when={editable()}>
      <Btn class="vt-edit-b" onClick={() => setChanging(entry())}>
        {isLogin() ? t("settings.auth.edit") : t("settings.desktopIntegrationSection.replace")}
      </Btn>
    </Show>
  );
  return (
    <div class="vt-detail" data-detail={entry().name}>
      <header class="vt-head" data-vault="entry-head">
        <EntryMark entry={entry()} size={44} />
        <div class="vt-head-t">
          <h2 class="vt-head-n">{main()}</h2>
          <Show when={main() !== kind()}>
            <p class="vt-head-s">{kind()}</p>
          </Show>
        </div>
        <div class="vt-head-a">
          <Show when={more().length}>
            <Menu label={t("settings.vaultEntry.more", { entryTitle: entryTitle(entry()) })} triggerClass="u-ib vt-more-b" trigger={<Ic i="i-more" class="u-ic" />} items={more()} onSelect={act} align="end" />
          </Show>
          {props.tools}
        </div>
      </header>

      <Show when={conflict()}>
        <section class="vt-strip" data-vault="conflict" aria-label={t("settings.vaultEntry.conflict")}>
          <span class="vt-strip-t">
            <span class="vt-strip-n fault">{t("settings.vaultEntry.conflict")}</span>
            <span class="vt-strip-s">{t("settings.vaultEntry.pillDiffer", { label: source()?.label ?? t("settings.vaultEntry.source") })}</span>
          </span>
          <Btn kind="pri" class="vt-strip-b vt-resolve" onClick={() => setSheet("resolve")}>
            {t("settings.vaultSources.resolve2")}
          </Btn>
        </section>
      </Show>

      <Show when={retakes()}>
        <section class="vt-strip" data-vault="unread" aria-label={syncStateWords(entry())}>
          <span class="vt-strip-t">
            <span class="vt-strip-n fault">{syncStateWords(entry())}</span>
            <span class="vt-strip-s">{t("settings.vaultRetake.syncFrom", { manager: retakenFrom(entry()) })}</span>
          </span>
          <Btn kind="pri" class="vt-strip-b vt-retake" aria-busy={retake.at() ? "true" : undefined} aria-disabled={retake.at() ? "true" : undefined} onClick={() => retake.start(entry())}>
            {t(retake.at() ? "settings.vaultRetake.syncing" : "settings.vaultRetake.syncAgain")}
          </Btn>
        </section>
      </Show>

      <dl class="vt-facts" data-vault="facts">
        <Fact name={t("settings.vaultList.agentsAsk")} end={<CopyBtn text={entry().name} label={t("settings.licenses.copy", { name: entry().name })} />}>
          <Name text={entry().name} />
        </Fact>
        <Show when={isLogin()}>
          <Show when={str(meta().username)}>
            {(user) => (
              <Fact name={t("settings.vaultEntry.username")} end={<CopyBtn text={user()} label={t("settings.vaultEntry.copyUsername")} />}>
                <Address text={user()} />
              </Fact>
            )}
          </Show>
          <Fact name={t("settings.vaultList.password")} end={change()}>
            <Sealed />
          </Fact>
          <Show when={meta().has_totp === true}>
            <Fact name={t("settings.vaultList.oneTimeCode")}>
              <Sealed />
            </Fact>
          </Show>
          <Show when={hosts().length}>
            <Fact name={hosts().length > 1 ? t("settings.vaultEntry.websites") : t("settings.vaultEntry.website")}>{hosts().join(nameComma())}</Fact>
          </Show>
        </Show>
        <Show when={isCard()}>
          <Show when={cardMetaOf(entry().meta)}>
            {(c) => (
              <>
                <Fact name={t("settingsInline.vaultList.card")}>
                  <span class="num">{syncSaid(facts().account)}</span>
                </Fact>
                <Fact name={t("settings.vaultEntry.expires")}>
                  <span class="num">{facts().detail}</span>
                </Fact>
                <Show when={c().cardholder}>
                  <Fact name={t("settings.vaultEntry.cardholder")}>{c().cardholder}</Fact>
                </Show>
              </>
            )}
          </Show>
          <Fact name={t("settings.vaultEntry.numberCvv")} end={change()}>
            <Sealed />
          </Fact>
        </Show>
        <Show when={entry().kind === "totp"}>
          <Show when={str(meta().issuer)}>
            <Fact name={t("settings.vaultEntry.issuer")}>{str(meta().issuer)}</Fact>
          </Show>
          <Show when={str(meta().account)}>
            <Fact name={t("settingsInline.harnesses.account")}>{str(meta().account)}</Fact>
          </Show>
          <Fact name={t("settings.vaultEntry.code")}>
            <span class="num">{t("settings.vaultEntry.digitsEveryS", { digits: Number(meta().digits) || 6, period: Number(meta().period) || 30 })}</span>
          </Fact>
          <Fact name={t("settings.attachPlugin.key")} end={change()}>
            <Sealed />
          </Fact>
        </Show>
        <Show when={!isLogin() && !isCard() && entry().kind !== "totp"}>
          <Show when={customFields(entry()).length}>
            <Fact name={t("settings.vaultEntry.fields")}>
              {customFields(entry())
                .map((f) => f.key)
                .join(nameComma())}
            </Fact>
          </Show>
          <Fact name={t("settings.vaultEntry.value")} end={change()}>
            <Sealed />
          </Fact>
        </Show>
        <AuthorFacts entry={entry()} />
      </dl>

      <Show when={vaultSyncEnabled() && fromManager(entry())}>
        <dl class="vt-facts" data-vault="provenance" aria-label={t("settings.vaultSources.sync")}>
          <Fact name={t("settingsInline.harnesses.source")}>
            <Show
              when={source()}
              fallback={
                <Show when={entry().provider} fallback={t(unread() ? "settings.desktopIntegrationSection.unknown" : "settings.vaultEntry.gone")}>
                  {(p) => (
                    <span class="vt-stat-m">
                      <ManagerGlyph provider={p()} />
                      <span>{PROVIDER_INFO[p()].name}</span>
                    </span>
                  )}
                </Show>
              }
            >
              {(s) => (
                <button type="button" class="vt-stat-b" data-detail-key={`vault:src:${s().id}`} onClick={() => props.go("vault", ["sources", s().id])}>
                  <ManagerGlyph provider={s().provider} />
                  <span class="vt-stat-t">{s().label}</span>
                  <Ic i="i-chev" class="ic s" />
                </button>
              )}
            </Show>
          </Fact>
          <Fact name={t("settings.vaultSources.sync")}>
            <span class={syncStateBad(entry()) ? "fault" : undefined}>{syncStateWords(entry()) || t("settings.pillRouter.synced2")}</span>
            <Show when={!unread()} fallback={<span>{t("settings.vaultEntry.agentsCantUse")}</span>}>
              <span class="num">{syncSaid(lastSyncWords(entry().synced_at, clock()))}</span>
              <span>{syncSaid(loginDirection(source(), entry()))}</span>
            </Show>
          </Fact>
        </dl>
      </Show>

      {/* A synced login follows its source's default: who may use it is drawn once that is known, never guessed. */}
      <Show when={hasGrants(entry()) && (!fromManager(entry()) || !!source() || sourcesIn())}>
        <Show when={accessUnknown(entry(), m.workspace()?.vault_policies)} fallback={<AccessSection entry={entry()} source={source()} />}>
          <dl class="vt-facts" data-vault="access-unknown">
            <Fact name={t("settingsInline.detailParts.access")}>{t("settings.desktopIntegrationSection.unknown")}</Fact>
          </dl>
        </Show>
      </Show>
      <Show when={scope()}>{(owner) => <ScopeSection entry={entry()} owner={owner()} />}</Show>
      <Show when={agentWritesOn() && entry().history_count}>
        <HistorySection entry={entry()} />
      </Show>

      {/* A pull-only synced login is deleted in its manager, never here (the hub refuses it). */}
      <Confirm
        open={sheet() === "delete"}
        title={t("settings.vaultEntry.delete2", { entryTitle: entryTitle(entry()) })}
        lead={lead()}
        ok={t("settings.vaultEntry.delete", { noun: noun() })}
        danger
        busy={delBusy()}
        why={delWhy()}
        onOk={() => void del()}
        onCancel={shut}
      >
        <Show when={isCard() && cardMetaOf(entry().meta)}>
          {(c) => (
            <p class="vt-del-c">
              <CardChip meta={c()} />
            </p>
          )}
        </Show>
      </Confirm>
      <EditLoginSheet entry={changing()?.kind === "password" ? changing() : null} passwordOnly={synced() && loginEdits(source()) === "password"} onClose={() => setChanging(null)} />
      <ReplaceSheet entry={changing() && changing()!.kind !== "password" ? changing() : null} onClose={() => setChanging(null)} />
      <VaultConflictSheet entry={sheet() === "resolve" ? entry() : null} onClose={() => setSheet("")} />
      <retake.Ask />
    </div>
  );
}

/** An entry's own page, on a phone. */
export function VaultEntryPage(props: { name: string; go: GoTo }): JSX.Element {
  // Agents write in the background: opened with what was read before, it is read again, by the app's own doing. (Beside the
  // table the list reads as each is opened, `VaultList`: never twice.)
  if (vaultEntries() === null) void refreshVault();
  else if (agentWritesOn()) void refreshVault(true, { passive: true });
  const entry = createMemo(() => (vaultEntries() ?? []).find((e) => e.name === props.name) ?? null);
  const away = useLineAway();
  return (
    <LPage label={props.name} wide>
      <div class="vt-col">
        <Show when={entry()} fallback={<Show when={vaultEntries() !== null} fallback={<Show when={away()}>{<HubAway />}</Show>}>{<LEmpty text={notFound()} />}</Show>}>
          {(e) => <EntryDetail entry={e()} go={props.go} />}
        </Show>
      </div>
    </LPage>
  );
}
