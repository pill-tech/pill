// Requests: the New senders rule, who is waiting, and who is pre-approved (R3,
// restyled in place with every shipped control). A waiting sender's messages
// are shown as they came; an attachment is held behind a visible warning and is
// never fetched or shown until the owner asks for it. A group is told apart from
// a person by its icon and its line ("Telegram group, 4 people"), and is never
// named by one member's number (R5). The answer is one filled button that names
// the choice; on a phone it stands in one foot with Where it runs and Block.

import { For, Match, Show, Switch, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Switch as Toggle } from "@ui-sdk/solid/switch";
import type { Row } from "@pill/sync";
import { Ic, str } from "../ui";
import { phone } from "../route";
import { PhoneFoot } from "../kit/PhoneFoot";
import { onHubSwitch } from "../shell/hubSwitch";
import { hasFeature } from "../features";
import { Sheet } from "../kit/Sheet";
import { current, refocus, refocusOnceGone, useAs } from "./Assistant";
import type { Ctx } from "./Assistant";
import { act, auditOf, heldBlob, readAttachment } from "./data";
import type { AssistantData } from "./data";
import { SaidWith, marked } from "../asks/saidWith";
import { contentLang } from "../i18n/contentLang";
import { BUNDLE_OPTIONS, EXPIRY_OPTIONS, HANDLE_FIELD, POLICY_MODES, TIER_NAME, accessArg, capsOf, capsSaver, handleRefusal, hm, left, minutesOf, modeName, normalHandle, privacyNote, seedFineTune, targetGone, targetWords, tierOf, when } from "./logic";
import type { CapKey, CapValue, Caps, CapsSaver, Choice, Tier, UnknownMode } from "./logic";
import { AccessChoice, Badge, DoNow, PLACES_WORDS, Pending, Pic, Sel, WhereItRuns, approveWord, expiryWord, groupLine, heldButton, heldWarning, nameShown, noHandleWords, partWordOf, placesReady, preapprovedLine, say, sayWithUndo, useLive } from "./parts";
import { shownAddress } from "../settings/channelPlugins";
import { openSystem } from "../settings/Settings";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/assistant";
import { GROUP_MEMBER_NAME_MOST, sameHandle, waitingGroupPeople as groupPeople } from "../chat/group";
import { sentenceGap } from "../i18n/join";
import { GROUP_CHAT } from "../chat/names";

export const SENDERS = "new-senders";

export function requestsFirst(d: AssistantData): string | null {
  return str(d.requests()[0]?.id) || str(d.preapprovals()[0]?.id) || SENDERS;
}

const isGroup = (r: Row) => (r.conversation as Row | undefined)?.kind === "group";
/** A group's own name, as its line gave it: never whoever wrote first in it. */
const groupOwnName = (r: Row) => str((r.conversation as Row | undefined)?.name).trim();
/** A sender with no name, writing from a provider's opaque id (Telegram's numeric ids, WhatsApp's `user:…`): never the id. */
const NO_NAME = (): string => t("assistant.req.someone");
/** A request's name: a group's own title (else "Group chat", never a member's number or whoever wrote first), else who wrote. */
/** A request's sender (or group) by name, as its page and the phone's bar say it. */
export const who = (r: Row) => nameShown(isGroup(r) ? groupOwnName(r) : str(r.name), isGroup(r), shownAddress(r.from as Row | undefined)) || NO_NAME();
/**
 * How many are in a group a request waits from, as the hub will keep them once it is approved: who wrote and everyone
 * the line named, each once, never the line's own number. None while none is known.
 */
const peopleIn = (r: Row, line: Row | undefined) => groupPeople(r, line) || null;
const held = (r: Row) => (r.held as Row[] | undefined) ?? [];
/** A request's snippet: its last message, or what it carries. */
function snippet(r: Row): string {
  const last = held(r)[held(r).length - 1];
  if (!last) return "";
  if (str(last.text)) return str(last.text);
  const part = (last.parts as Row[] | undefined)?.[0];
  return part ? partWord(str(part.kind)) : "";
}
const partWord = (kind: string) => {
  const w = partWordOf(kind);
  return w[0]!.toUpperCase() + w.slice(1);
};
/** A pre-approved person by name, as their page and the phone's bar say it. */
export const preName = (p: Row) => str(p.name_hint) || str((p.handle as Row | undefined)?.address);
/** Who is reached already at what a request waits from on its line (a group's key, else who wrote): one left waiting from
 * before the handle was theirs. Approved, it goes to them, never to someone new. */
const holderOf = (contacts: Row[], r: Row): Row | undefined => {
  const at = isGroup(r) ? str((r.conversation as Row).key) : str((r.from as Row | undefined)?.address);
  return at ? contacts.find((c) => ((c.addresses as Row[] | undefined) ?? []).some((a) => str(a.channel) === str(r.line) && sameHandle(str(a.address), at))) : undefined;
};
/**
 * Who a person who is waiting may be: a pre-approval of their name alone, of a plain handle (one kept with no kind)
 * written as theirs, or of the very handle they wrote from (by SMS, or while where it runs is gone), a username being
 * the one the channel vouched for. One with any other handle is that handle's owner's, and one by name alone is no one's
 * who gives another name, though the request still names it from before it was changed: none. Nor one Not them was said
 * of, unless that was of an SMS alone, they have written by more since, and its handle is theirs. As the hub's `match_stands`.
 */
const claimOf = (d: AssistantData, r: Row): Row | undefined => {
  const p = r.maybe && !r.match_dismissed ? d.preapprovals().find((x) => str(x.id) === str(r.maybe)) : undefined;
  const h = p?.handle as Row | undefined;
  const from = r.from as Row | undefined;
  const theirs = () => sameHandle(str(h!.address), str(from?.address)) && (str(h!.kind) === "handle" || str(h!.kind) === str(from?.kind));
  const vouched = () => str(h!.kind) === "username" && !!str(r.from_handle) && plainName(h!.address) === plainName(r.from_handle);
  const hint = spelled(p?.name_hint);
  const named = () => !!hint && hint === spelled(r.name);
  const has = (ids: unknown) => ((ids as unknown[] | undefined) ?? []).some((x) => str(x) === str(p?.id));
  const said = has(r.not_them) && (!h || has(r.not_them_proven) || held(r).every((m) => str(m.transport) === "basic"));
  return !said && (h ? theirs() || vouched() : named()) ? p : undefined;
};
/** A name as the hub compares two: the space around it and the case of A to Z aside, no other letter's. */
const spelled = (v: unknown) => str(v).trim().replace(/[A-Z]/g, (c) => c.toLowerCase());
const plainName = (v: unknown) => str(v).trim().replace(/^@/, "").toLowerCase();
/** What a sender writes from, in words: two people may have the same handle, one as a username and one as an ID. */
const KIND_WORDS: Record<string, string> = { get phone() { return t("assistant.kind.phone"); }, get email() { return t("assistant.kind.email"); }, get username() { return t("assistant.kind.username"); }, get user_id() { return t("assistant.kind.account"); }, get device() { return t("assistant.kind.device"); } };
const kindOf = (r: Row) => KIND_WORDS[str((r.from as Row | undefined)?.kind)] ?? t("assistant.kind.handle");

