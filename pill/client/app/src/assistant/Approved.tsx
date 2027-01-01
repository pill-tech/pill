// Approved: the channel filter as the list's first row ("All channels", a menu
// named Channel), then You (one row: Owner, and every channel you write from), Trusted,
// Read only, Fine-tuned and Blocked. One row per person: a person's agent is on
// their own page, never a contact of its own. A group is told apart by its icon
// and its line ("Telegram group, 4 people") and is never named by one member's
// number (R5). A contact's page (R3): the name, renamed in place, where they
// write from, the facts (Access, Style, Last message), "Channels" with "Open
// chat" on every channel of every contact who is not blocked, the owner on each
// of theirs included, with or without messages yet (R11); a group's "People".
// Under them, every shipped control stays (B2): Access and Where it runs,
// Agent, How it writes on each channel, Changes, adding your contact on another channel,
// Agent-to-agent communication, the contact's thread with its search, then
// Block beside Remove. A blocked contact's Unblock sits with what blocking does.

import { For, Match, Show, Switch, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import { isImeComposing } from "../kit/ime";
import type { JSX } from "@solidjs/web";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { Switch as Toggle } from "@ui-sdk/solid/switch";
import type { Row } from "@pill/sync";
import { ASSISTANT_NAME, Ic, str } from "../ui";
import { Menu } from "../kit/Menu";
import { go, hashOf, openChat, openThread } from "../route";
import { contactWiki, wikiPlace } from "../wiki/scope";
import { read, status, useRows } from "../sync";
import { onHubSwitch } from "../shell/hubSwitch";
import { useChats } from "../shell/Sidebar";
import { StyleField } from "../chat/StyleField";
import { cardsOnHub } from "../chat/cardsData";
import { DEFAULT_STYLE, ownOn, presetName, styleFor, styleOf } from "../chat/chat";
import type { Style } from "../chat/chat";
import { current, refocus, useAs } from "./Assistant";
import { act, auditOf, readLatest, readThread, useWikiDocs, usingFixture } from "./data";
import type { AssistantData, ContactThread, ThreadMessage, ThreadPage } from "./data";
import { HANDLE_FIELD, PUBLIC_CARDS_NAME, TIER_NAME, accessArg, capsOf, channelKind, clockOf, contactThreadMoves, dayHeading, dayMonth, docsLine, handleRefusal, hiveMindOf, hiveMindWords, latestUnskipped, lineIcon, liveReads, memberWikis, memberWikisLine, movedRoots, normalHandle, privacyNote, pressSaver, privateOf, publicCardsArgs, publicCardsNote, publicCardsOffered, publicCardsOn, publicCardsSaid, removeWords, capsSaver, seedFineTune, stampOf, tierOf, when, wikiModeOf, withEarlier, withLatest } from "./logic";
import type { CapKey, CapValue, Caps, CapsSaver, Choice, LiveReads, ThreadMove, Tier } from "./logic";
import { AccessChoice, Badge, Changes, DoNow, GROUP_CHAT, NO_CHAT, NameInPlace, PEOPLE_HINT, Pic, Sel, WhereItRuns, groupLine, memberShown, nameShown, openChatName, say } from "./parts";
import { hasFeature } from "../features";
import { offline, useSelfOnly } from "./Lines";
import { AssistantAvatar } from "./AssistantAvatar";
import { FindBar, FindButton } from "../thread/search/FindBar";
import { useThreadSearch } from "../thread/search/useThreadSearch";
import { matchesIn } from "../thread/search/model";
import type { FindHit } from "../thread/search/model";
import { shownAddress } from "../settings/channelPlugins";
import { isGroup, listedMembers, memberNamesOf, namesMembers, namesSender, sendersOf } from "../chat/parts";
import { SenderName, namedAt, senderNaming } from "../chat/SenderName";
import type { Naming } from "../chat/parts";
import { isGroup as hubGroup, memberNameArgs, membersOfRow, renameArgs, sameHandle, senderAside, senderHover, senderLabel, senderParts } from "../chat/group";
import { contentLang } from "../i18n/contentLang";
import { midSentence } from "../asks/saidWith";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/assistant";
import { joinFacts, joinList } from "../i18n/join";

const GROUPS = [
    ["owner", "assistant.w.you"],
  ["trusted", "assistant.tier.trusted"],
  ["read_only", "assistant.tier.readOnly"],
  ["custom", "assistant.tier.tuned"],
  ["blocked", "assistant.tier.blocked"],
] as const satisfies ReadonlyArray<readonly [Tier, string]>;
/** An owner identity's key in the address: the owner's nth channel address. */
const youKey = (i: number) => `you-${i}`;
/** Which of your channels a `you-N` address opens: N, held inside the channels you have (a stale N, or none, is the
 * first). The switcher's value, Style's channel and Chat all read this one number. */
export const youLine = (sel: string | null | undefined, count: number): number => {
  const n = /^you-(\d+)$/.exec(sel ?? "")?.[1];
  const i = n === undefined ? 0 : Number(n);
  return i >= 0 && i < count ? i : 0;
};
/** A group on any channel: its address is a `group_id` (the chat's one check, `chat/parts.ts`). */
const isGroupContact = (c: Row) => isGroup(c);
const addresses = (c: Row | undefined) => ((c?.addresses as Row[] | undefined) ?? []);
/**
 * An address as a contact's page shows it: never a provider's opaque id (WhatsApp's `user:…` once it links, Telegram's
 * numeric ids), never a group's, and never the contact's own name again.
 */
const shownFor = (c: Row, a: Row | undefined) => {
  const s = isGroupContact(c) ? "" : shownAddress(a);
  return s === str(c.name) ? "" : s;
};
/** The Approved list's every channel, as its channel choice names it: never a channel's own name. */
const ALL = "*";
/** A contact's name as drawn: a group with no title of its own reads "Group chat", never a member's number. */
/** A contact (or group) by name, as their page and the phone's bar say it. */
export const nameOf = (c: Row | undefined) => (c ? nameShown(str(c.name), isGroupContact(c), str(addresses(c)[0]?.address)) : "");
/** A group's members, where the hub's row carries them (gap G44): the one reading, `listedMembers` in `chat/parts.ts`. */
const membersOf = (c: Row): string[] => listedMembers(c);
/** Where a contact writes from, as its page and its row say it, each line named as `label` names it. */
function fromOf(c: Row, label: (line: string) => string): string {
  const as = addresses(c);
  const ch = label(str(as[0]?.channel));
  if (isGroupContact(c)) return groupLine(ch, membersOf(c).length || null);
  if (as.length > 1) return joinList(as.map((a) => label(str(a.channel))));
  const shown = shownFor(c, as[0]);
  return shown ? joinFacts([ch, shown]) : ch;
}
/** A style as a command sends it: left out, the channel's holds. */
const sentStyle = (s: Style | null) => (s ? (s.instructions ? { preset: s.preset, instructions: s.instructions } : { preset: s.preset }) : undefined);

export function approvedFirst(d: AssistantData): string | null {
  const owner = d.contacts().find((c) => tierOf(c) === "owner");
  if (owner && addresses(owner).length) return youKey(0);
  return str(d.contacts().find((c) => tierOf(c) !== "owner")?.id) || null;
}

export function ApprovedList(): JSX.Element {
  const ctx = useAs();
  // Split by channel: all of them, or the people on one.
  const [on, setOn] = createSignal(ALL);
  const names = createMemo(() => ctx.d.channels().map((c) => str(c.name)));
  const channel = () => (names().includes(on()) ? on() : "");
  const reached = (c: Row) => !channel() || addresses(c).some((a) => str(a.channel) === channel());
  const by = createMemo(() => {
    const out = new Map<Tier, Row[]>();
    for (const c of ctx.d.contacts()) {
      const t = tierOf(c);
      if (t === "owner" || !reached(c)) continue;
      out.set(t, [...(out.get(t) ?? []), c]);
    }
    return out;
  });
  // Your own rows keep their place in the address (`you-<n>`) whichever channel is shown.
  const yours = createMemo(() => addresses(ctx.owner()).map((a, i) => ({ a, i })).filter(({ a }) => !channel() || str(a.channel) === channel()));
  const last = (id: string) => ctx.d.last().get(id);
  return (
    <>
    <Show when={names().length > 1}>
      <div class="achf">
        <Menu
          label={t("assistant.approved.channelIs", { channel: channel() ? ctx.label(channel()) : t("assistant.allChannels") })}
          triggerClass="ait achfb"
          trigger={
            <>
              <Ic i="i-list" class="ic" />
              <span class="al1">
                <span class="anm">{channel() ? ctx.label(channel()) : t("assistant.allChannels")}</span>
              </span>
              <Ic i="i-down" class="ic achv" />
            </>
          }
          items={[{ value: ALL, label: t("assistant.allChannels"), checked: !channel() }, ...names().map((n) => ({ value: n, label: ctx.label(n), checked: channel() === n }))]}
          onSelect={(v) => setOn(v)}
        />
      </div>
    </Show>
    <For each={GROUPS}>
      {([tier, name]) => (
        <Show when={tier === "owner" ? yours().length > 0 : (by().get(tier)?.length ?? 0) > 0}>
          <div class="alg" data-group={tier}>
            <h2 class="alab">
              {t(name)}
              {/* You are one row, so your group has no count; every other group counts its people. */}
              <Show when={tier !== "owner"}>
                <span class="rc num">{by().get(tier)?.length ?? 0}</span>
              </Show>
            </h2>
            <ul>
              <Show
                when={tier === "owner"}
                fallback={
                  <For each={by().get(tier) ?? []} keyed={(c) => str(c.id)}>
                    {(c) => (
                      <li>
                        <button type="button" class="ait" data-id={str(c().id)} aria-current={current(ctx, str(c().id))} onClick={() => ctx.pick("approved", str(c().id))}>
                          <Pic name={nameOf(c())} group={isGroupContact(c())} />
                          <span class="al1">
                            <span class="anm" dir="auto">{nameOf(c())}</span>
                          </span>
                          <span class="aat num"><bdi>{when(last(str(c().id))?.at)}</bdi></span>
                          <Show when={last(str(c().id))?.text || tier === "blocked"}>
                            <span class="al2" dir="auto">{tier === "blocked" ? t("assistant.approved.dropped") : last(str(c().id))!.text}</span>
                          </Show>
                          <span class="al3">
                            <span>
                              {isGroupContact(c())
                                ? groupLine(ctx.label(str(addresses(c())[0]?.channel)), membersOf(c()).length || null)
                                : ctx.label(str((addresses(c()).find((a) => !channel() || str(a.channel) === channel()) ?? addresses(c())[0])?.channel))}
                            </span>
                          </span>
                        </button>
                      </li>
                    )}
                  </For>
                }
              >
                {/* One row for you, whichever of your channels you write from (UX-15): Owner once, then the channels. Its
                    address names the first channel shown, and it is current on the page of any of yours. */}
                <li>
                  <button
                    type="button"
                    class="ait"
                    data-id={youKey(yours()[0]?.i ?? 0)}
                    aria-current={current(ctx, /^you-\d+$/.test(ctx.sel() ?? "") ? ctx.sel()! : youKey(yours()[0]?.i ?? 0))}
                    onClick={() => ctx.pick("approved", youKey(yours()[0]?.i ?? 0))}
                  >
                    <Pic name={t("assistant.w.you")} />
                    <span class="al1">
                      <span class="anm">{t("assistant.w.you")}</span>
                    </span>
                    <span class="aat num"><bdi>{when(last(str(ctx.owner()?.id))?.at)}</bdi></span>
                    <Show when={last(str(ctx.owner()?.id))}>
                      <span class="al2" dir="auto">{last(str(ctx.owner()?.id))!.text}</span>
                    </Show>
                    <span class="al3">
                      <Badge kind="owner" icon="i-key">
                        {t("assistant.owner")}
                      </Badge>
                      <span>{joinList(yours().map((y) => ctx.label(str(y.a.channel))))}</span>
                    </span>
                  </button>
                </li>
              </Show>
            </ul>
          </div>
        </Show>
      )}
    </For>
    </>
  );
}

export function ApprovedDetail(props: { sel: string }): JSX.Element {
  const ctx = useAs();
  // Your page is one page for all your channels ("you", Assistant.tsx's key): which of them is the address's, read live.
  const you = () => props.sel === "you" || /^you-\d+$/.test(props.sel);
  const c = createMemo(() => (you() ? ctx.owner() : ctx.d.contacts().find((x) => str(x.id) === props.sel)));
  // The contact's page reads its row through this, never through the `<Show>`'s accessor: when the contact goes (removed,
  // or the stand-in swapped) while its page is open, what its page computes in that same flush reads the row it last had
  // rather than a stale read of a `<Show>` that has gone false, which throws and halts every later redraw. Another
  // contact's page never starts from it: the `<Show>` mounts a page only while `c()` is a row, and then `shown()` is it.
  const shown = createMemo<Row | undefined>((prev) => c() ?? prev);
  return (
    <Show when={c()} fallback={<p class="aempty"><bdi>{t("assistant.approved.noOne")}</bdi></p>}>
      <Contact c={shown()!} line={you() ? youLine(ctx.sel(), addresses(shown()!).length) : 0} />
    </Show>
  );
}

function Contact(props: { c: Row; line: number }): JSX.Element {
  const ctx = useAs();
  const chats = useChats();
  const [view, setView] = createSignal<"settings" | "thread">("settings");
  const [src, setSrc] = createSignal<"messages" | "agent">("messages");
  const id = () => str(props.c.id);
  const tier = () => tierOf(props.c);
  // Fine-tune's saves, one queue a contact (Review 1, P2-1): an edit shows at once and is saved after the one before it
  // is answered, from that contact's row as it is then, never from a row read before an earlier save landed.
  const [capsTick, setCapsTick] = createSignal(0, { ownedWrite: true });
  const savers = new Map<string, CapsSaver>();
  const saverOf = (cid: string): CapsSaver => {
    let saver = savers.get(cid);
    if (!saver) {
      const send = async (c: Caps) => {
        const name = nameOf(rowOf(cid));
        const out = await act("assistant.contact.set_tier", { contact: cid, access: accessArg("custom", c) });
        if (!out.ok) sayRefused(name, out.reason);
        return out;
      };
      saver = capsSaver(send, () => setCapsTick((n) => n + 1), () => Number(rowOf(cid)?.rev ?? 0));
      savers.set(cid, saver);
    }
    return saver;
  };
  onCleanup(onHubSwitch(() => savers.forEach((s) => s.forget())));
  const rowOf = (cid: string) => ctx.d.contacts().find((x) => str(x.id) === cid) ?? (str(props.c.id) === cid ? props.c : undefined);
  const hubCapsOf = (cid: string) => {
    const row = rowOf(cid);
    return capsOf(tierOf(row), (row?.access as Row | undefined)?.caps);
  };
  const caps = () => (capsTick(), saverOf(id()).shown(capsOf(tier(), (props.c.access as Row | undefined)?.caps)));
  // Only on a hub with cards on (its welcome says so), and for a contact whose conversation makes them.
  const sharesCards = () => cardsOnHub() && publicCardsOffered(tier(), caps());
  const agent = () => (props.c.access as Row | undefined)?.agent as Row | undefined;
  // A group is called by its whole name; a person by their first.
  const first = () => (isGroupContact(props.c) ? nameOf(props.c) : str(props.c.name).split(" ")[0]!.replace(/'s$/, "") || "them");
  const addr = () => addresses(props.c)[props.line] ?? addresses(props.c)[0];
  const since = () => Number((props.c.access as Row | undefined)?.approved_at ?? 0);
  const history = createMemo(() => ctx.d.audit().filter((e) => str((e.subject as Row | undefined)?.id) === id()));
  const chat = () => chats().find((x) => x.contact === id() && x.threads.length > 0);
  // Your conversation is the workspace's own assistant thread, on whichever of your channels you write from.
  const ownChat = () => (tier() === "owner" && str(ctx.d.workspace()?.assistant_thread) && str(addr()?.channel) ? () => openChat(str(addr()?.channel), id()) : null);
  const opensChat = () => ownChat() ?? (chat() ? () => openChat(chat()!.channel, chat()!.contact) : null);
  const setTier = async (x: Choice) => {
    // Read before the change: the preset clears it, and the page may show someone else by the time the hub answers.
    const [name, wasPrivate] = [nameOf(props.c), caps().private_from_contacts];
    const out = await act("assistant.contact.set_tier", { contact: id(), access: accessArg(x, x === "custom" ? seedFineTune(tier(), (props.c.access as Row | undefined)?.caps) : null) });
    if (!out.ok) return (say(out.reason), false);
    say(t("assistant.approved.setTo", { name, tier: TIER_NAME[x] }), auditOf(out), privacyNote(x, wasPrivate));
    return true;
  };
  const setCap = (k: CapKey, v: CapValue) => {
    const cid = id();
    return saverOf(cid).edit(() => hubCapsOf(cid), k, v);
  };
  const moveTo = async (v: string) => {
    const out = await act("assistant.contact.update", { contact: id(), runs_at: v });
    if (!out.ok) say(out.reason);
    return out.ok;
  };
  /** Whether an SMS in their name is taken as theirs. Asked of someone with a number who does more than chat, on a hub that holds one. */
  const smsIn = () => (props.c.access as Row | undefined)?.sms === true;
  const takesSms = () => hasFeature("owner_sms_policy") && !group() && (smsIn() || ((tier() === "trusted" || tier() === "custom") && addresses(props.c).some((a) => str(a.kind) === "phone")));
  const setSms = async (on: boolean) => {
    const name = nameOf(props.c);
    const out = await act("assistant.contact.update", { contact: id(), sms: on });
    if (!out.ok) return void sayRefused(name, out.reason);
    say(on ? t("assistant.approved.smsIn", { name }) : t("assistant.approved.smsWaits", { name }), auditOf(out));
  };
  const block = async () => {
    // Read before the change, as `setTier` does; and the focus moves only while this one is still open.
    const [name, here] = [nameOf(props.c), ctx.stay()];
    const out = await act("assistant.contact.block", { contact: id() });
    say(out.ok ? t("assistant.approved.blocked", { name }) : out.reason, auditOf(out));
    if (out.ok && here()) refocus();
  };
  const unblock = async () => {
    const [name, here] = [nameOf(props.c), ctx.stay()];
    const out = await act("assistant.contact.set_tier", { contact: id(), access: accessArg("read_only", null) });
    say(out.ok ? t("assistant.approved.setReadOnly", { name }) : out.reason);
    // As Block does: the blocked section folds away, so focus goes on rather than to the page's body (m6).
    if (out.ok && here()) refocus();
  };
  // Remove asks once more, in place: a slip beside Block never removes anyone by itself.
  const [removing, setRemoving] = createSignal(false, { ownedWrite: true });
  // On the contact itself, not its row: an effect runs its apply on every run of its source (Solid 2.0 effects never
  // compare), so a getter over the live row would fold the confirmation back at each of the row's updates.
  const cid = createMemo(id);
  createEffect(cid, () => void setRemoving(false));
  let sure: HTMLDivElement | undefined;
  let removeBtn: HTMLButtonElement | undefined;
  /** Cancel puts focus back on Remove, drawn again once the confirmation folds away. */
  const cancelRemove = () => {
    setRemoving(false);
    const back = () => removeBtn?.isConnected && removeBtn.focus();
    queueMicrotask(() => (back(), requestAnimationFrame(() => document.activeElement !== removeBtn && back())));
  };
  const askRemove = () => {
    setRemoving(true);
    queueMicrotask(() => sure?.querySelector<HTMLButtonElement>("button")?.focus());
  };
  const remove = async () => {
    const [name, here] = [nameOf(props.c), ctx.stay()];
    const out = await act("contact.remove", { contact: id() });
    say(out.ok ? t("assistant.approved.removed", { name }) : out.reason);
    if (!out.ok) return;
    if (here()) (ctx.pick("approved", null), refocus());
    // Back on the list, the row that had the focus went with the contact: only then does the list take it.
    else refocus(null, true);
  };
  const openAgent = () => {
    setSrc("agent");
    setView("thread");
  };
  const owner = () => tier() === "owner";
  const blocked = () => tier() === "blocked";
  const group = () => isGroupContact(props.c);
  // A group as the hub tells one for its wiki (`Contact::is_group`: every address a group's id). One with a person's
  // address too is a person to the hub, with a wiki Remove deletes; this decides the Wiki row, Member wikis and Remove.
  const wikiGroup = () => hubGroup(props.c);
  // A person's own wiki (the owner's among them): its docs. A group holds none: it uses its people's.
  const docs = useWikiDocs(() => (wikiGroup() ? null : id()));
  const lastMsg = () => ctx.d.last().get(id());
  // The style on the channel shown: theirs there, else the channel's, else Texting.
  const styleHere = () => presetName(styleFor(props.c, ctx.line(str(addr()?.channel))).preset);
  /** A rename: `assistant.contact.update { contact, name }`; the hub's reason when it refuses, else nothing. */
  // An emptied name, or the one it has, sends nothing (main's `renameArgs`): the hub keeps every contact named.
  const rename = async (text: string) => {
    const args = renameArgs(id(), text, str(props.c.name));
    if (!args) return null;
    const out = await act("assistant.contact.update", args);
    if (!out.ok) return out.reason;
    say(t("assistant.chat.renamedTo", { name: args.name }), auditOf(out));
    return null;
  };
  // The channels a chat opens on: the owner's, their own line shown first; anyone else's, each of theirs.
  const chatLines = () => (owner() ? addresses(props.c).map((a, i) => ({ a, i })).sort((x, y) => (x.i === props.line ? -1 : y.i === props.line ? 1 : 0)).map((x) => x.a) : addresses(props.c));
  return (
    <>
      {/* data-rn: the head holds Rename (anyone's page but yours), so the phone's head rules need no :has(). */}
      <div class="adh" data-rn={owner() ? undefined : ""}>
        <Pic name={nameOf(props.c)} group={group()} size="xl" />
        <div>
          <Show when={!owner()} fallback={<h2 tabindex="-1">{t("assistant.w.you")}</h2>}>
            <NameInPlace heading shown={nameOf(props.c)} value={str(props.c.name)} hold={group() ? GROUP_CHAT() : ""} save={rename} />
          </Show>
          <div class="ameta">
            <Show when={owner()}>
              <Badge kind="owner" icon="i-key">
                {t("assistant.owner")}
              </Badge>
            </Show>
            <Show when={agent()}>
              <Badge kind="ag" icon="i-cmd">
                {t("assistant.approved.agentLinked")}
              </Badge>
            </Show>
            {/* Kept private from other contacts (AHM-S4): said beside their name, wherever their page is opened from. */}
            <Show when={!blocked() && privateOf(props.c)}>
              <Badge kind="pv" icon="i-lock">
                {t("assistant.approved.private")}
              </Badge>
            </Show>
            <span><bdi>{fromOf(props.c, ctx.label)}</bdi></span>
            <Show when={!owner() && since()}>
              <span>{t("assistant.approved.since", { date: dayMonth(since()) })}</span>
            </Show>
          </div>
        </div>
      </div>
      {/* Your channels are one row in the list (UX-15): here, one of them is the page's, for its Style and its Chat. */}
      <Show when={owner() && addresses(props.c).length > 1}>
        <div class="ads ayls">
          <SegmentedControl
            class="aseg ayl"
            aria-label={t("assistant.approved.yourChannel")}
            value={String(props.line)}
            onValueChange={(v: string | null) => v !== null && Number(v) !== props.line && ctx.pick("approved", youKey(Number(v)), { replace: true })}
          >
            <For each={addresses(props.c)} keyed={false}>
              {(a, i) => <SegmentedControlItem value={String(i)}>{ctx.label(str(a().channel))}</SegmentedControlItem>}
            </For>
          </SegmentedControl>
        </div>
      </Show>
      <div class="ads" data-sec="facts">
        <dl class="u-facts afacts" aria-label={t("assistant.approved.about")}>
          <div>
            <dt>{t("assistant.access")}</dt>
            <dd>{TIER_NAME[tier()]}</dd>
          </div>
          {/* Whose live chats theirs continues (AHM-S4); yours is every one, so it is not said on your page. */}
          <Show when={!owner() && !blocked()}>
            <div>
              <dt>{t("assistant.hiveMind")}</dt>
              <dd>{hiveMindWords(hiveMindOf(props.c))}</dd>
            </div>
          </Show>
          <Show when={!blocked() && addr()}>
            <div>
              <dt>{t("assistant.style.name")}</dt>
              {/* The channel it is set on, when there is more than one to tell apart (UX-15). */}
              <dd>{addresses(props.c).length > 1 ? t("assistant.approved.styleOn", { style: styleHere(), channel: ctx.label(str(addr()?.channel)) }) : styleHere()}</dd>
            </div>
          </Show>
          <div>
            <dt>{t("assistant.approved.lastMessage")}</dt>
            <dd class="num"><bdi>{lastMsg() ? when(lastMsg()!.at) : t("assistant.approved.noneYet")}</bdi></dd>
          </div>
        </dl>
      </div>
      <div class="ads" data-sec="chats">
        <h3>{t("assistant.channels")}</h3>
        <Show when={!blocked()} fallback={<p class="aq anochat">{NO_CHAT()}</p>}>
          <Show when={chatLines().length > 0} fallback={<p class="aq">{NO_CHAT()}</p>}>
            <ul class="achats">
              <For each={chatLines()} keyed={false}>
                {(a) => {
                  const channel = () => str(a().channel);
                  return (
                    <li>
                      <button type="button" class="ait achat" data-chat={channel()} aria-label={openChatName(nameOf(props.c), ctx.label(channel()), owner())} onClick={() => openChat(channel(), id())}>
                        <span class="apic aplg" aria-hidden="true">
                          <Ic i={lineIcon(channelKind(ctx.line(channel())), channel())} class="ic s" />
                        </span>
                        <span class="al1">
                          <span class="anm">{ctx.label(channel())}</span>
                        </span>
                        <span class="aat ago">
                          {t("assistant.approved.openChat")}
                          <Ic i="i-chev" class="ic" />
                        </span>
                        <Show when={shownFor(props.c, a())}>
                          <span class="al2"><bdi>{shownFor(props.c, a())}</bdi></span>
                        </Show>
                      </button>
                    </li>
                  );
                }}
              </For>
            </ul>
          </Show>
        </Show>
        {/* Your channels are listed once, here; another of yours is added under them (UX-15). */}
        <Show when={owner()}>
          <AddYourLine />
        </Show>
      </div>
      {/* A person's wiki (yours too), one row under Channels; a group has none of its own (Member wikis, under People). */}
      <Show when={!wikiGroup() && !blocked()}>
        <section class="ads" data-sec="wiki" aria-label={owner() ? t("assistant.approved.yourWiki") : t("assistant.wiki")}>
          <ul class="achats">
            <li>
              <a class="ait achat awiki" href={hashOf(wikiPlace(contactWiki(id())))} aria-label={joinFacts([owner() ? t("assistant.approved.openYourWiki") : t("assistant.approved.openWikiOf", { name: nameOf(props.c) }), docsLine(docs())].filter(Boolean))} onClick={(e) => openWiki(e, id())}>
                <Pic icon="i-book" />
                <span class="al1">
                  <span class="anm">{owner() ? t("assistant.approved.yourWiki") : t("assistant.wiki")}</span>
                </span>
                <span class="aat ago">
                  {t("assistant.approved.openWiki")}
                  <Ic i="i-chev" class="ic" />
                </span>
                <span class="al2 num"><bdi>{docsLine(docs())}</bdi></span>
              </a>
            </li>
          </ul>
        </section>
      </Show>
      <Show when={group()}>
        <People c={props.c} />
      </Show>
      <Show when={wikiGroup()}>
        <Show when={!blocked() && wikiModeOf(props.c) !== "off"}>
          <MemberWikis c={props.c} />
        </Show>
      </Show>
      {/* What the shipped page had stays under the drawn facts (B2): its settings, or the contact's thread with its search. */}
      <Show when={!blocked()}>
        <div class="ads aviewh">
          <SegmentedControl class="aseg aview" aria-label={t("assistant.w.view")} value={view()} onValueChange={(v: string | null) => v && setView(v as "settings" | "thread")}>
            <SegmentedControlItem value="settings">{t("assistant.w.settings")}</SegmentedControlItem>
            <SegmentedControlItem value="thread">{t("assistant.approved.chat")}</SegmentedControlItem>
          </SegmentedControl>
        </div>
      </Show>
      {/* A blocked contact has no Settings | Chat to switch with, so its settings (Unblock first) are always drawn. */}
      <Show
        when={view() === "settings" || blocked()}
        fallback={<Thread contact={id()} name={nameOf(props.c)} owner={tier() === "owner"} line={tier() === "owner" ? str(addr()?.channel) : ""} agent={!!agent()} src={src()} onSrc={setSrc} chat={opensChat()} group={group() ? props.c : null} />}
      >
        <Switch>
          <Match when={tier() === "owner"}>
            <YourLines />
          </Match>
          <Match when={tier() === "blocked"}>
            {/* Unblock beside what blocking does, never under a long Changes. */}
            <div class="ads" data-sec="block">
              <div class="alocked">
                <Ic i="i-x" class="ic" />
                <span>{t("assistant.approved.blockedHow")}</span>
              </div>
              <div class="aacts">
                <button type="button" class="btn" onClick={() => void unblock()}>
                  {t("assistant.approved.unblock")}
                </button>
              </div>
            </div>
          </Match>
          <Match when={true}>
            <div class="ads" data-sec="access">
              <h3>{t("assistant.access")}</h3>
              <AccessChoice name={`tier-${id()}`} tier={tier() as Choice} caps={caps()} who={first()} live onTier={setTier} onCap={setCap} afterTools={<Show when={sharesCards()}><PublicCards c={props.c} who={first()} /></Show>} />
              {/* Trusted's comparison is a table, with no place for a switch: its own card under it. */}
              <Show when={tier() === "trusted" && sharesCards()}>
                <ul class="acapl" aria-label={t("assistant.approved.cards")}>
                  <PublicCards c={props.c} who={first()} />
                </ul>
              </Show>
            </div>
            <Show when={takesSms()}>
              <div class="ads" data-sec="sms">
                <div class="akv">
                  <div>
                    <span class="ak">
                      {t("assistant.approved.smsFrom")}
                      <span class="aq" id={`asms-${id()}`}><bdi>{t("assistant.approved.smsFromHow")}</bdi></span>
                    </span>
                    <span class="av">
                      <Toggle class="u-switch" checked={smsIn()} disabled={offline()} aria-label={t("assistant.approved.smsFrom")} aria-describedby={`asms-${id()}`} onCheckedChange={(on: boolean) => void setSms(on)}>
                        <i />
                      </Toggle>
                    </span>
                  </div>
                </div>
              </div>
            </Show>
            <div class="ads" data-sec="place">
              <WhereItRuns name={`place-${id()}`} value={str((props.c.access as Row | undefined)?.runs_at) || null} groups={ctx.groups()} places={ctx.d.places()} nodes={ctx.d.nodes()} localNode={ctx.localNode()} loading={!ctx.d.workspace()} unread={!ctx.d.placesRead()} live onPick={moveTo} />
            </div>
            <Show when={agent()}>
              <div class="ads" data-sec="agent">
                <h3>{t("assistant.w.agent")}</h3>
                <div class="akv">
                  <div>
                    <span class="ak">
                      {t("assistant.approved.agentOf", { name: first() })}
                      <Show when={str(agent()!.note)}>
                        <span class="aq">{str(agent()!.note)}</span>
                      </Show>
                    </span>
                    <span class="av">
                      <button type="button" class="btn" onClick={openAgent}>
                        <Ic i="i-bubble" class="ic" />
                        {t("assistant.approved.conversation")}
                      </button>
                    </span>
                  </div>
                </div>
              </div>
            </Show>
          </Match>
        </Switch>
        <Show when={tier() !== "owner" && tier() !== "blocked" && addresses(props.c).length > 0}>
          <TheirChannels c={props.c} />
        </Show>
        <Show when={tier() !== "owner"}>
          <div class="ads">
            <h3>{t("assistant.approved.changes")}</h3>
            <Changes entries={history()} nodes={ctx.d.nodes()} localNode={ctx.localNode()} />
            <Show
              when={removing()}
              fallback={
                <div class="aacts" data-sec={blocked() ? undefined : "block"}>
                  <Show when={!blocked()}>
                    <DoNow label={t("assistant.block")} aria-label={t("assistant.approved.blockWho", { name: nameOf(props.c) })} onAct={block} />
                  </Show>
                  <button type="button" class="btn ghost" ref={(el) => (removeBtn = el)} aria-label={t("assistant.approved.removeWho", { name: nameOf(props.c) })} onClick={askRemove}>
                    {t("assistant.w.remove")}
                  </button>
                </div>
              }
            >
              <div class="aacts arm" ref={sure} role="group" aria-label={t("assistant.approved.removeAsk", { name: nameOf(props.c) })} aria-describedby={`arw-${id()}`}>
                {/* What Remove takes with it: a person's wiki goes with them; a group's people keep theirs. */}
                <p class="aq arw" id={`arw-${id()}`}>
                  {removeWords(nameOf(props.c), wikiGroup(), docs().all)}
                </p>
                <DoNow label={t("assistant.approved.removeContact")} onAct={remove} />
                <button type="button" class="btn ghost" onClick={cancelRemove}>
                  {t("assistant.w.cancel")}
                </button>
              </div>
            </Show>
          </div>
        </Show>
      </Show>
    </>
  );
}

/** A change to a contact refused: whose it was, as another's page may be open by then, over the hub's reason. */
function sayRefused(name: string, reason: string): void {
  say(t("assistant.approved.couldntUpdate", { name }), undefined, reason);
}

/** Bumped as a press on a contact's public cards switch goes out and ends. */
const [cardPressTick, setCardPressTick] = createSignal(0, { ownedWrite: true });
/** Presses on their way, for every contact: the details are drawn anew for each one opened, so none is kept there. */
const cardPresses = pressSaver(
  async (contact, on) => {
    const out = await act("contact.update", publicCardsArgs(contact, on));
    return out.ok ? { ok: true, rev: out.rev, entry: auditOf(out) } : out;
  },
  sayRefused,
  () => setCardPressTick((n) => n + 1),
  (name, on, entry) => say(publicCardsSaid(name, on), entry),
);
onHubSwitch(() => cardPresses.forget());

/**
 * Whether a contact's conversation may share public pill.link cards (PC-4): on until the owner turns it off. A row of a
 * capability list (`.acapl`): Fine-tune's own, or Trusted's card under its table.
 */
function PublicCards(props: { c: Row; who: string }): JSX.Element {
  const id = () => str(props.c.id);
  const on = () => (cardPressTick(), cardPresses.shown(id(), publicCardsOn(props.c), Number(props.c.rev ?? 0)));
  return (
    <li data-cap="public_cards">
      <span class="acn">
        <b>{PUBLIC_CARDS_NAME()}</b>
        <Show when={on()}>
          <span class="aq" id={`apc-${id()}`}>
            {publicCardsNote(hubGroup(props.c))}
          </span>
        </Show>
      </span>
      <Toggle class="u-switch" checked={on()} disabled={offline()} aria-label={t("assistant.forWho", { what: PUBLIC_CARDS_NAME(), who: props.who })} aria-describedby={on() ? `apc-${id()}` : undefined} onCheckedChange={(v: boolean) => cardPresses.press(id(), v, nameOf(props.c))}>
        <i />
      </Toggle>
    </li>
  );
}

/** A contact's wiki opened in place (`#/assistant/wiki/<contact>`); a new tab or window takes the address as it is. */
function openWiki(e: MouseEvent, contact: string): void {
  if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0) return;
  e.preventDefault();
  go(wikiPlace(contactWiki(contact)));
}

/**
 * A group's people's wikis (it has none of its own): one line for how it uses them, Trusted read and write, a read-only
 * group only reads its read-only people's; then a row for each one it reaches, opening that person's wiki.
 */
function MemberWikis(props: { c: Row }): JSX.Element {
  const ctx = useAs();
  const mode = () => wikiModeOf(props.c);
  const members = createMemo(() => memberWikis(props.c, ctx.d.contacts(), (channel) => str((ctx.line(channel)?.member_address as Row | undefined)?.address)));
  return (
    <div class="ads" data-sec="member-wikis">
      <h3>{t("assistant.approved.memberWikis")}</h3>
      <p class="aq"><bdi>{memberWikisLine(mode())}</bdi></p>
      <Show when={members().length > 0} fallback={<p class="aq"><bdi>{t("assistant.approved.noWikis")}</bdi></p>}>
        <ul class="achats amwk">
          <For each={members()} keyed={(m) => m.id}>
            {(m) => <MemberWikiRow id={m().id} name={m().owner ? t("assistant.w.you") : m().name} owner={m().owner} />}
          </For>
        </ul>
      </Show>
    </div>
  );
}

/** One person's wiki a group reaches: their name, how many docs, "Open wiki". */
function MemberWikiRow(props: { id: string; name: string; owner: boolean }): JSX.Element {
  const docs = useWikiDocs(() => props.id);
  const label = () => (props.owner ? t("assistant.approved.yourWiki") : t("assistant.approved.wikiOf", { name: props.name }));
  return (
    <li>
      <a class="ait achat awiki" data-id={props.id} href={hashOf(wikiPlace(contactWiki(props.id)))} aria-label={joinFacts([props.owner ? t("assistant.approved.openYourWiki") : t("assistant.approved.openThis", { name: label() }), docsLine(docs())].filter(Boolean))} onClick={(e) => openWiki(e, props.id)}>
        <Pic name={props.name} />
        <span class="al1">
          <span class="anm">{label()}</span>
        </span>
        <span class="aat ago">
          {t("assistant.approved.openWiki")}
          <Ic i="i-chev" class="ic" />
        </span>
        <span class="al2 num"><bdi>{docsLine(docs())}</bdi></span>
      </a>
    </li>
  );
}

/**
 * How the assistant writes to a contact on each of their channels (As channel until set), and in which voice where
 * the channel speaks. The way into each chat is the "Channels" rows above ("Open chat").
 */
function TheirChannels(props: { c: Row }): JSX.Element {
  const ctx = useAs();
  const plugins = useRows("plugin", () => ({ kind: "plugin" }));
  const name = () => nameOf(props.c);
  const id = () => str(props.c.id);
  const voices = (channel: string) => {
    const c = ctx.line(channel);
    const p = plugins().find((x) => x.id === (c?.plugin ?? c?.kind));
    return !!(p?.offers as Row | undefined)?.voices;
  };
  const set = async (command: string, args: Record<string, unknown>) => {
    const out = await act(command, args);
    if (!out.ok) say(out.reason);
  };
  return (
    <div class="ads" data-sec="channels">
      <h3>{t("assistant.approved.howItWrites")}</h3>
      <ul class="achl">
        <For each={addresses(props.c)} keyed={false}>
          {(a) => {
            const channel = () => str(a().channel);
            const own = () => ownOn(props.c, channel());
            const inherits = () => styleOf(ctx.line(channel())?.style) ?? DEFAULT_STYLE;
            return (
              <li class="achi">
                <div class="achh">
                  <b>{ctx.label(channel())}</b>
                  <Show when={shownFor(props.c, a())}>
                    <span class="aq"><bdi>{shownFor(props.c, a())}</bdi></span>
                  </Show>
                </div>
                <StyleField
                  of={t("assistant.approved.nameOn", { name: name(), channel: channel() })}
                  value={own().style}
                  inherits={inherits()}
                  onChange={(s) => void set("contact_channel.style_set", { contact: id(), channel: channel(), style: sentStyle(s) })}
                  voice={voices(channel()) ? { value: own().voice, onChange: (v) => void set("contact_channel.voice_set", { contact: id(), channel: channel(), voice: v ?? undefined }) } : undefined}
                />
              </li>
            );
          }}
        </For>
      </ul>
    </div>
  );
}

/**
 * A group's people (R5): everyone in it, each by the name their messages show, over the handle. Where the hub takes a
 * member's name (G44: the row's `members`, each with the `name` given in this group), a member's row ends in "Rename",
 * or "Name" while only the handle is known, and a name given saves as `assistant.contact.update { contact,
 * member_names: [{ channel, address, kind, name }] }` (`memberNameArgs`; an empty name clears it). On a hub that sends
 * no members, nothing is listed; on one that takes no names, the handles are read only. The owner is "You" and is not
 * named here. A provider's own id for someone (Telegram's numeric `user_id`, WhatsApp's `user:…`) is never shown, as the
 * chat's People has it (`memberShown`): unnamed, they are Someone, with no handle under the name nor in the field.
 */
function People(props: { c: Row }): JSX.Element {
  const ctx = useAs();
  // Who wrote in the group (`via_from` on its stored messages), for a hub whose row lists no members (gap G44): the
  // chat reads the same, so the page and the chat name the same people.
  const [heard, setHeard] = createSignal<string[]>([], { ownedWrite: true });
  // The kind of address each of them wrote from (`via_from.kind`), read with them: a hub that lists no members still
  // tells a provider's id apart.
  const [heardKinds, setHeardKinds] = createSignal<Map<string, string>>(new Map(), { ownedWrite: true });
  // Read once for each contact that needs it: the key is the contact and whether the hub lists its members, so a row
  // that changes for any other reason sends no second 200-message read.
  const fallbackFor = createMemo(() => (listedMembers(props.c).length ? "" : str(props.c.id)));
  // Only the latest read is taken: an answer for a contact (or a need) that has since changed is dropped.
  let asked = 0;
  createEffect(fallbackFor, (contact) => {
    const mine = ++asked;
    if (!contact) return void (setHeard([]), setHeardKinds(new Map()));
    void read<Row>("assistant.contact.thread", { contact, view: "messages", limit: 200 })
      .then((got) => {
        if (mine !== asked) return;
        const pieces = ((got.threads as Row[] | undefined) ?? []).flatMap((t) => (Array.isArray(t.pieces) ? (t.pieces as unknown[]) : []));
        const who = [...sendersOf(pieces).values()].filter((x) => x.from);
        setHeard([...new Set(who.map((x) => x.from))]);
        setHeardKinds(new Map(who.filter((x) => x.kind).map((x) => [x.from, x.kind!])));
      })
      .catch(() => mine === asked && (setHeard([]), setHeardKinds(new Map())));
  });
  const members = () => (listedMembers(props.c).length ? listedMembers(props.c) : heard());
  const given = createMemo(() => memberNamesOf(props.c));
  // The group's line: the owner's own address on it is "You" too (`member_address`), as the hub tells senders apart.
  const line = () => str(addresses(props.c)[0]?.channel);
  const naming = (): Naming => ({
    names: given(),
    own: [...addresses(ctx.owner()).map((a) => str(a.address)), str((ctx.line(line())?.member_address as Row | undefined)?.address)].filter(Boolean),
    contacts: ctx.d.contacts().filter((x) => tierOf(x) !== "owner"),
  });
  // The name the line last showed for them (`seen_name`), as the chat's People reads it (`membersOf`): one known only
  // by it is listed by it, never by the bare handle.
  const seen = (h: string) => membersOfRow(props.c).find((m) => sameHandle(m.address, h))?.seen_name ?? "";
  // The kind of address the row keeps them by, else the one they wrote from: what tells a provider's id apart.
  const kindOf = (h: string) => membersOfRow(props.c).find((m) => sameHandle(m.address, h))?.kind ?? heardKinds().get(h);
  const shown = (h: string) => memberShown(h, kindOf(h), naming(), seen(h));
  // One person named (or, empty, their name cleared) as the hub takes it: by their line, address and kind.
  const save = async (handle: string, text: string) => {
    const member = membersOfRow(props.c).find((m) => sameHandle(m.address, handle)) ?? { channel: line(), address: handle };
    const names = memberNameArgs(str(props.c.id), member, text)?.member_names;
    if (!names) return null;
    const out = await act("assistant.contact.update", { contact: str(props.c.id), member_names: names });
    if (!out.ok) return out.reason;
    say(text ? t("assistant.chat.nameSaved") : t("assistant.chat.nameCleared"), auditOf(out));
    return null;
  };
  // With no one to list, the section is left out: it never promises people the hub cannot name.
  return (
    <Show when={members().length > 0}>
      <div class="ads" data-sec="people">
        <h3>{t("assistant.chat.members")}</h3>
        <p class="aq"><bdi>{PEOPLE_HINT()}</bdi></p>
        <ul class="amems">
          <For each={members()} keyed={false}>
            {(h) => {
              const name = () => shown(h()).name;
              const you = () => name() === t("assistant.w.you") && !given().get(h());
              const known = () => shown(h()).known;
              // The handle under the name: never a provider's id.
              const hand = () => shown(h()).handle;
              return (
                <li class="amem" data-h={h()}>
                  <Show
                    when={namesMembers(props.c) && !you()}
                    fallback={
                      <span class="amemn">
                        <b>{name()}</b>
                        <Show when={known() && hand()}>
                          <span class="aq"><bdi>{hand()}</bdi></span>
                        </Show>
                      </span>
                    }
                  >
                    <MemberName handle={hand()} shown={name()} value={given().get(h()) ?? ""} known={known()} save={(t) => save(h(), t)} />
                  </Show>
                </li>
              );
            }}
          </For>
        </ul>
      </div>
    </Show>
  );
}

/**
 * A member's row: the name over the handle, ending in "Rename" or "Name"; pressed, a field for the name in place. `handle`
 * is the one that may be shown: empty for a provider's id, when neither line under the name is drawn.
 */
function MemberName(props: { handle: string; shown: string; value: string; known: boolean; save: (text: string) => Promise<string | null> }): JSX.Element {
  const [open, setOpen] = createSignal(false, { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  let input: HTMLInputElement | undefined;
  let row: HTMLButtonElement | undefined;
  const close = () => (setOpen(false), setWhy(""), queueMicrotask(() => row?.focus()));
  const commit = async () => {
    const text = (input?.value ?? "").trim().replace(/\s+/g, " ");
    if (text === props.value.trim()) return close();
    const no = await props.save(text);
    if (no) return void setWhy(no);
    close();
  };
  return (
    <Show
      when={open()}
      fallback={
        <button
          type="button"
          class="ait amemb"
          ref={(el) => (row = el)}
          onClick={() => {
            setOpen(true);
            queueMicrotask(() => (input && ((input.value = props.value), input.focus(), input.select())));
          }}
        >
          <span class="al1">
            <span class="anm">
              <bdi>{props.shown}</bdi>
            </span>
          </span>
          <span class="aat">{props.known ? t("assistant.w.rename") : t("assistant.w.name")}</span>
          <Show when={props.known && props.handle}>
            <span class="al2">
              <bdi>{props.handle}</bdi>
            </span>
          </Show>
        </button>
      }
    >
      <span class="arn" data-editing="">
        <input
          ref={(el) => (input = el)}
          class="ainp arn-in"
          type="text"
          aria-label={t("assistant.name.for", { who: props.shown })}
          autocomplete="off"
          autocorrect="off"
          spellcheck="false"
          enterkeyhint="done"
          onKeyDown={(e) => {
            if (isImeComposing(e)) return;
            if (e.key === "Enter") (e.preventDefault(), void commit());
            else if (e.key === "Escape") (e.preventDefault(), e.stopPropagation(), close());
          }}
        />
        <button type="button" class="ib arn-x" aria-label={t("assistant.w.cancel")} onPointerDown={(e) => e.preventDefault()} onClick={close}>
          <Ic i="i-x" class="ic" />
        </button>
        <Show when={props.handle}>
          <p class="aq amemh">{props.handle}</p>
        </Show>
        <Show when={why()}>
          <p class="aerr" role="alert">
            {why()}
          </p>
        </Show>
      </span>
    </Show>
  );
}

/** Under your page's settings: what agent-to-agent communication does for you. Your channels are listed once, above. */
function YourLines(): JSX.Element {
  return (
    <div class="ads">
      <h3>{t("assistant.a2a")}</h3>
      <p>
        <bdi>{t("assistant.a2aHow")}</bdi>
      </p>
    </div>
  );
}

/**
 * Another channel of yours, added under your Channels. A channel that reaches only you is never offered to add: it
 * learns your account from your first message there, with no handle to type.
 */
function AddYourLine(): JSX.Element {
  const ctx = useAs();
  const selfOnly = useSelfOnly();
  const taken = () => new Set(addresses(ctx.owner()).map((a) => str(a.channel)));
  const free = createMemo(() => ctx.d.channels().map((c) => str(c.name)).filter((n) => !taken().has(n) && !selfOnly(n)));
  const [adding, setAdding] = createSignal(false, { ownedWrite: true });
  // Nothing left to add: the form closes for good, never reopening by itself when a channel comes later.
  createEffect(
    () => free().length === 0,
    (none) => void (none && setAdding(false)),
  );
  const [line, setLine] = createSignal("");
  const [handle, setHandle] = createSignal("");
  const [why, setWhy] = createSignal("");
  const chosen = () => (free().includes(line()) ? line() : free()[0] || "");
  const kind = () => ctx.handleKind(chosen());
  const add = async () => {
    // The channel as it was sent: once added it is taken, so `chosen()` moves on before the answer comes back.
    const l = chosen();
    const k = ctx.handleKind(l);
    const h = normalHandle(k, handle());
    if (!h) return void setWhy(handle().trim() ? handleRefusal(k) : t("assistant.approved.addYour", { handle: midSentence(HANDLE_FIELD[k].label) }));
    const out = await act("assistant.contact.add_owner_line", { line: l, handle: h.address });
    if (!out.ok) return void setWhy(out.reason);
    setAdding(false);
    setHandle("");
    setWhy("");
    say(t("assistant.approved.addedYou", { channel: ctx.label(l) }));
  };
  return (
    <Show
      when={adding() && free().length > 0}
      fallback={
        <Show when={free().length > 0}>
          <div class="aacts">
            <button type="button" class="btn" onClick={() => setAdding(true)}>
              <Ic i="i-plus" class="ic" />
              {t("assistant.approved.addContact")}
            </button>
          </div>
        </Show>
      }
    >
      <form
        class="aaddl"
        onSubmit={(e) => {
          e.preventDefault();
          void add();
        }}
      >
        <div class="afld">
          <span>{t("assistant.channel")}</span>
          <Sel value={chosen()} options={free().map((n) => [n, ctx.label(n)] as const)} label={t("assistant.channel")} onChange={(v) => void (setLine(v), setWhy(""))} />
        </div>
        <label class="afld">
          <span>{HANDLE_FIELD[kind()].label}</span>
          <input
            class="ainp"
            name="handle"
            type={HANDLE_FIELD[kind()].type}
            inputmode={HANDLE_FIELD[kind()].inputmode as "text"}
            autocomplete={HANDLE_FIELD[kind()].autocomplete}
            autocapitalize="off"
            autocorrect="off"
            spellcheck="false"
            placeholder={HANDLE_FIELD[kind()].placeholder}
            value={handle()}
            onInput={(e) => setHandle(e.currentTarget.value)}
          />
        </label>
        <Show when={why()}>
          <p class="aerr" role="alert">
            {why()}
          </p>
        </Show>
        <div class="aacts">
          <button type="submit" class="btn pri">
            {t("assistant.approved.addAsYou")}
          </button>
          <button type="button" class="btn ghost" onClick={() => (setAdding(false), setWhy(""))}>
            {t("assistant.w.cancel")}
          </button>
        </div>
      </form>
    </Show>
  );
}

/**
 * A contact's chat, by day, each run of messages under who sent it; searched in place. Only what was said on a channel,
 * both ways: what the thread did to get there is the full thread's, a button away. On the owner's own line, his
 * messages are on the right and what was sent to him on the left, as on his phone, and only that line's are shown.
 */
function Thread(props: { contact: string; name: string; owner: boolean; line: string; agent: boolean; src: "messages" | "agent"; onSrc: (v: "messages" | "agent") => void; chat: (() => void) | null; group?: Row | null }): JSX.Element {
  const ctx = useAs();
  const [page, setPage] = createSignal<ThreadPage | null>(null, { ownedWrite: true });
  const [failed, setFailed] = createSignal("", { ownedWrite: true });
  const view = () => (props.agent ? props.src : "messages");
  // Someone in a group named from the header over their messages: the group's name for them, as People saves it.
  const naming = senderNaming(async (who, name) => {
    const args = memberNameArgs(str(props.group?.id), who.target, name);
    if (!args) return null;
    const out = await act("assistant.contact.update", args);
    if (!out.ok) return out.reason;
    say(t("assistant.chat.nameSaved"), auditOf(out));
    return null;
  }, say);
  onCleanup(() => naming.close());
  // Through a memo: the contact's row changes with every name given in it, its id never. The chat is read whole, and a
  // name being typed let go, as another contact or view opens, never as this one's row changes.
  const opened = createMemo(() => `${props.contact}:${view()}`);
  // Read again as its threads move (`contactThreadMoves`), those that moved alone: what came in is put in the page,
  // everything else as it was, a name being typed and the earlier messages read in among it.
  const moves = createMemo(() => contactThreadMoves(ctx.d.threads(), props.contact, view(), props.owner ? str(ctx.d.workspace()?.assistant_thread) || null : null), {
    equals: (a, b) => stampOf(a) === stampOf(b),
  });
  const online = createMemo(() => usingFixture() || status()?.line === "open");
  const live: LiveReads = liveReads<ThreadPage>({
    read: (only) =>
      untrack(() => {
        const held = page();
        if (!held) return readThread(props.contact, view(), undefined, props.owner);
        const [mine, contact, at, owner] = [live.opening(), props.contact, view(), props.owner];
        // One the page does not list yet is not read by its name alone: all of them are.
        const listed = new Set((held.threads ?? []).map((t) => t.id));
        return latestUnskipped({
          only: only?.length && only.every((id) => listed.has(id)) ? only : null,
          read: (ids, limit) => readLatest(contact, at, ids, owner, limit),
          held: () => (mine === live.opening() ? untrack(page) : null),
          put: (p) => setPage((cur) => cur && withLatest(cur, p)),
        });
      }),
    took: (p) => {
      setFailed("");
      setPage((cur) => (cur ? withLatest(cur, p) : p));
    },
    // Said only where there is nothing to show: what was read stays.
    failed: (e) => void (untrack(page) || setFailed(e instanceof Error ? e.message : String(e))),
    online: () => untrack(online),
  });
  onCleanup(live.close);
  let openedAt: string | null = null;
  let movedFrom: readonly ThreadMove[] = [];
  createEffect(
    () => ({ at: opened(), now: moves() }),
    ({ at, now }) => {
      const was = movedFrom;
      movedFrom = now;
      if (at === openedAt) return live.moved(movedRoots(was, now));
      openedAt = at;
      naming.close();
      setPage(null);
      setFailed("");
      live.open();
    },
  );
  createEffect(online, (on) => {
    if (on) live.lineBack();
  });
  const more = async () => {
    const p = page();
    if (!p?.messages.length || !p.cursors || Object.keys(p.cursors).length === 0) return;
    const mine = live.opening();
    const asked = p.cursors;
    const older = await readThread(props.contact, view(), asked, props.owner).catch(() => null);
    // The page may have moved on meanwhile (a message came in): these go in it as it is now.
    if (older && mine === live.opening()) setPage((cur) => (cur ? withEarlier(cur, older, asked) : older));
  };
  const first = () => (props.group ? props.name : props.name.split(" ")[0]!.replace(/'s$/, ""));
  // In a group, who wrote it, told apart now from the group's people and every contact: naming someone shows on
  // every message of theirs at once. None for a message that does not say.
  const sender = (m: ThreadMessage) => {
    const g = props.group;
    if (!g || m.from !== "them" || !m.via_from) return null;
    const channel = m.via ?? str(addresses(g)[0]?.channel);
    return senderLabel(g, ctx.d.contacts(), ctx.line(channel), channel, { via_from: m.via_from, ...(m.sender_name ? { sender_name: m.sender_name } : {}) });
  };
  const label = (m: ThreadMessage): string => {
    if (m.name) return m.name;
    if (m.from === "assistant" || m.from === "your_agent") return view() === "agent" ? t("assistant.yourAgent") : str(ctx.d.workspace()?.assistant_name) || ASSISTANT_NAME;
    if (m.from === "their_agent") return t("assistant.approved.agentOf", { name: first() });
    if (m.from === "you") return t("assistant.w.you");
    return props.owner ? t("assistant.w.you") : (sender(m)?.shown ?? first());
  };
  /** An SMS in a group that nothing proves: the name it came under, and its mark, drawn beside it (`senderParts`). */
  const bySms = (m: ThreadMessage) => {
    const w = m.name || props.owner ? null : sender(m);
    return w?.source === "sms" ? senderParts(w) : null;
  };
  // Two of a group's people are two runs, even when they are called the same.
  const whoKey = (m: ThreadMessage) => `${label(m)}\u0001${sender(m)?.key ?? ""}`;
  // The reader's own side, on the right: the owner's messages on his chat, else the assistant's (or your agent's).
  const mine = (m: ThreadMessage) => (props.owner && view() === "messages" ? m.from === "you" : m.from === "assistant" || m.from === "your_agent");
  // On one of the owner's lines, that line's messages; one from before its channel was kept shows on every line.
  const shown = createMemo((): ThreadMessage[] => {
    const all = page()?.messages ?? [];
    return props.owner && props.line && view() === "messages" ? all.filter((m) => !m.via || m.via === props.line) : all;
  });
  // The thread the conversation goes on in (on this line, where the owner has several), else the newest.
  const full = createMemo((): ContactThread | null => {
    const ts = page()?.threads ?? [];
    const current = ts.filter((t) => t.current);
    return (props.line ? current.find((t) => t.line === props.line) : null) ?? current[0] ?? ts[0] ?? null;
  });
  // A message's place: its number counts within its own thread (a send's, within the record's history), so both go in.
  const keyOf = (m: ThreadMessage) => `${m.thread ?? ""}:${m.seq}`;
  // Each run's messages, by key, at its first one's place (null at every other): who sent them is said once, over it.
  const runs = createMemo((): (string[] | null)[] => {
    let run: string[] = [];
    let last: { day: string; who: string } | null = null;
    return shown().map((m) => {
      const now = { day: dayHeading(m.at), who: whoKey(m) };
      const goesOn = !!last && last.day === now.day && last.who === now.who;
      last = now;
      if (!goesOn) return (run = [keyOf(m)]);
      run.push(keyOf(m));
      return null;
    });
  });
  /** Who a message is from, where they are named from the header over it. */
  const nameable = (m: ThreadMessage) => (!m.name && namesSender(props.group, sender(m)) ? sender(m) : null);
  // The field goes with its header, as in the channel's chat: whoever it names was named elsewhere (People, another
  // device). Left open unseen, it would come back with an Undo. Never while its own save is under way.
  createEffect(
    () => {
      const at = naming.at();
      return at !== null && !naming.busy() && !!page() && !shown().some((m, i) => !!runs()[i] && namedAt(at, keyOf(m), runs()[i]!) && !!nameable(m));
    },
    (gone) => {
      if (gone) naming.close();
    },
  );
  let list: HTMLOListElement | undefined;
  let box: HTMLDivElement | undefined;
  // Find (Wave F): every thread of the conversation asked of the hub as one, not only the messages read in; a match
  // older than those is read in, page by page, until its message is drawn.
  const ids = createMemo(() => (page()?.threads ?? []).map((t) => t.id), { equals: (a, b) => a.length === b.length && a.every((x, i) => x === b[i]) });
  // Only what the conversation draws (Review 1 P1-2): the hub's hits of messages said on the channel, and the sends
  // read in (`<thread>:sent`), which the hub keeps as events, not words it indexes, found by the client itself.
  const sends = (q: string): FindHit[] =>
    shown()
      .filter((m) => (m.thread ?? "").endsWith(":sent"))
      .flatMap((m) => {
        const n = matchesIn(m.text, q).length;
        return n ? [{ thread_id: m.thread!, thread_title: "", relation: "stitched" as const, seq: m.seq, last_seq: m.seq, block: 0, at: m.at, speaker: "", message_kind: "sent", snippet: m.text, match_count: n, local: true }] : [];
      });
  /** The scroller the conversation lies in (the page's own column): what brings a match into view. */
  const scrolling = (): HTMLElement | null => {
    let s = list?.parentElement ?? null;
    while (s && !/(auto|scroll)/.test(getComputedStyle(s).overflowY)) s = s.parentElement;
    return s;
  };
  const find = useThreadSearch({
    key: `contact-${props.contact}`,
    thread: () => full()?.id ?? null,
    threads: ids,
    extra: ids,
    keep: (h) => h.message_kind === "message",
    drawn: sends,
    title: () => props.name,
    scroller: () => list,
    revealIn: scrolling,
    root: () => box,
    isLoaded: (h) => shown().some((m) => m.thread === h.thread_id && m.seq === h.seq),
    // The hit's own message, older pages read in until it is drawn; never the whole conversation.
    locate: async (h, live) => {
      const sel = `[data-key="${CSS.escape(`${h.thread_id}:${h.seq}`)}"]`;
      for (let i = 0; i < 6 && live(); i++) {
        const el = list?.querySelector(sel);
        if (el) return el;
        if (!page()?.more) break;
        await more();
      }
      return null;
    },
    openThread: (t) => openThread(t, (page()?.threads ?? []).find((x) => x.id === t)?.project || null),
  });
  return (
    <>
    <Show when={page()?.threads?.length}>
      <ContactThreads threads={page()!.threads!} />
    </Show>
    <div class="ads athrd" ref={(el) => (box = el)} data-find-host="">
      <div class="athh">
        <Show when={props.agent}>
          <SegmentedControl class="aseg" aria-label={t("assistant.approved.conversation")} value={view()} onValueChange={(v: string | null) => v && props.onSrc(v as "messages" | "agent")}>
            <SegmentedControlItem value="messages">{t("assistant.messages")}</SegmentedControlItem>
            <SegmentedControlItem value="agent">{t("assistant.w.agent")}</SegmentedControlItem>
          </SegmentedControl>
        </Show>
        <Show when={ids().length > 0}>
          <FindButton find={find} />
        </Show>
        <Show when={props.chat}>
          <button type="button" class="btn" onClick={() => props.chat!()}>
            {t("assistant.approved.openChat")}
          </button>
        </Show>
        <Show when={full()}>
          {(x) => (
            <button type="button" class="btn" aria-label={t("assistant.approved.fullThread", { title: x().title || t("assistant.w.thread") })} onClick={() => openThread(x().id, x().project || null)}>
              <Ic i="i-open" class="ic" />
              {t("assistant.approved.fullThreadName")}
            </button>
          )}
        </Show>
      </div>
      <Show when={find.open()}>
        <div class="tf-inline">
          <FindBar find={find} what="conversation" linked={false} tools={false} />
        </div>
      </Show>
      <Show when={page()} fallback={<p class="aq"><bdi>{failed() ? t("assistant.approved.notRead") : ""}</bdi></p>}>
        {(p) => (
          <>
            <Show when={p().more}>
              <button type="button" class="btn ghost amore" onClick={() => void more()}>
                {t("assistant.approved.earlier")}
              </button>
            </Show>
            <Show when={shown().length > 0} fallback={<p class="aq"><bdi>{t("assistant.approved.noMessages")}</bdi></p>}>
              <ol class="athr" ref={list} aria-label={view() === "agent" ? t("assistant.approved.agentsTalk", { name: first() }) : t("assistant.approved.messagesWith", { name: props.name })}>
                <For each={shown()} keyed={false}>
                  {(m, i) => {
                    const prev = () => (i > 0 ? shown()[i - 1] : undefined);
                    const day = () => dayHeading(m().at);
                    const newDay = () => !prev() || dayHeading(prev()!.at) !== day();
                    return (
                      <>
                        <Show when={newDay()}>
                          <li class="aday">{day()}</li>
                        </Show>
                        <li class={{ atm: true, ame: mine(m()) }} data-seq={m().seq} data-key={keyOf(m())}>
                          <Show when={runs()[i]}>
                            <span class="atmh">
                              {/* The assistant's own picture before its name, where one is set: never on "Your agent". */}
                              <Show when={(m().from === "assistant" || m().from === "your_agent") && view() === "messages" && !m().name}>
                                <AssistantAvatar size={20} />
                              </Show>
                              {/* A name they gave the line themselves is marked `~` and says their handle (never a provider's own
                                  id); the owner's own is set apart. A screen reader hears it as the channel chat says it
                                  (`senderWords`): the name, unverified, the handle. */}
                              <Show
                                when={nameable(m())}
                                fallback={
                                  <>
                                    <b class={{ own: !!sender(m())?.is_owner, prov: sender(m())?.source === "provider", anon: !m().name && sender(m())?.source === "address", sms: sender(m())?.source === "sms" }} title={senderHover(sender(m()))}>
                                      <Show when={!props.owner && sender(m())?.source === "provider" ? sender(m()) : null} fallback={bySms(m())?.[0] ?? label(m())}>
                                        {(w) => (
                                          <>
                                            <span aria-hidden="true">~</span>
                                            {w().name}
                                            <span class="sr">{senderAside(w())}</span>
                                          </>
                                        )}
                                      </Show>
                                    </b>
                                    <Show when={bySms(m())}>{(parts) => <span class="amark">{parts()[1]}</span>}</Show>
                                  </>
                                }
                              >
                                {(w) => <SenderName naming={naming} at={keyOf(m())} keys={runs()[i] ?? undefined} who={w()} />}
                              </Show>
                              <time class="num"><bdi>{clockOf(m().at)}</bdi></time>
                            </span>
                          </Show>
                          <Show when={m().text}>
                            <p class={{ abub: true, amine: mine(m()) }} lang={contentLang(str(m().text))}>{m().text}</p>
                          </Show>
                          <For each={m().files ?? []}>
                            {(f) => (
                              <p class={{ abub: true, amine: mine(m()), afile: true }}>
                                <Ic i="i-clip" class="ic" />
                                <span>{f}</span>
                              </p>
                            )}
                          </For>
                        </li>
                      </>
                    );
                  }}
                </For>
              </ol>
            </Show>
          </>
        )}
      </Show>
    </div>
    </>
  );
}

/** History shown before Show all. */
const HISTORY_SHOWN = 3;
let listed = 0;

/**
 * A contact's threads with the Assistant: the ones the conversation goes on in (one per line it is live on, none once
 * all are settled), each opening live, then the earlier ones, newest first, each opening its thread where it lives.
 */
function ContactThreads(props: { threads: ContactThread[] }): JSX.Element {
  const ctx = useAs();
  const currents = () => props.threads.filter((t) => t.current);
  const history = () => props.threads.filter((t) => !t.current);
  const [all, setAll] = createSignal(false);
  const shown = () => (all() ? history() : history().slice(0, HISTORY_SHOWN));
  const list = `athis-${++listed}`;
  const title = (x: ContactThread) => x.title || t("assistant.w.thread");
  const open = (t: ContactThread) => openThread(t.id, t.project || null);
  const meta = (x: ContactThread) => (
    <span class="athm">
      <Show when={x.current}>
        <span class="acur">{t("assistant.approved.current")}</span>
      </Show>
      <Show when={x.line}>
        <span>{ctx.label(x.line)}</span>
      </Show>
      <Show when={x.running} fallback={<span class="num"><bdi>{when(x.last_at)}</bdi></span>}>
        <span class="acur">{t("assistant.approved.running")}</span>
      </Show>
      <Show when={x.state === "archived"}>
        <span>{t("assistant.approved.settled")}</span>
      </Show>
    </span>
  );
  return (
    <div class="ads" data-sec="threads">
      <h3>{t("assistant.w.threads")}</h3>
      <For each={currents()} keyed={(t) => t.id}>
        {(x) => (
          <div class="athc" data-id={x().id}>
            <b class="atht">{title(x())}</b>
            {meta(x())}
            <button type="button" class="btn" aria-label={t("assistant.approved.openThread", { title: title(x()) })} onClick={() => open(x())}>
              {t("assistant.w.openThread")}
            </button>
          </div>
        )}
      </For>
      <Show when={history().length > 0}>
        <h4 class="athl">
          {t("assistant.approved.history")}
          <span class="rc num">{history().length}</span>
        </h4>
        <ul class="athis" id={list}>
          <For each={shown()} keyed={(t) => t.id}>
            {(t) => (
              <li>
                <button type="button" class="athi" data-id={t().id} onClick={() => open(t())}>
                  <span class="atht">{title(t())}</span>
                  {meta(t())}
                </button>
              </li>
            )}
          </For>
        </ul>
        <Show when={history().length > HISTORY_SHOWN}>
          <button type="button" class="btn ghost amore" aria-expanded={all() ? "true" : "false"} aria-controls={list} onClick={() => setAll(!all())}>
            {all() ? t("assistant.approved.fewer") : t("assistant.approved.showAll")}
          </button>
        </Show>
      </Show>
    </div>
  );
}
