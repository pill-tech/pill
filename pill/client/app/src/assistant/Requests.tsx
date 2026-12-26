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
import { current, refocus, useAs } from "./Assistant";
import type { Ctx } from "./Assistant";
import { act, auditOf, heldBlob, readAttachment } from "./data";
import type { AssistantData } from "./data";
import { BUNDLE_OPTIONS, EXPIRY_OPTIONS, HANDLE_FIELD, POLICY_MODES, TIER_NAME, accessArg, capsOf, capsSaver, handleRefusal, hm, left, minutesOf, modeName, normalHandle, privacyNote, seedFineTune, targetWords, tierOf, when } from "./logic";
import type { CapKey, CapValue, Caps, CapsSaver, Choice, Tier, UnknownMode } from "./logic";
import { AccessChoice, Badge, DoNow, PLACES_WORDS, Pending, Pic, Sel, WhereItRuns, approveWord, expiryWord, groupLine, heldButton, heldWarning, nameShown, noHandleWords, partWordOf, placesReady, preapprovedLine, say, sayWithUndo, useLive } from "./parts";
import { shownAddress } from "../settings/channelPlugins";
import { LOST_TARGET } from "../thread/lostTarget";
import { GROUP_FALLBACK_NAME, GROUP_MEMBER_NAME_MOST, sameHandle, waitingGroupPeople as groupPeople } from "../chat/group";

export const SENDERS = "new-senders";

export function requestsFirst(d: AssistantData): string | null {
  return str(d.requests()[0]?.id) || str(d.preapprovals()[0]?.id) || SENDERS;
}

const isGroup = (r: Row) => (r.conversation as Row | undefined)?.kind === "group";
/** A group's own name, as its line gave it: never whoever wrote first in it. */
const groupOwnName = (r: Row) => str((r.conversation as Row | undefined)?.name).trim();
/** A sender with no name, writing from a provider's opaque id (Telegram's numeric ids, WhatsApp's `user:…`): never the id. */
const NO_NAME = "Someone new";
/** A request's name: a group's own title (else "Group chat", never a member's number or whoever wrote first), else who wrote. */
/** A request's sender (or group) by name, as its page and the phone's bar say it. */
export const who = (r: Row) => nameShown(isGroup(r) ? groupOwnName(r) : str(r.name), isGroup(r), shownAddress(r.from as Row | undefined)) || NO_NAME;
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
/** Whether any of what a request holds came by SMS, which anyone can send in someone's name. */
const smsIn = (r: Row) => held(r).some((m) => m.transport === "basic");
/**
 * Who a person who is waiting may be: a pre-approval of their name alone, of a plain handle (one kept with no kind)
 * written as theirs, or of the very number an SMS came from. One with any other handle is that handle's owner's, though
 * the request still names it from before the handle was given: none.
 */
const claimOf = (d: AssistantData, r: Row): Row | undefined => {
  const p = r.maybe && !r.match_dismissed ? d.preapprovals().find((x) => str(x.id) === str(r.maybe)) : undefined;
  const h = p?.handle as Row | undefined;
  const from = r.from as Row | undefined;
  return !h || (sameHandle(str(h.address), str(from?.address)) && (str(h.kind) === "handle" || (str(h.kind) === str(from?.kind) && smsIn(r)))) ? p : undefined;
};
/** What a sender writes from, in words: two people may have the same handle, one as a username and one as an ID. */
const KIND_WORDS: Record<string, string> = { phone: "phone number", email: "email address", username: "username", user_id: "account ID", device: "device" };
const kindOf = (r: Row) => KIND_WORDS[str((r.from as Row | undefined)?.kind)] ?? "handle";