export function RequestsList(): JSX.Element {
  const ctx = useAs();
  const policy = () => ((ctx.d.workspace()?.assistant as Row | undefined)?.unknown ?? {}) as Row;
  const via = () => ctx.label(str(policy().owner_line) || str((ctx.owner()?.addresses as Row[] | undefined)?.[0]?.channel));
  return (
    <>
      <button type="button" class="ait apol" data-id={SENDERS} aria-current={current(ctx, SENDERS)} onClick={() => ctx.pick("requests", SENDERS)}>
        <Ic i="i-shield" class="ic" />
        <span class="al1">{t("assistant.newSenders")}</span>
        <span class="al2">
          {modeName(policy().mode)}
          {(str(policy().mode) || "notify_owner_line") === "notify_owner_line" && via() ? ` ${t("assistant.req.via", { channel: via() })}` : ""}
        </span>
        <Ic i="i-chev" class="ic achv" />
      </button>
      <div class="alg">
        <h2 class="alab">
          {t("assistant.req.waiting")}<span class="rc num">{ctx.d.requests().length}</span>
        </h2>
        <Show when={ctx.d.requests().length > 0} fallback={<p class="aempty"><bdi>{t("assistant.req.noWaiting")}</bdi></p>}>
          <ul>
            <For each={ctx.d.requests()} keyed={(r) => str(r.id)}>
              {(r) => (
                <li>
                  <button type="button" class="ait" data-id={str(r().id)} aria-current={current(ctx, str(r().id))} onClick={() => ctx.pick("requests", str(r().id))}>
                    <Pic name={str(r().name)} group={isGroup(r())} />
                    <span class="al1">
                      <span class="anm" dir="auto">{who(r())}</span>
                    </span>
                    <span class="aat num"><bdi>{when(Number(r().last_seen))}</bdi></span>
                    <span class="al2" dir="auto">{snippet(r())}</span>
                    <Show when={isGroup(r())}>
                      <span class="al3">
                        <span>{groupLine(ctx.label(str(r().line)), peopleIn(r(), ctx.line(str(r().line))))}</span>
                      </span>
                    </Show>
                    {/* No match, as on its page, once someone has the handle: it is theirs. `keyed`: one gone is never read again. */}
                    <Show keyed when={holderOf(ctx.d.contacts(), r()) ? undefined : claimOf(ctx.d, r())}>
                      {(p) => (
                        <span class="al3">
                          <Badge kind="claim" icon="i-shield">
                            {t("assistant.req.couldBe", { name: preName(p) })}
                          </Badge>
                          {/* Two people may have a plain handle: what each writes from is what tells their rows apart. */}
                          <Show when={str((p.handle as Row | undefined)?.kind) === "handle"}>
                            <span>{t("assistant.req.from", { kind: kindOf(r()) })}</span>
                          </Show>
                        </span>
                      )}
                    </Show>
                  </button>
                </li>
              )}
            </For>
          </ul>
        </Show>
      </div>
      <div class="alg">
        <h2 class="alab">
          {t("assistant.preapproved")}<span class="rc num">{ctx.d.preapprovals().length}</span>
        </h2>
        <Show when={ctx.d.preapprovals().length > 0} fallback={<p class="aempty"><bdi>{t("assistant.req.noOne")}</bdi></p>}>
          <ul>
            <For each={ctx.d.preapprovals()} keyed={(p) => str(p.id)}>
              {(p) => (
                <li>
                  <button type="button" class="ait" data-id={str(p().id)} aria-current={current(ctx, str(p().id))} onClick={() => ctx.pick("requests", str(p().id))}>
                    <Pic name={str(p().name_hint)} />
                    <span class="al1">
                      <span class="anm">{preName(p())}</span>
                    </span>
                    <span class="aat num"><bdi>{left(Number(p().expires_at) || null)}</bdi></span>
                    <span class="al2">
                      {ctx.label(str(p().line))}
                      {p().handle ? (str(p().name_hint) && shownAddress(p().handle as Row) ? `, ${shownAddress(p().handle as Row)}` : "") : t("assistant.req.nameOnly")}
                    </span>
                  </button>
                </li>
              )}
            </For>
          </ul>
        </Show>
      </div>
    </>
  );
}

export function RequestsDetail(props: { sel: string }): JSX.Element {
  const ctx = useAs();
  const r = createMemo(() => ctx.d.requests().find((x) => str(x.id) === props.sel));
  const p = createMemo(() => ctx.d.preapprovals().find((x) => str(x.id) === props.sel));
  /** The request its page reads, kept as it last was once it has left Waiting: an answer still to come (Reply once) reads
   * its name then, and a row gone would throw. */
  const shown = createMemo<Row | undefined>((was) => r() ?? was);
  return (
    <Switch fallback={<Senders />}>
      <Match when={r()}>
        <Request r={shown()!} />
      </Match>
      <Match when={p()}>{(row) => <Preapproved p={row()} />}</Match>
    </Switch>
  );
}

// -------------------------------------------------------------- a request

/** The access a request will be approved with, kept while the owner chooses. */
interface Draft {
  tier: Choice;
  caps: Caps;
  runs: string | null;
}

/** A button is off while the hub is asked, which drops the focus it had: back to it if it is still there, else to the
 * page's heading. Never from what took the focus meanwhile. */
function focusBack(pressed: HTMLElement | null): void {
  if (!pressed || pressed === document.body) return;
  requestAnimationFrame(() =>
    requestAnimationFrame(() => {
      if (!pressed.isConnected) return refocus(null, true);
      if (!document.activeElement || document.activeElement === document.body) pressed.focus({ preventScroll: true });
    }),
  );
}

function Request(props: { r: Row }): JSX.Element {
  const ctx = useAs();
  const holder = createMemo(() => holderOf(ctx.d.contacts(), props.r));
  const holderTier = () => tierOf(holder());
  const holderName = () => (holderTier() === "owner" ? t("assistant.w.you") : str(holder()?.name));
  /** You, for what you sent yourself: never a group, which is its own contact. */
  const holderIsYou = () => holderTier() === "owner" && !isGroup(props.r);
  /** Held for coming by SMS: anyone can send one in someone's name. */
  const smsHeld = () => held(props.r).filter((m) => m.transport === "basic").length;
  const bySms = () => smsHeld() > 0;
  const several = () => held(props.r).length > 1;
  const came = () => (!several() ? t("assistant.req.came.one") : smsHeld() === held(props.r).length ? t("assistant.req.came.all") : t("assistant.req.came.some"));
  /** A holder with no access yet gets it here, so where they run is asked when there is no safe default to give. */
  const holderNeedsPlace = () => !!holder() && holderTier() !== "owner" && !holder()!.access && !ctx.safe();
  const claim = () => (holder() ? undefined : claimOf(ctx.d, props.r));
  /** The match as the banner reads it: the last there was, while there is none. One gone while its page is open (revoked,
   * given another handle, the sender someone's since) is read there once more as the banner goes: `undefined` would throw
   * and the page would stop. */
  const matched = createMemo<Row | undefined>((was) => claim() ?? was);
  // Read-only on the safest place, always: a name alone is a claim anyone can make, so a pre-approval it may match
  // lends Approve nothing. "Yes, it's …" gives the pre-approval's own access instead (`confirm_preapproval`), and says so.
  const start = (): Draft => ({ tier: "read_only", caps: capsOf("read_only"), runs: ctx.safe() });
  const [draft, setDraft] = createSignal<Draft>(untrack(start));
  const [replying, setReplying] = createSignal(false);
  const [reply, setReply] = createSignal("");
  const [sending, setSending] = createSignal(false);
  /** The match Not them was just said of, on this request: another found since is shown. `heard`: the hub took it. Until
   * then the match stays, so one refused never took the button pressed, and the focus on it, away. */
  const NO_ONE = { of: "", heard: false };
  const [notThem, setNotThem] = createSignal(NO_ONE, { ownedWrite: true });
  const matchKey = () => `${id()} ${str(claim()?.id)}`;
  const shown = () => !!claim() && !(notThem().heard && notThem().of === matchKey());
  // Once it is gone the hub's word is what counts: offered again (they wrote from the handle itself), it is shown.
  createEffect(
    () => !claim(),
    (gone) => void (gone && setNotThem(NO_ONE)),
  );
  /** Why it was refused, said by what was pressed: in Could be for its Yes and Not them, else at the foot. */
  const [fault, setFault] = createSignal({ text: "", flag: false });
  const setWhy = (text: string, flag = false) => void setFault({ text, flag });
  const why = (flag: boolean) => ((fault().flag && shown()) === flag ? fault().text : "");
  const [busy, setBusy] = createSignal(false);
  const id = () => str(props.r.id);
  const name = () => who(props.r);
  /** `name` inside a sentence: "Blocked someone new", never "Blocked Someone new". */
  const nameIn = () => (name() === NO_NAME() ? NO_NAME().toLowerCase() : name());
  const first = () => (isGroup(props.r) ? who(props.r) : str(props.r.name) ? str(props.r.name).split(" ")[0]! : "them");
  // A group is named as it is approved: its own name to start, never one of its people's.
  const [groupNamed, setGroupNamed] = createSignal(untrack(() => groupOwnName(props.r)));
  // Places, as Where it runs reads them: until the workspace is read they are loading, and nothing can be approved.
  const placesLoading = () => !ctx.d.workspace();
  const ready = () => placesReady(ctx.groups(), placesLoading());
  const setTier = (t: Choice) => void setDraft((d) => ({ ...d, tier: t, caps: t === "custom" ? seedFineTune(d.tier, d.caps) : capsOf(t) }));
  const setCap = (k: CapKey, v: CapValue) => void setDraft((d) => ({ ...d, caps: { ...d.caps, [k]: v } }));
  /**
   * The request leaves Waiting: what was done is said with Undo, which takes the focus. Whom it names is read before the
   * hub is asked, as it was when pressed. `here`: it is still what is open (`ctx.stay`); if not, what was done is said
   * and nothing closes. The focus then moves only if it is on nothing once `request` has gone, as when its row had it:
   * to the list's first row where the list is shown on its own, else to the heading of the page that is open.
   */
  const leave = (here: boolean, request: string, text: string, entry: string | undefined) => {
    if (!here) return say(text, entry), refocusOnceGone(() => ctx.d.requests().some((r) => str(r.id) === request));
    ctx.pick("requests", null);
    sayWithUndo(text, entry, () => refocus());
  };
  /** The messages shown here, for the hub to release no other: one that comes meanwhile, which anyone may have sent, waits.
   * None named for a group, whose people are all let in, nor on a hub that releases them all whatever is named. */
  const shownIds = () => (isGroup(props.r) || !hasFeature("owner_sms_policy") ? [] : held(props.r).map((m) => str(m.id)));
  /** The plain handle (one kept with no kind) that a pre-approval matches this sender by, as it was given; "" for any other. */
  const claimPlain = () => {
    const h = claim()?.handle as Row | undefined;
    return str(h?.kind) === "handle" ? str(h?.address) : "";
  };
  /** The handle a pre-approval names them by, where neither a plain one's facts nor an SMS's words say it. The very one
   * they wrote from is "this phone number": the page's head says it, and the hub may keep the two written apart. */
  const claimHandle = () => {
    const at = claimPlain() || bySms() ? "" : shownAddress(matched()?.handle as Row | undefined);
    return at && sameHandle(at, str((props.r.from as Row | undefined)?.address)) ? t("assistant.req.thisKind", { kind: kindOf(props.r) }) : at;
  };
  /** Where a pre-approval runs whoever is confirmed as them, in words; "" when Places names it no more. */
  const claimRuns = () => targetWords(str(claim()?.runs_at), ctx.groups(), ctx.d.places(), ctx.d.nodes(), ctx.localNode());
  /** That place is gone, so nothing would answer them there: another is chosen before Yes. Not said until the machines
   * and places are all read. */
  const claimGone = () => targetGone(str(claim()?.runs_at), ctx.groups(), ctx.d.places(), ctx.d.nodes());
  const claimUnread = () => placesLoading() || (claimGone() && !ctx.d.placesRead());
  const claimLost = () => claimGone() && !claimUnread();
  const [moved, setMoved] = createSignal({ of: "", to: "" });
  /** The place chosen instead, for the match shown. */
  const movedTo = () => (moved().of === matchKey() && !targetGone(moved().to, ctx.groups(), ctx.d.places(), ctx.d.nodes()) ? moved().to : "");
  /** `confirm`: as the pre-approved person, who gets the pre-approval's own access and place (or the one chosen where its
   * own is gone), never the ones chosen below: the hub ignores that access, and that place is not sent. */
  const approve = async (confirm = false) => {
    const dr = draft();
    // Confirmed, they are who was pre-approved: by that name where the line gave none, as one let in unasked is named.
    const pre = confirm ? claim() : undefined;
    if (!ready() || (confirm && (!pre || claimUnread()))) return;
    const to = pre && claimLost() ? movedTo() : "";
    if (pre ? claimLost() && !to : !dr.runs) return setWhy(PLACES_WORDS.unset, confirm);
    const pressed = document.activeElement as HTMLElement | null;
    setBusy(true);
    setWhy("");
    const request = id();
    const named = isGroup(props.r) ? groupNamed().trim() : pre && !str(props.r.name) ? str(pre.name_hint) : "";
    const whom = named || name();
    const here = ctx.stay();
    const tier = pre ? (str(pre.tier) as Tier) : dr.tier;
    const messages = shownIds();
    // In one step, so Undo takes it all back. A hub from before that drops the place: there the pre-approval itself is
    // moved first, and confirmed where it runs now.
    if (pre && to && !hasFeature("preapproval_new_place")) {
      const put = await act("assistant.contact.update_preapproval", { preapproval: str(pre.id), runs_at: to });
      if (!put.ok) return setBusy(false), setWhy(put.reason, true), focusBack(pressed);
    }
    const out = await act("assistant.contact.approve", { request, access: accessArg(dr.tier, dr.caps), ...((pre ? to : dr.runs) ? { runs_at: pre ? to : dr.runs } : {}), ...(named ? { name: named } : {}), ...(pre ? { confirm_preapproval: true, preapproval: str(pre.id) } : {}), ...(messages.length ? { messages } : {}) });
    setBusy(false);
    if (!out.ok) return setWhy(out.reason, confirm), focusBack(pressed);
    leave(here(), request, t("assistant.req.approvedAs", { name: whom, tier: TIER_NAME[tier] }), auditOf(out));
  };
  /** Several of a person's, some by SMS: each may be someone else's, so each is added by itself, or all shown. */
  const oneByOne = () => !!holder() && bySms() && !isGroup(props.r) && several() && holderTier() !== "blocked" && hasFeature("owner_sms_policy");
  const addWord = () => !oneByOne() ? t("assistant.req.addTo", { name: holderName() }) : held(props.r).length === 2 ? t("assistant.req.addBothTo", { name: holderName() }) : t("assistant.req.addAllTo", { n: held(props.r).length, name: holderName() });
  /** Adding the last of a contact's held SMS lets in their later ones too, until it is turned off on their page. */
  const letsMoreIn = () => (holder()?.access as Row | undefined)?.sms !== true;
  // Into whoever holds the handle: they keep their own access, and the safest is what one with none gets. Only what is
  // shown here is added (or `one` of it): a message that comes meanwhile, which anyone may have sent, waits.
  const addToHolder = async (one?: string) => {
    const into = holder();
    if (!into) return;
    const messages = one ? [one] : shownIds();
    const stays = !!one && several();
    const runs = draft().runs;
    if (holderNeedsPlace() && !runs) return void setWhy(PLACES_WORDS.unset);
    const whom = holderName();
    const request = id();
    const here = ctx.stay();
    setBusy(true);
    setWhy("");
    const out = await act("assistant.contact.approve", { request, contact: str(into.id), access: accessArg("read_only", null), ...(runs ? { runs_at: runs } : {}), ...(messages.length ? { messages } : {}) });
    setBusy(false);
    if (!out.ok) return void setWhy(out.reason);
    const added = t("assistant.req.addedTo", { name: whom });
    if (!stays) return leave(here(), request, added, auditOf(out));
    // The rest still waits, so the request and its row stay: once something else is open, no row goes and no focus with it.
    if (here()) sayWithUndo(added, auditOf(out), () => refocus());
    else say(added, auditOf(out));
  };
  const block = async () => {
    const whom = nameIn();
    const request = id();
    const here = ctx.stay();
    const out = await act("assistant.contact.block", { request });
    if (!out.ok) return void setWhy(out.reason);
    leave(here(), request, t("assistant.approved.blocked", { name: whom }), auditOf(out));
  };
  /** Said of the one shown: the hub refuses it if the match is another by then, which is shown with why. */
  const dismiss = async () => {
    const pre = claim();
    if (!pre || busy()) return;
    const no = matchKey();
    const pressed = document.activeElement as HTMLElement | null;
    setNotThem({ of: no, heard: false });
    setBusy(true);
    setWhy("");
    const out = await act("assistant.request.dismiss_match", { request: id(), preapproval: str(pre.id) });
    setNotThem((was) => (was.of !== no ? was : out.ok ? { of: no, heard: true } : NO_ONE));
    setBusy(false);
    if (!out.ok) setWhy(out.reason, true);
    focusBack(pressed);
  };
  const sendOnce = async () => {
    const text = reply().trim();
    if (!text || sending()) return;
    setSending(true);
    const out = await act("assistant.request.reply_once", { request: id(), text });
    setSending(false);
    if (!out.ok) return void setWhy(out.reason);
    setReplying(false);
    setReply("");
    say(t("assistant.req.sentOnce", { name: nameIn() }));
  };
  /** Where they wrote from, as it may be shown: never a provider's opaque id. */
  const from = () => shownAddress(props.r.from as Row | undefined);
  /** With no name, the phone's bar is where they wrote from, cut to one line: past 20 characters it is said whole under it. */
  const under = () => phone() && !str(props.r.name) && !isGroup(props.r) && (from() ?? "").length > 20;
  const replyField = (sheet: boolean) => (
    <>
      <label class={sheet ? "afl" : "u-sr"} for={`ro-${id()}`}>
        {t("assistant.req.replyOnce")}
      </label>
      <textarea id={`ro-${id()}`} class="ainp" rows={3} aria-describedby={`ro-${id()}-h`} value={reply()} onInput={(e) => setReply(e.currentTarget.value)} />
      <span class="aq" id={`ro-${id()}-h`}>
        <bdi>{t("assistant.req.staysWaiting")}</bdi>
      </span>
    </>
  );
  const sendButton = () => (
    <button type="submit" form={`rof-${id()}`} class="btn pri" disabled={!reply().trim() || sending()}>
      <Ic i="i-send" class="ic" />
      {sending() ? t("assistant.req.sending") : t("assistant.req.sendOnce")}
    </button>
  );
  const submitReply = (e: SubmitEvent) => {
    e.preventDefault();
    void sendOnce();
  };
  /** Where it runs: asked unless someone already holds the handle and has a place. On a phone, a row of the foot. */
  const place = (row: boolean) => (
    <WhereItRuns
      name={`place-${id()}`}
      value={draft().runs}
      groups={ctx.groups()}
      loading={placesLoading()}
      unread={!ctx.d.placesRead()}
      row={row}
      onPick={(v) => void (setDraft((d) => ({ ...d, runs: v })), setWhy(""))}
    />
  );
  /** More than Read only takes their later SMS as theirs too: said right over Approve, which on a phone is pinned over
   * the page, so it is never pressed with this out of sight. */
  const smsNoted = () => !holder() && bySms() && !isGroup(props.r) && draft().tier !== "read_only";
  const smsNote = () => (
    <Show when={smsNoted()}>
      <p class="aq" id={`asmn-${id()}`} data-note="sms"><bdi>{t("assistant.req.smsApprove", { came: came() })}</bdi></p>
    </Show>
  );
  const approveButton = () => (
    <Show when={!holder()}>
      <button type="button" class="btn pri" data-act="approve" aria-describedby={smsNoted() ? `asmn-${id()}` : undefined} disabled={busy() || !ready()} onClick={() => void approve()}>
        {approveWord(draft().tier)}
      </button>
    </Show>
  );
  return (
    <>
      <div class="adh">
        <Pic name={str(props.r.name)} group={isGroup(props.r)} size="xl" />
        <div>
          <h2 tabindex="-1"><bdi>{name()}</bdi></h2>
          <div class="ameta">
            <Show when={under()}>
              <span class="afrom"><bdi>{from()}</bdi></span>
            </Show>
            <Show when={isGroup(props.r)} fallback={<span>{ctx.label(str(props.r.line))}</span>}>
              <span>{groupLine(ctx.label(str(props.r.line)), peopleIn(props.r, ctx.line(str(props.r.line))))}</span>
            </Show>
            {/* A plain handle is said in the banner under this, with its kind: never bare here as well. */}
            <Show when={str(props.r.name) && !isGroup(props.r) && from() && !(claimPlain() && shown())}>
              <span><bdi>{from()}</bdi></span>
            </Show>
            <span class="num"><bdi>{when(Number(props.r.last_seen))}</bdi></span>
          </div>
        </div>
      </div>
      <Show when={shown()}>
        <div class="ads">
          <div class="aflag" role="group" aria-label={t("assistant.req.couldBe", { name: preName(matched()!) })}>
            <Ic i="i-shield" class="ic" />
            <div>
              <b>{t("assistant.req.couldBeEnd", { name: preName(matched()!) })}</b>{sentenceGap()}
              <Show when={!matched()!.handle}>{t("assistant.req.byNameOnly")}{sentenceGap()}</Show>
              <Show when={claimHandle()}><SaidWith said={t("assistant.req.byHandle", { handle: marked(0, claimHandle()) })} draw={[(x) => <bdi>{x}</bdi>]} />{sentenceGap()}</Show>
              <Show when={matched()!.handle && bySms()}>{t("assistant.req.smsTheirs", { came: came() })}{sentenceGap()}</Show>
              {t(bySms() && str(matched()!.tier) !== "read_only" ? "assistant.req.yesGivesSms" : "assistant.req.yesGives", { tier: TIER_NAME[str(matched()!.tier) as Tier] })}
              {/* Last, over the control that answers it: gone once another is chosen, and no other word moves. */}
              <Show when={claimLost() && !movedTo()}>
                {sentenceGap()}
                <Show when={claimRuns()} fallback={t("assistant.req.placeGone")}><SaidWith said={t("assistant.req.placeGoneAt", { place: marked(0, claimRuns()) })} draw={[(x) => <bdi>{x}</bdi>]} /></Show>
              </Show>
              <Show when={claimPlain() || !claimUnread()}>
                <dl>
                  <Show when={claimPlain()}>
                    <div>
                      <dt>{t("assistant.req.from", { kind: kindOf(props.r) })}</dt>
                      <dd><bdi>{from() || claimPlain()}</bdi></dd>
                    </div>
                    <div>
                      <dt>{t("assistant.req.youPre")}</dt>
                      <dd><bdi>{claimPlain()}</bdi>, <span>{t("assistant.req.kindMissing")}</span></dd>
                    </div>
                  </Show>
                  {/* The pre-approval's own place, said as Yes's: Where it runs, below, is Approve's. */}
                  <Show when={!claimUnread()}>
                    <div>
                      <dt>{t("assistant.req.ifYesRuns")}</dt>
                      <dd>
                        <Show when={claimLost()} fallback={<bdi>{claimRuns()}</bdi>}>
                          <Show
                            when={ready()}
                            fallback={
                              <button type="button" class="btn" onClick={() => openSystem(t("assistant.places"))}>
                                {PLACES_WORDS.add}
                                <Ic i="i-open" class="ic" />
                              </button>
                            }
                          >
                            <Sel
                              value={movedTo()}
                              options={[]}
                              groups={ctx.groups().map((g) => ({ label: g.name, options: g.items.map((t) => ({ value: t.value, name: t.full })) }))}
                              placeholder={movedTo() ? undefined : PLACES_WORDS.another}
                              fault
                              label={t("assistant.req.ifYesRuns")}
                              disabled={busy()}
                              onChange={(v) => void (setMoved({ of: matchKey(), to: v }), setWhy(""))}
                            />
                          </Show>
                        </Show>
                      </dd>
                    </div>
                  </Show>
                </dl>
              </Show>
              <div class="aacts">
                <button type="button" class="btn" disabled={busy() || !ready() || claimUnread() || (claimLost() && !movedTo())} onClick={() => void approve(true)}>
                  {t("assistant.req.yesIts", { name: preName(matched()!) })}
                </button>
                <button type="button" class="btn" disabled={busy()} onClick={() => void dismiss()}>
                  {t("assistant.req.notThem")}
                </button>
              </div>
              <Show when={why(true)}>
                <p class="aerr" role="alert">
                  {why(true)}
                </p>
              </Show>
            </div>
          </div>
        </div>
      </Show>
      <Show when={holder()}>
        <div class="ads" data-sec="holder">
          <div class="aflag">
            <Ic i="i-shield" class="ic" />
            <Switch>
              <Match when={holderIsYou()}>
                <div>
                  <Show
                    when={bySms()}
                    fallback={
                      <>
                        <b>{t("assistant.req.yours", { channel: ctx.label(str(props.r.line)) })}</b>{sentenceGap()}{t("assistant.req.yoursGoes")}
                      </>
                    }
                  >
                    <b>{t("assistant.req.smsYours", { came: came() })}</b>{sentenceGap()}{t(several() ? "assistant.req.onlyYours" : "assistant.req.ifYours")}
                  </Show>
                  <div class="aacts">
                    <button type="button" class={{ btn: true, pri: !oneByOne() }} data-act="add-to" disabled={busy()} onClick={() => void addToHolder()}>
                      {addWord()}
                    </button>
                  </div>
                </div>
              </Match>
              <Match when={holderTier() === "owner"}>
                <div>
                  <b>{t("assistant.req.groupShares", { channel: ctx.label(str(props.r.line)) })}</b>{sentenceGap()}{t("assistant.req.groupNotYou")}
                </div>
              </Match>
              <Match when={holderTier() === "blocked"}>
                <div>
                  <b>{t("assistant.req.isBlocked", { name: holderName() })}</b>{sentenceGap()}{t(isGroup(props.r) ? "assistant.req.groupTheirs" : "assistant.req.handleTheirs", { channel: ctx.label(str(props.r.line)) })}
                </div>
              </Match>
              <Match when={true}>
                <div>
                  <Show
                    when={bySms() && !isGroup(props.r)}
                    fallback={
                      <>
                        <b>{t("assistant.req.already", { name: holderName() })}</b>{sentenceGap()}{t(isGroup(props.r) ? "assistant.req.groupSaved" : "assistant.req.handleSaved", { channel: ctx.label(str(props.r.line)) })}
                      </>
                    }
                  >
                    <b>{t("assistant.req.smsHolder", { came: came(), name: holderName() })}</b>{sentenceGap()}{t(several() ? "assistant.req.onlyTheirs" : "assistant.req.ifTheirs")}
                    <Show when={letsMoreIn()}>{sentenceGap()}{!several() ? t("assistant.req.addsIt") : held(props.r).length === 2 ? t("assistant.req.addsBoth") : t("assistant.req.addsAll", { n: held(props.r).length })}</Show>
                  </Show>
                  <div class="aacts">
                    <button type="button" class={{ btn: true, pri: !oneByOne() }} data-act="add-to" disabled={busy()} onClick={() => void addToHolder()}>
                      {addWord()}
                    </button>
                  </div>
                </div>
              </Match>
            </Switch>
          </div>
        </div>
      </Show>
      <div class="ads" data-sec="held">
        <h3 class="u-sr">{t("assistant.req.theyWrote")}</h3>
        <div class={{ amsgs: true, aone: oneByOne() }}>
          <For each={held(props.r)} keyed={(m) => str(m.id)}>
            {(m) => (
              <>
                <div class="amsg">
                  <Show when={str(m().text)}>
                    <p class="abub" lang={contentLang(str(m().text))}>{str(m().text)}</p>
                  </Show>
                  <For each={(m().parts as Row[] | undefined) ?? []} keyed={false}>
                    {(part, i) => <Held request={id()} message={str(m().id)} index={i} part={part()} />}
                  </For>
                </div>
                <Show when={oneByOne()}>
                  <button type="button" class="btn" data-act="add-one" disabled={busy()} aria-label={t("assistant.req.addWhat", { name: holderName(), text: str(m().text) || t("assistant.req.thisMessage") })} onClick={() => void addToHolder(str(m().id))}>
                    <Ic i="i-plus" class="ic" />
                                        {t("assistant.add")}
                  </button>
                </Show>
              </>
            )}
          </For>
          <For each={(props.r.replied_once as Row[] | undefined) ?? []} keyed={false}>
            {(o) => <p class="abub out" lang={contentLang(str(o().text))}>{str(o().text)}</p>}
          </For>
        </div>
      </div>
      {/* Someone holds the handle: approving as someone new is refused, so only adding to them is offered. */}
      <Show when={!holder() && isGroup(props.r)}>
        <div class="ads" data-sec="name">
          <label class="afld">
            <span>{t("assistant.req.groupName")}</span>
            <input class="ainp" name="group-name" type="text" autocomplete="off" maxlength={GROUP_MEMBER_NAME_MOST} placeholder={groupOwnName(props.r) || GROUP_CHAT()} value={groupNamed()} onInput={(e) => setGroupNamed(e.currentTarget.value)} />
          </label>
        </div>
      </Show>
      <Show when={!holder()}>
        <div class="ads" data-sec="access">
          <h3>{t("assistant.access")}</h3>
          <AccessChoice name={`tier-${id()}`} tier={draft().tier} caps={draft().caps} who={first()} onTier={setTier} onCap={setCap} />
        </div>
      </Show>
      <Show when={(!holder() || holderNeedsPlace()) && !phone()}>
        <div class="ads" data-sec="place">
          {place(false)}
        </div>
      </Show>
      <div class="ads" data-sec="answer">
        <Show
          when={phone()}
          fallback={
            <>
              {smsNote()}
              <div class="aacts">
                {approveButton()}
                <button type="button" class="btn" aria-expanded={replying() ? "true" : "false"} aria-controls={`rof-${id()}`} onClick={() => setReplying(!replying())}>
                  {t("assistant.req.replyOnce")}
                </button>
                <DoNow label={t("assistant.block")} onAct={block} />
              </div>
              <Show when={replying()}>
                <form class="arpo" id={`rof-${id()}`} onSubmit={submitReply}>
                  {replyField(false)}
                  <div class="aacts">{sendButton()}</div>
                </form>
              </Show>
            </>
          }
        >
          <div class="aacts">
            <button type="button" class="btn" aria-haspopup="dialog" onClick={() => setReplying(true)}>
              <Ic i="i-bubble" class="ic" />
              {t("assistant.req.replyOnce")}
            </button>
          </div>
          <Sheet open={replying()} title={t("assistant.req.replyOnce")} onClose={() => setReplying(false)} initialFocus="textarea" foot={sendButton()}>
            <form class="arpo" id={`rof-${id()}`} onSubmit={submitReply}>
              {replyField(true)}
            </form>
          </Sheet>
        </Show>
        <Show when={why(false)}>
          <p class="aerr" role="alert">
            {why(false)}
          </p>
        </Show>
      </div>
      {/* The phone: one foot above the dock holds Where it runs, the filled button and Block. */}
      <Show when={phone()}>
        <PhoneFoot keepDock label={t("assistant.req.answerWho", { name: name() })} class="arqf">
          <Show when={!holder() || holderNeedsPlace()}>{place(true)}</Show>
          {smsNote()}
          {approveButton()}
          <DoNow label={t("assistant.block")} onAct={block} />
        </PhoneFoot>
      </Show>
    </>
  );
}