export function RequestsList(): JSX.Element {
  const ctx = useAs();
  const policy = () => ((ctx.d.workspace()?.assistant as Row | undefined)?.unknown ?? {}) as Row;
  const via = () => ctx.label(str(policy().owner_line) || str((ctx.owner()?.addresses as Row[] | undefined)?.[0]?.channel));
  return (
    <>
      <button type="button" class="ait apol" data-id={SENDERS} aria-current={current(ctx, SENDERS)} onClick={() => ctx.pick("requests", SENDERS)}>
        <Ic i="i-shield" class="ic" />
        <span class="al1">New senders</span>
        <span class="al2">
          {modeName(policy().mode)}
          {(str(policy().mode) || "notify_owner_line") === "notify_owner_line" && via() ? ` on ${via()}` : ""}
        </span>
        <Ic i="i-chev" class="ic achv" />
      </button>
      <div class="alg">
        <h2 class="alab">
          Waiting<span class="rc num">{ctx.d.requests().length}</span>
        </h2>
        <Show when={ctx.d.requests().length > 0} fallback={<p class="aempty"><bdi>No one waiting.</bdi></p>}>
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
                            Could be {preName(p)}
                          </Badge>
                          {/* Two people may have a plain handle: what each writes from is what tells their rows apart. */}
                          <Show when={str((p.handle as Row | undefined)?.kind) === "handle"}>
                            <span>From {kindOf(r())}</span>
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
          Pre-approved<span class="rc num">{ctx.d.preapprovals().length}</span>
        </h2>
        <Show when={ctx.d.preapprovals().length > 0} fallback={<p class="aempty"><bdi>No one yet.</bdi></p>}>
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
                      {p().handle ? (str(p().name_hint) && shownAddress(p().handle as Row) ? `, ${shownAddress(p().handle as Row)}` : "") : ", name only"}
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
  return (
    <Switch fallback={<Senders />}>
      <Match when={r()}>{(row) => <Request r={row()} />}</Match>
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

function Request(props: { r: Row }): JSX.Element {
  const ctx = useAs();
  const holder = createMemo(() => holderOf(ctx.d.contacts(), props.r));
  const holderTier = () => tierOf(holder());
  const holderName = () => (holderTier() === "owner" ? "You" : str(holder()?.name));
  /** You, for what you sent yourself: never a group, which is its own contact. */
  const holderIsYou = () => holderTier() === "owner" && !isGroup(props.r);
  /** Held for coming by SMS: anyone can send one in someone's name. */
  const smsHeld = () => held(props.r).filter((m) => m.transport === "basic").length;
  const bySms = () => smsHeld() > 0;
  const several = () => held(props.r).length > 1;
  const came = () => (!several() ? "This came" : smsHeld() === held(props.r).length ? "These came" : "Some of these came");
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
  const [notThem, setNotThem] = createSignal(false, { ownedWrite: true });
  const [why, setWhy] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const id = () => str(props.r.id);
  const name = () => who(props.r);
  /** `name` inside a sentence: "Blocked someone new", never "Blocked Someone new". */
  const nameIn = () => (name() === NO_NAME ? NO_NAME.toLowerCase() : name());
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
   * hub is asked: once answered the request is gone from the list, and `props.r` with it (one at a time, reading it
   * throws and nothing closes) or already the next one's (beside the list).
   */
  const leave = (text: string, entry: string | undefined) => {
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
  /** Where a pre-approval runs whoever is confirmed as them, in words; "" when Places names it no more. */
  const claimRuns = () => targetWords(str(claim()?.runs_at), ctx.groups(), ctx.d.places(), ctx.d.nodes(), ctx.localNode());
  /** `confirm`: as the pre-approved person, who gets the pre-approval's own access and place. The hub ignores the ones
   * chosen here, so neither is asked for nor said. */
  const approve = async (confirm = false) => {
    const dr = draft();
    if (!ready()) return;
    if (!confirm && !dr.runs) return void setWhy(PLACES_WORDS.unset);
    setBusy(true);
    setWhy("");
    // Confirmed, they are who was pre-approved: by that name where the line gave none, as one let in unasked is named.
    const pre = confirm ? claim() : undefined;
    const named = isGroup(props.r) ? groupNamed().trim() : pre && !str(props.r.name) ? str(pre.name_hint) : "";
    const whom = named || name();
    const tier = pre ? (str(pre.tier) as Tier) : dr.tier;
    const messages = shownIds();
    const out = await act("assistant.contact.approve", { request: id(), access: accessArg(dr.tier, dr.caps), ...(dr.runs ? { runs_at: dr.runs } : {}), ...(named ? { name: named } : {}), ...(confirm ? { confirm_preapproval: true } : {}), ...(messages.length ? { messages } : {}) });
    setBusy(false);
    if (!out.ok) return void setWhy(out.reason);
    leave(`${whom} approved as ${TIER_NAME[tier]}`, auditOf(out));
  };
  /** Several of a person's, some by SMS: each may be someone else's, so each is added by itself, or all shown. */
  const oneByOne = () => !!holder() && bySms() && !isGroup(props.r) && several() && holderTier() !== "blocked" && hasFeature("owner_sms_policy");
  const addWord = () => `${!oneByOne() ? "Add" : held(props.r).length === 2 ? "Add both" : `Add all ${held(props.r).length}`} to ${holderName()}`;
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
    setBusy(true);
    setWhy("");
    const out = await act("assistant.contact.approve", { request: id(), contact: str(into.id), access: accessArg("read_only", null), ...(runs ? { runs_at: runs } : {}), ...(messages.length ? { messages } : {}) });
    setBusy(false);
    if (!out.ok) return void setWhy(out.reason);
    if (stays) return void sayWithUndo(`Added to ${whom}`, auditOf(out), () => refocus());
    leave(`Added to ${whom}`, auditOf(out));
  };
  const block = async () => {
    const whom = nameIn();
    const out = await act("assistant.contact.block", { request: id() });
    if (!out.ok) return void setWhy(out.reason);
    leave(`Blocked ${whom}`, auditOf(out));
  };
  const dismiss = async () => {
    setNotThem(true);
    const out = await act("assistant.request.dismiss_match", { request: id() });
    if (!out.ok) {
      setNotThem(false);
      setWhy(out.reason);
    }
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
    say(`Sent once to ${nameIn()}`);
  };
  /** Where they wrote from, as it may be shown: never a provider's opaque id. */
  const from = () => shownAddress(props.r.from as Row | undefined);
  /** With no name, the phone's bar is where they wrote from, cut to one line: past 20 characters it is said whole under it. */
  const under = () => phone() && !str(props.r.name) && !isGroup(props.r) && (from() ?? "").length > 20;
  const replyField = (sheet: boolean) => (
    <>
      <label class={sheet ? "afl" : "u-sr"} for={`ro-${id()}`}>
        Reply once
      </label>
      <textarea id={`ro-${id()}`} class="ainp" rows={3} aria-describedby={`ro-${id()}-h`} value={reply()} onInput={(e) => setReply(e.currentTarget.value)} />
      <span class="aq" id={`ro-${id()}-h`}>
        <bdi>They stay waiting.</bdi>
      </span>
    </>
  );
  const sendButton = () => (
    <button type="submit" form={`rof-${id()}`} class="btn pri" disabled={!reply().trim() || sending()}>
      <Ic i="i-send" class="ic" />
      {sending() ? "Sending…" : "Send once"}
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
      row={row}
      onPick={(v) => void (setDraft((d) => ({ ...d, runs: v })), setWhy(""))}
    />
  );
  /** More than Read only takes their later SMS as theirs too: said right over Approve, which on a phone is pinned over
   * the page, so it is never pressed with this out of sight. */
  const smsNoted = () => !holder() && bySms() && !isGroup(props.r) && draft().tier !== "read_only";
  const smsNote = () => (
    <Show when={smsNoted()}>
      <p class="aq" id={`asmn-${id()}`} data-note="sms"><bdi>{came()} by SMS. Approving lets in their later SMS too, and anyone can send one in their name.</bdi></p>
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
            <Show when={str(props.r.name) && !isGroup(props.r) && from() && !(claimPlain() && !notThem())}>
              <span><bdi>{from()}</bdi></span>
            </Show>
            <span class="num"><bdi>{when(Number(props.r.last_seen))}</bdi></span>
          </div>
        </div>
      </div>
      <Show when={claim() && !notThem()}>
        <div class="ads">
          <div class="aflag" role="group" aria-label={`Could be ${preName(matched()!)}`}>
            <Ic i="i-shield" class="ic" />
            <div>
              <b>Could be {preName(matched()!)}.</b>{" "}
              <Show when={!matched()!.handle}>You pre-approved them by name only. </Show>
              <Show when={matched()!.handle && bySms()}>{came()} by SMS from their number. Anyone can send an SMS in their name. </Show>
              Yes gives them {TIER_NAME[str(matched()!.tier) as Tier]} access{bySms() && str(matched()!.tier) !== "read_only" ? " and lets in their later SMS" : ""}.
              <Show when={claimPlain() || !placesLoading()}>
                <dl>
                  <Show when={claimPlain()}>
                    <div>
                      <dt>From {kindOf(props.r)}</dt>
                      <dd><bdi>{from() || claimPlain()}</bdi></dd>
                    </div>
                    <div>
                      <dt>You pre-approved</dt>
                      <dd><bdi>{claimPlain()}</bdi>, <span>kind not given</span></dd>
                    </div>
                  </Show>
                  {/* The pre-approval's own place, said as Yes's: Where it runs, below, is Approve's. */}
                  <Show when={!placesLoading()}>
                    <div>
                      <dt>If yes, runs on</dt>
                      <dd class={{ alost: !claimRuns() }}><bdi>{claimRuns() || LOST_TARGET}</bdi></dd>
                    </div>
                  </Show>
                </dl>
              </Show>
              <div class="aacts">
                <button type="button" class="btn" disabled={busy() || !ready()} onClick={() => void approve(true)}>
                  Yes, it's {preName(matched()!)}
                </button>
                <button type="button" class="btn" onClick={() => void dismiss()}>
                  Not them
                </button>
              </div>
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
                        <b>This is your {ctx.label(str(props.r.line))} handle.</b> What you sent from it goes to your assistant.
                      </>
                    }
                  >
                    <b>{came()} by SMS from your number.</b> Anyone can send an SMS in your name, so add {several() ? "only what you wrote" : "it only if you wrote it"}.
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
                  <b>This group shares your {ctx.label(str(props.r.line))} handle.</b> A group can't be added to You.
                </div>
              </Match>
              <Match when={holderTier() === "blocked"}>
                <div>
                  <b>{holderName()} is blocked.</b> This {isGroup(props.r) ? "group" : "handle"} is theirs on {ctx.label(str(props.r.line))}. Unblock them to let it in.
                </div>
              </Match>
              <Match when={true}>
                <div>
                  <Show
                    when={bySms() && !isGroup(props.r)}
                    fallback={
                      <>
                        <b>Already {holderName()}'s.</b> {isGroup(props.r) ? "This group" : "This handle"} is saved to them on {ctx.label(str(props.r.line))}.
                      </>
                    }
                  >
                    <b>{came()} by SMS from {holderName()}'s number.</b> Anyone can send an SMS in their name, so add {several() ? "only what they wrote" : "it only if they wrote it"}.
                    <Show when={letsMoreIn()}> Adding {!several() ? "it" : held(props.r).length === 2 ? "both" : `all ${held(props.r).length}`} lets in their later SMS too.</Show>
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
        <h3 class="u-sr">What they wrote</h3>
        <div class={{ amsgs: true, aone: oneByOne() }}>
          <For each={held(props.r)} keyed={(m) => str(m.id)}>
            {(m) => (
              <>
                <div class="amsg">
                  <Show when={str(m().text)}>
                    <p class="abub">{str(m().text)}</p>
                  </Show>
                  <For each={(m().parts as Row[] | undefined) ?? []} keyed={false}>
                    {(part, i) => <Held request={id()} message={str(m().id)} index={i} part={part()} />}
                  </For>
                </div>
                <Show when={oneByOne()}>
                  <button type="button" class="btn" data-act="add-one" disabled={busy()} aria-label={`Add to ${holderName()}: ${str(m().text) || "this message"}`} onClick={() => void addToHolder(str(m().id))}>
                    <Ic i="i-plus" class="ic" />
                    Add
                  </button>
                </Show>
              </>
            )}
          </For>
          <For each={(props.r.replied_once as Row[] | undefined) ?? []} keyed={false}>
            {(o) => <p class="abub out">{str(o().text)}</p>}
          </For>
        </div>
      </div>
      {/* Someone holds the handle: approving as someone new is refused, so only adding to them is offered. */}
      <Show when={!holder() && isGroup(props.r)}>
        <div class="ads" data-sec="name">
          <label class="afld">
            <span>Group name</span>
            <input class="ainp" name="group-name" type="text" autocomplete="off" maxlength={GROUP_MEMBER_NAME_MOST} placeholder={groupOwnName(props.r) || GROUP_FALLBACK_NAME} value={groupNamed()} onInput={(e) => setGroupNamed(e.currentTarget.value)} />
          </label>
        </div>
      </Show>
      <Show when={!holder()}>
        <div class="ads" data-sec="access">
          <h3>Access</h3>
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
                  Reply once
                </button>
                <DoNow label="Block" onAct={block} />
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
              Reply once
            </button>
          </div>
          <Sheet open={replying()} title="Reply once" onClose={() => setReplying(false)} initialFocus="textarea" foot={sendButton()}>
            <form class="arpo" id={`rof-${id()}`} onSubmit={submitReply}>
              {replyField(true)}
            </form>
          </Sheet>
        </Show>
        <Show when={why()}>
          <p class="aerr" role="alert">
            {why()}
          </p>
        </Show>
      </div>
      {/* The phone: one foot above the dock holds Where it runs, the filled button and Block. */}
      <Show when={phone()}>
        <PhoneFoot keepDock label={`Answer ${name()}`} class="arqf">
          <Show when={!holder() || holderNeedsPlace()}>{place(true)}</Show>
          {smsNote()}
          {approveButton()}
          <DoNow label="Block" onAct={block} />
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
  const setTier = async (t: Choice) => {
    const [name, wasPrivate] = [named(), caps().private_from_contacts];
    const out = await act("assistant.contact.update_preapproval", { preapproval: id(), access: accessArg(t, t === "custom" ? seedFineTune(tier() as Tier, props.p.caps) : null) });
    setWhy(out.ok ? "" : out.reason);
    const note = privacyNote(t, wasPrivate);
    if (out.ok && note) say(`${name} set to ${TIER_NAME[t]}`, auditOf(out), note);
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
    const out = await act("assistant.contact.revoke_preapproval", { preapproval: id() });
    if (!out.ok) return void setWhy(out.reason);
    ctx.pick("requests", null);
    sayWithUndo(`Revoked ${whom}`, auditOf(out), () => refocus());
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
        <h3>Match</h3>
        <div class="akv">
          <div>
            <span class="ak">Channel</span>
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
              Name
            </label>
            <input class="ainp" id={`pn-${id()}`} type="text" autocomplete="off" value={str(props.p.name_hint)} onChange={(e) => saveField(e.currentTarget, str(props.p.name_hint), { name_hint: e.currentTarget.value.trim() || null })} />
          </div>
          <div class="ain">
            <label class="ak" for={`pt-${id()}`}>
              Note
            </label>
            <input class="ainp" id={`pt-${id()}`} type="text" autocomplete="off" value={str(props.p.note)} onChange={(e) => saveField(e.currentTarget, str(props.p.note), { note: e.currentTarget.value.trim() || null })} />
          </div>
        </div>
        <Show when={!props.p.handle && str(props.p.name_hint)}>
          <div class="asafe">
            <Ic i="i-shield" class="ic" />
            <span>
              <bdi>Anyone can say they're {str(props.p.name_hint)}. Their first message waits for your OK.</bdi>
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
        <h3>Access when they text</h3>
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
        <WhereItRuns name={`place-${id()}`} value={str(props.p.runs_at) || null} groups={ctx.groups()} places={ctx.d.places()} nodes={ctx.d.nodes()} localNode={ctx.localNode()} loading={!ctx.d.workspace()} live onPick={(v) => update({ runs_at: v })} />
      </div>
      <div class="ads">
        <h3>Expires</h3>
        <div class="aacts" role="group" aria-label="Set expiry">
          <For each={EXPIRY_OPTIONS.filter((o) => o[2] !== null || !!props.p.expires_at)}>
            {(o) => (
              <button type="button" class="btn" onClick={() => void update({ expires_at: o[2] === null ? null : Date.now() + o[2] })}>
                <bdi>{expiryWord(o[1], o[2])}</bdi>
              </button>
            )}
          </For>
        </div>
        <div class="aacts">
          <DoNow label="Revoke" onAct={revoke} />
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
    const t = minutesOf(to());
    if (f === null || t === null) return say("Write times as 23:00");
    void set({ quiet_hours: { from: f, to: t } });
  };
  const lineOpts = () => [["", `As every channel (${modeName(mode())})`] as const, ...POLICY_MODES.map((m) => [m.mode, m.name] as const)];
  return (
    <>
      <div class="adh">
        <span class="apic apxl" aria-hidden="true">
          <Ic i="i-shield" class="ic s" />
        </span>
        <div>
          <h2 tabindex="-1">New senders</h2>
        </div>
      </div>
      <div class="ads">
        <h3>Every channel</h3>
        <div class="aopts" role="radiogroup" aria-label="New senders" ref={live.ref} onKeyDown={live.onKeyDown} onPointerDown={live.onPointerDown}>
          <For each={POLICY_MODES}>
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
                <span class="ak">Text me on</span>
                <span class="av">
                  <Sel value={str(policy().owner_line) || str(ownerLines()[0]?.[0])} options={ownerLines()} label="Text me on" onChange={(v) => set({ owner_line: v })} />
                </span>
              </div>
              <div>
                <span class="ak">Quiet hours</span>
                <span class="av">
                  <Toggle class="u-switch" checked={!!quiet()} aria-label="Quiet hours" onCheckedChange={(on: boolean) => void set(on ? { quiet_hours: { from: minutesOf(from()) ?? 1380, to: minutesOf(to()) ?? 480 } } : { quiet_hours: null })}>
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
                    Until
                  </label>
                  <span class="av atimes">
                    <input class="ainp atime" id="as-qu" type="time" value={to()} onInput={(e) => setTo(e.currentTarget.value)} onChange={saveQuiet} />
                  </span>
                </div>
              </Show>
              <div>
                <span class="ak">Bundle new senders</span>
                <span class="av">
                  <Sel value={String(Number(policy().bundle_ms ?? 600_000))} options={BUNDLE_OPTIONS.map(([v, l]) => [String(v), l] as const)} label="Bundle new senders" onChange={(v) => set({ bundle_ms: Number(v) })} />
                </span>
              </div>
            </div>
          </div>
        </Match>
        <Match when={mode() === "hold_silent"}>
          <div class="ads">
            <div class="akv">
              <div>
                <span class="ak">Daily digest</span>
                <span class="av">
                  <Toggle class="u-switch" checked={!!policy().daily_digest} aria-label="Daily digest" onCheckedChange={(on: boolean) => void set({ daily_digest: on })}>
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
                SMS from my number
                <span class="aq" id="as-sms-h"><bdi>Reaches your assistant as you. Anyone can send an SMS in your name.</bdi></span>
              </span>
              <span class="av">
                <Toggle class="u-switch" checked={!!policy().owner_sms} aria-label="SMS from my number" aria-describedby="as-sms-h" onCheckedChange={(on: boolean) => void set({ owner_sms: on })}>
                  <i />
                </Toggle>
              </span>
            </div>
          </div>
        </div>
      </Show>
      <div class="ads">
        <h3>Per channel</h3>
        <div class="akv">
          <For each={ctx.d.channels()} keyed={(c) => str(c.name)}>
            {(c) => (
              <div>
                <span class="ak">{ctx.label(str(c().name))}</span>
                <span class="av">
                  <Sel
                    value={str((c().line as Row | undefined)?.unknown)}
                    options={lineOpts()}
                    label={`New senders on ${ctx.label(str(c().name))}`}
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