/** One held attachment: the visible warning, Show, and once asked for, the file with its name under it. */
function Held(props: { request: string; message: string; index: number; part: Row }): JSX.Element {
  const [asked, setAsked] = createSignal(false);
  const [hidden, setHidden] = createSignal(false);
  const kind = () => str(props.part.kind);
  const revealed = () => !!props.part.revealed;
  // Only once revealed, and only as a picture of a kind the screen draws: never the sender's own type or address.
  const [picture, setPicture] = createSignal<string | null>(null, { ownedWrite: true });
  createEffect(
    () => (revealed() && !hidden() && kind() === "image" ? `${props.request}\n${props.message}\n${props.index}` : ""),
    (key) => {
      if (!key) return;
      let gone = false;
      let made: string | null = null;
      readAttachment(props.request, props.message, props.index)
        .then((got) => {
          const blob = heldBlob(got);
          if (!blob || gone) return;
          made = URL.createObjectURL(blob);
          setPicture(made);
        })
        .catch(() => {});
      return () => {
        gone = true;
        setPicture(null);
        if (made) URL.revokeObjectURL(made);
      };
    },
  );
  const reveal = async () => {
    if (revealed()) return void setHidden(!hidden());
    setAsked(true);
    const out = await act("assistant.request.reveal", { request: props.request, message: props.message, part: props.index });
    if (!out.ok) {
      setAsked(false);
      say(out.reason);
    }
  };
  const open = () => revealed() && !hidden();
  const fileName = () => str(props.part.name) || partWord(kind());
  return (
    <div class={{ abub: true, aatt: true, aopen: open() }}>
      <p class="aheldw">
        <Ic i="i-warn" class="ic" />
        <span>{heldWarning(kind())}</span>
      </p>
      <button type="button" class="btn" aria-expanded={open() ? "true" : "false"} disabled={asked() && !revealed()} onClick={() => void reveal()}>
        <Ic i="i-image" class="ic" />
        {heldButton(kind(), open())}
      </button>
      <Show when={open()}>
        <figure class="aph">
          <Show when={picture()}>
            <img src={picture()!} alt={fileName()} />
          </Show>
          <figcaption class="aq">{fileName()}</figcaption>
        </figure>
      </Show>
    </div>
  );
}

// -------------------------------------------------------- a pre-approval

function Preapproved(props: { p: Row }): JSX.Element {
  const ctx = useAs();
  const id = () => str(props.p.id);
  const kind = () => ctx.handleKind(str(props.p.line));
  const field = () => HANDLE_FIELD[kind()];
  const [why, setWhy] = createSignal("");
  const tier = () => str(props.p.tier) as Choice;
  const send = async (args: Record<string, unknown>, pid = id()) => {
    const out = await act("assistant.contact.update_preapproval", { preapproval: pid, ...args });
    setWhy(out.ok ? "" : out.reason);
    return out;
  };
  const update = async (args: Record<string, unknown>) => (await send(args)).ok;
  // Fine-tune's saves, one queue a pre-approval (Review 1, P2-1), as a contact's page keeps them.
  const [capsTick, setCapsTick] = createSignal(0, { ownedWrite: true });
  const savers = new Map<string, CapsSaver>();
  const saverOf = (pid: string): CapsSaver => {
    let saver = savers.get(pid);
    if (!saver) {
      saver = capsSaver(
        (c) => send({ access: accessArg("custom", c) }, pid),
        () => setCapsTick((n) => n + 1),
        () => Number(rowOf(pid)?.rev ?? 0),
      );
      savers.set(pid, saver);
    }
    return saver;
  };
  onCleanup(onHubSwitch(() => savers.forEach((s) => s.forget())));
  const rowOf = (pid: string) => ctx.d.preapprovals().find((p) => str(p.id) === pid) ?? (str(props.p.id) === pid ? props.p : undefined);
  const hubCapsOf = (pid: string): Caps => {
    const row = rowOf(pid);
    return capsOf(str(row?.tier) as Tier, row?.caps);
  };
  const caps = () => (capsTick(), saverOf(id()).shown(capsOf(tier() as Tier, props.p.caps)));
  /** Its access; a preset that clears Keep private says so, with Undo, as a contact's page does (Review 1, m5). */
  const setTier = async (x: Choice) => {
    const [name, wasPrivate] = [named(), caps().private_from_contacts];
    const out = await act("assistant.contact.update_preapproval", { preapproval: id(), access: accessArg(x, x === "custom" ? seedFineTune(tier() as Tier, props.p.caps) : null) });
    setWhy(out.ok ? "" : out.reason);
    const note = privacyNote(x, wasPrivate);
    if (out.ok && note) say(t("assistant.approved.setTo", { name, tier: TIER_NAME[x] }), auditOf(out), note);
    return out.ok;
  };
  /** A field's change, sent; refused, the field shows what the hub has again. */
  const saveField = (el: HTMLInputElement, had: string, args: Record<string, unknown>) =>
    void update(args).then((ok) => {
      if (!ok) el.value = had;
    });
  const saveHandle = (el: HTMLInputElement) => {
    const had = str((props.p.handle as Row | undefined)?.address);
    const t = el.value.trim();
    if (t === had) return;
    if (t && !normalHandle(kind(), t)) return void setWhy(handleRefusal(kind()));
    if (!t && !str(props.p.name_hint)) {
      el.value = had;
      return void setWhy(noHandleWords(kind()));
    }
    saveField(el, had, { handle: t || null });
  };
  const named = () => preName(props.p);
  const first = () => (str(props.p.name_hint) ? str(props.p.name_hint).split(" ")[0]! : "them");
  const revoke = async () => {
    const whom = named();
    const preapproval = id();
    const here = ctx.stay();
    const out = await act("assistant.contact.revoke_preapproval", { preapproval });
    if (!out.ok) return void setWhy(out.reason);
    const said = t("assistant.req.revoked", { name: whom });
    if (!here()) return say(said, auditOf(out)), refocusOnceGone(() => ctx.d.preapprovals().some((p) => str(p.id) === preapproval));
    ctx.pick("requests", null);
    sayWithUndo(said, auditOf(out), () => refocus());
  };
  return (
    <>
      <div class="adh">
        <Pic name={str(props.p.name_hint)} size="xl" />
        <div>
          <h2 tabindex="-1">{named()}</h2>
          <div class="ameta">
            <span class="num"><bdi>{preapprovedLine(left(Number(props.p.expires_at) || null))}</bdi></span>
          </div>
        </div>
      </div>
      <div class="ads">
        <h3>{t("assistant.req.match")}</h3>
        <div class="akv">
          <div>
            <span class="ak">{t("assistant.channel")}</span>
            <span class="av">
              <b>{ctx.label(str(props.p.line))}</b>
            </span>
          </div>
          <div class="ain">
            <label class="ak" for={`ph-${id()}`}>
              {field().label}
            </label>
            <input class="ainp" id={`ph-${id()}`} type={field().type} inputmode={field().inputmode as "text"} autocomplete="off" autocapitalize="off" autocorrect="off" spellcheck="false" placeholder={field().placeholder} value={str((props.p.handle as Row | undefined)?.address)} onChange={(e) => saveHandle(e.currentTarget)} />
          </div>
          <div class="ain">
            <label class="ak" for={`pn-${id()}`}>
              {t("assistant.w.name")}
            </label>
            <input class="ainp" id={`pn-${id()}`} type="text" autocomplete="off" value={str(props.p.name_hint)} onChange={(e) => saveField(e.currentTarget, str(props.p.name_hint), { name_hint: e.currentTarget.value.trim() || null })} />
          </div>
          <div class="ain">
            <label class="ak" for={`pt-${id()}`}>
              {t("assistant.note")}
            </label>
            <input class="ainp" id={`pt-${id()}`} type="text" autocomplete="off" value={str(props.p.note)} onChange={(e) => saveField(e.currentTarget, str(props.p.note), { note: e.currentTarget.value.trim() || null })} />
          </div>
        </div>
        <Show when={!props.p.handle && str(props.p.name_hint)}>
          <div class="asafe">
            <Ic i="i-shield" class="ic" />
            <span>
              <bdi>{t("assistant.pre.anyone", { name: str(props.p.name_hint) })}</bdi>
            </span>
          </div>
        </Show>
        <Show when={why()}>
          <p class="aerr" role="alert">
            {why()}
          </p>
        </Show>
      </div>
      <div class="ads" data-sec="access">
        <h3>{t("assistant.pre.access")}</h3>
        <AccessChoice
          name={`tier-${id()}`}
          tier={tier()}
          caps={caps()}
          who={first()}
          live
          onTier={setTier}
          onCap={(k, v) => {
            const pid = id();
            return saverOf(pid).edit(() => hubCapsOf(pid), k, v);
          }}
        />
      </div>
      <div class="ads" data-sec="place">
        <WhereItRuns name={`place-${id()}`} value={str(props.p.runs_at) || null} groups={ctx.groups()} places={ctx.d.places()} nodes={ctx.d.nodes()} localNode={ctx.localNode()} loading={!ctx.d.workspace()} unread={!ctx.d.placesRead()} live onPick={(v) => update({ runs_at: v })} />
      </div>
      <div class="ads">
        <h3>{t("assistant.pre.expires")}</h3>
        <div class="aacts" role="group" aria-label={t("assistant.req.setExpiry")}>
          {/* By its key: the list is made anew as the expiry changes, and the button just pressed keeps its place and the focus. */}
          <For each={EXPIRY_OPTIONS().filter((o) => o[2] !== null || !!props.p.expires_at)} keyed={(o) => o[0]}>
            {(o) => (
              <button type="button" class="btn" onClick={() => void update({ expires_at: o()[2] === null ? null : Date.now() + o()[2]! })}>
                <bdi>{expiryWord(o()[1], o()[2])}</bdi>
              </button>
            )}
          </For>
        </div>
        <div class="aacts">
          <DoNow label={t("assistant.revoke")} onAct={revoke} />
        </div>
      </div>
    </>
  );
}

// ------------------------------------------------------------ new senders

function Senders(): JSX.Element {
  const ctx = useAs();
  const policy = createMemo(() => ((ctx.d.workspace()?.assistant as Row | undefined)?.unknown ?? { mode: "notify_owner_line", bundle_ms: 600_000 }) as Row);
  const mode = () => (str(policy().mode) || "notify_owner_line") as UnknownMode;
  const set = async (patch: Row) => {
    const out = await act("assistant.policy.set_unknown", { policy: { ...policy(), ...patch } });
    if (!out.ok) say(out.reason);
    return out.ok;
  };
  const live = useLive(mode, (m) => set({ mode: m }));
  const ownerLines = createMemo(() => [...new Set(((ctx.owner()?.addresses as Row[] | undefined) ?? []).map((a) => str(a.channel)))].map((l) => [l, ctx.label(l)] as const));
  const quiet = () => policy().quiet_hours as Row | undefined;
  const [from, setFrom] = createSignal(untrack(() => hm(Number(quiet()?.from ?? 23 * 60))));
  const [to, setTo] = createSignal(untrack(() => hm(Number(quiet()?.to ?? 8 * 60))));
  const saveQuiet = () => {
    const f = minutesOf(from());
    const x = minutesOf(to());
    if (f === null || x === null) return say(t("assistant.req.timeForm"));
    void set({ quiet_hours: { from: f, to: x } });
  };
  const lineOpts = () => [["", t("assistant.lines.asEvery", { mode: modeName(mode()) })] as const, ...POLICY_MODES().map((m) => [m.mode, m.name] as const)];
  return (
    <>
      <div class="adh">
        <span class="apic apxl" aria-hidden="true">
          <Ic i="i-shield" class="ic s" />
        </span>
        <div>
          <h2 tabindex="-1">{t("assistant.newSenders")}</h2>
        </div>
      </div>
      <div class="ads">
        <h3>{t("assistant.req.everyChannel")}</h3>
        <div class="aopts" role="radiogroup" aria-label={t("assistant.newSenders")} ref={live.ref} onKeyDown={live.onKeyDown} onPointerDown={live.onPointerDown}>
          <For each={POLICY_MODES()}>
            {(m) => (
              <label class="aopt">
                <input type="radio" name="as-mode" value={m.mode} checked={live.shown() === m.mode} onChange={() => live.pick(m.mode)} />
                <span class="adot" aria-hidden="true" />
                <b>{m.name}</b>
                <span class="aq"><bdi>{m.sub}</bdi></span>
              </label>
            )}
          </For>
        </div>
        <Pending live={live} />
      </div>
      <Switch>
        <Match when={mode() === "notify_owner_line"}>
          <div class="ads">
            <div class="akv">
              <div>
                <span class="ak">{t("assistant.req.textOn")}</span>
                <span class="av">
                  <Sel value={str(policy().owner_line) || str(ownerLines()[0]?.[0])} options={ownerLines()} label={t("assistant.req.textOn")} onChange={(v) => set({ owner_line: v })} />
                </span>
              </div>
              <div>
                <span class="ak">{t("assistant.req.quiet")}</span>
                <span class="av">
                  <Toggle class="u-switch" checked={!!quiet()} aria-label={t("assistant.req.quiet")} onCheckedChange={(on: boolean) => void set(on ? { quiet_hours: { from: minutesOf(from()) ?? 1380, to: minutesOf(to()) ?? 480 } } : { quiet_hours: null })}>
                    <i />
                  </Toggle>
                </span>
              </div>
              <Show when={quiet()}>
                <div class="ain">
                  <label class="ak" for="as-qf">
                    From
                  </label>
                  <span class="av atimes">
                    <input class="ainp atime" id="as-qf" type="time" value={from()} onInput={(e) => setFrom(e.currentTarget.value)} onChange={saveQuiet} />
                  </span>
                </div>
                <div class="ain">
                  <label class="ak" for="as-qu">
                    {t("assistant.req.until")}
                  </label>
                  <span class="av atimes">
                    <input class="ainp atime" id="as-qu" type="time" value={to()} onInput={(e) => setTo(e.currentTarget.value)} onChange={saveQuiet} />
                  </span>
                </div>
              </Show>
              <div>
                <span class="ak">{t("assistant.req.bundle")}</span>
                <span class="av">
                  <Sel value={String(Number(policy().bundle_ms ?? 600_000))} options={BUNDLE_OPTIONS().map(([v, l]) => [String(v), l] as const)} label={t("assistant.req.bundle")} onChange={(v) => set({ bundle_ms: Number(v) })} />
                </span>
              </div>
            </div>
          </div>
        </Match>
        <Match when={mode() === "hold_silent"}>
          <div class="ads">
            <div class="akv">
              <div>
                <span class="ak">{t("assistant.req.digest")}</span>
                <span class="av">
                  <Toggle class="u-switch" checked={!!policy().daily_digest} aria-label={t("assistant.req.digest")} onCheckedChange={(on: boolean) => void set({ daily_digest: on })}>
                    <i />
                  </Toggle>
                </span>
              </div>
            </div>
          </div>
        </Match>
      </Switch>
      {/* A hub from before it drops the setting unsaid: drawn only where the hub says it takes it. */}
      <Show when={hasFeature("owner_sms_policy")}>
        <div class="ads">
          <div class="akv">
            <div>
              <span class="ak">
                {t("assistant.req.smsMine")}
                <span class="aq" id="as-sms-h"><bdi>{t("assistant.req.smsMineHow")}</bdi></span>
              </span>
              <span class="av">
                <Toggle class="u-switch" checked={!!policy().owner_sms} aria-label={t("assistant.req.smsMine")} aria-describedby="as-sms-h" onCheckedChange={(on: boolean) => void set({ owner_sms: on })}>
                  <i />
                </Toggle>
              </span>
            </div>
          </div>
        </div>
      </Show>
      <div class="ads">
        <h3>{t("assistant.req.perChannel")}</h3>
        <div class="akv">
          <For each={ctx.d.channels()} keyed={(c) => str(c.name)}>
            {(c) => (
              <div>
                <span class="ak">{ctx.label(str(c().name))}</span>
                <span class="av">
                  <Sel
                    value={str((c().line as Row | undefined)?.unknown)}
                    options={lineOpts()}
                    label={t("assistant.lines.newOn", { channel: ctx.label(str(c().name)) })}
                    onChange={(v) =>
                      act("assistant.line.update", { line: str(c().name), unknown: v || null }).then((o) => {
                        if (!o.ok) say(o.reason);
                        return o.ok;
                      })
                    }
                  />
                </span>
              </div>
            )}
          </For>
        </div>
      </div>
    </>
  );
}

export type { Ctx };
