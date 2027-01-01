// A notice with no file, read whole in the kit's sheet: its title in the head, who sent it and when, Copy ID, its words,
// and Open thread and Dismiss at its foot. One sheet for every Inbox (owner, 16 Dec 2026: "make notices list cleaner like we
// have on mobile"): the phone's (`MobileInbox`) rises from the foot; the desktop's and the tablet's (`NeedsYou`) is the
// kit's wide centred window, a 720px measure to read in. A notice that delivers a file never opens here: its row opens
// Notice Focus (`NoticeView`), where the file is drawn whole; one given a file while it is open here goes on there.
//
// Also what both lists read a notice's row by: who it is from (`useNoticeFrom`), and its file, read with every other
// row's in one go (`useNoticePins`, every file pinned to it, in order), so a row draws one line for them and never a file
// itself. A notice's links (`notice_post` `links`) are drawn here as link cards (`LinkCard`), under its words.

import { For, Show, createEffect, createMemo, createSignal, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { useModel } from "../model";
import { hasFeature } from "../features";
import { link, useRow } from "../sync";
import { canMessageThread } from "../thread/messageable";
import { go, openThread, phone, place } from "../route";
import { inboxPlace, inboxScopeOf, isHomeScope } from "./inboxScope";
import { Words } from "../md/Words";
import { Btn } from "../kit/Button";
import { Sheet } from "../kit/Sheet";
import { ago } from "../kit/say";
import { CopyIdButton } from "../CopyId";
import { Ic, ProjectIcon, cap, str } from "../ui";
import { finger, pinsOfNotice, samePins } from "./NoticeView";
import { pinsComing } from "./askPin";
import { LinkCard } from "./LinkCard";
import { NewDeviceCard, NewDeviceNote, useNewDevice } from "./NewDeviceCard";
import { SignOutNewDevice, useDismissBlock } from "./SignOutNewDevice";
import { linkName, noticeAsk, noticeLinks, noticePrimaryLink, safeWeb } from "./noticeAttachments";
import { openAsk } from "./openAsk";
import { CommentButton, NoticeCommentBox, createNoticeComment } from "./NoticeCommentBox";
import { metaWords, noticeSheetParts } from "./mobileInbox";
import { dayClock, fullTime, isoTime } from "../times";
import { isPastNotice } from "./noticeRow";
import { rowWho } from "./rowChoices";
import type { DeliverablePinRecord } from "../deliverables/types";
import "./notice-sheet.css";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";
import "../i18n/catalogs/en/inbox";
import "./ask-stage.css";

/** The 16px mark a meta line starts with: its project's icon, or Home's (or the icon it is given). */
export function Mark(props: { project: string | null | undefined; icon?: string }): JSX.Element {
  const m = useModel();
  const proj = () => (props.project ? m.projects().find((p) => str(p.id) === props.project) : undefined);
  return (
    <span class="mbi-pi" aria-hidden="true">
      <Show when={!props.icon} fallback={<Ic i={props.icon!} class="ic s" />}>
        <Show when={props.project} fallback={<Ic i="i-home" class="ic s" />}>
          <ProjectIcon name={str(proj()?.name) || "Project"} icon={proj()?.icon} class="akp-i" />
        </Show>
      </Show>
    </span>
  );
}

/**
 * Who a notice is from, in words: its project (at Home) and its sender; and the thread it opens. `row`: as a list's row
 * says it, the project alone where its Hive sent it (`rowWho`).
 */
export function useNoticeFrom(notice: () => Row | null, project: () => string, showProject: () => boolean, row = false) {
  const m = useModel();
  const fromThread = () => str((notice()?.from as Row | undefined)?.thread) || null;
  const thread = useRow("thread", fromThread);
  const role = useRow("role", () => str(thread()?.role) || null);
  const who = () => {
    const from = notice()?.from as Row | undefined;
    const kind = str(from?.kind);
    const sender: Record<string, string> = { routine: t("asks.ref.routine"), hub: "Pill", member: t("asks.aMember"), outside: str(from?.name) || t("asks.not.outside") };
    const r = sender[kind] ?? (cap(str(role()?.name)) || (project() ? "Hive" : t("asks.dis.assistant")));
    const where = project() ? str(m.projects().find((p) => str(p.id) === project())?.name) || t("asks.w.project") : t("asks.home");
    return metaWords(showProject() && where, row ? rowWho(r, showProject() && !!project()) : r);
  };
  const opens = () => str(notice()?.thread) || fromThread();
  return { who, opens };
}

/**
 * A notice's files, read with every other row's in one go: every pin, in the order pinned (1 to 12), or none once it is
 * known to have none. Undefined while it is first read. Read again when `pinsKey` moves (`noticePinsKey`: a file pinned
 * on a notice already listed), the files known staying until then, and when that read fails. Asked for another notice,
 * they are that one's: undefined again until it is read, never the last one's.
 */
export function useNoticePins(notice: () => string, pinsKey?: () => unknown) {
  const [pins, setPins] = createSignal<readonly DeliverablePinRecord[] | undefined>(undefined, { ownedWrite: true });
  // Read again when the id, the link or the key changes, never on every change to the notice's row.
  const id = createMemo(notice);
  const key = createMemo(() => (pinsKey ? String(pinsKey() ?? "") : ""));
  // Each read is counted: one answered after a later one was asked says nothing.
  let asked = 0;
  let of: string | undefined;
  createEffect(
    () => [id(), link(), key()] as const,
    ([id]) => {
      const at = ++asked;
      if (of !== undefined && of !== id) setPins(undefined);
      of = id;
      pinsOfNotice(id).then(
        (p) => at === asked && void setPins((was) => (was && samePins(was, p) ? was : p)),
        () => at === asked && void setPins((was) => was ?? []),
      );
    },
  );
  return pins;
}

/**
 * A notice with no file, read whole in a sheet: its words, its links, who sent it and when, a reply to the thread that
 * posted it (where one did), Open thread and Dismiss. The reply is a line that is always there, as Notice Focus's; not
 * offered (`asks_notices_ux_v2`), or on a past notice, Comment opens its field.
 */
export function NoticeDetailSheet(props: { notice: Row | null; project: string; showProject: boolean; onClose: () => void; onDismiss?: (id: string) => void }): JSX.Element {
  const n = () => props.notice;
  // A past notice (dismissed, withdrawn or superseded, opened from Inbox History) is read only: it says so in its meta
  // line, and has nothing to dismiss.
  const past = () => isPastNotice(n());
  // The device the hub's notice says signed in, drawn as its card in place of the notice's words; null for any other notice.
  const newDevice = useNewDevice(n);
  // The hub's notice of a new device, where it is not this device's to dismiss: Close alone, and why under its card.
  const dismissal = useDismissBlock();
  const kept = () => (!past() && dismissal.known() ? dismissal.block(n()) : null);
  const from = useNoticeFrom(n, () => props.project, () => props.showProject);
  const at = () => Number(n()?.at ?? 0) || null;
  // Its title in the head, and its words under it less that line: nothing said twice (`noticeSheetParts`).
  const parts = createMemo(() => noticeSheetParts(str(n()?.text)));
  const body = () => parts().body;
  // The one link it is for, where Pill wrote it (`noticePrimaryLink`): the foot's first action, Dismiss then a plain one. Both
  // step back while a reply is written: Send is the one filled then.
  const primary = createMemo(() => noticePrimaryLink(n()));
  // Its links, as link cards under its words: only `https://` and `http://` (`noticeLinks`); none when the foot has it.
  const links = createMemo(() => (primary() ? [] : noticeLinks(n())));
  /** Where notes on a picture in its words go: the draft of the thread it came from, while that thread takes messages. */
  const fromId = () => str((n()?.from as { thread?: unknown } | undefined)?.thread) || str(n()?.thread) || null;
  const fromRow = useRow("thread", fromId);
  const fromRole = useRow("role", () => str(fromRow()?.role) || null);
  const picturesNoteTo = (): string | null => {
    const t = fromRow();
    const r = fromRole();
    return canMessageThread(t, r && str(r.id) === str(t?.role) ? r : undefined) ? str(t?.id) || null : null;
  };
  // One comment per notice: another notice opened (or the sheet closed) starts with none. Keyed on a memo of the id: a
  // Solid 2 effect never compares what its compute returns, so a raw `() => str(n()?.id)` runs again on every sync of
  // the notices list (another notice arriving) and would wipe the open notice's words and stop its dictation.
  const comment = createNoticeComment();
  const noticeId = createMemo(() => str(n()?.id));
  createEffect(noticeId, () => comment.reset(), { defer: true });
  /** A reply is a line that is always there, in the foot; else Comment opens its field. */
  const replies = createMemo(() => hasFeature("asks_notices_ux_v2") && !past() && !!from.opens());
  /** Who a reply goes to, by name. */
  const repliesTo = useRow("thread", () => from.opens() || null);
  // A file pinned on it while it is open here (an agent that posts first and pins after): it goes on in Notice Focus,
  // where the file is drawn. Not from under a comment being written, nor one whose field was folded over words not sent
  // (Cancel and Escape keep them, and leaving the sheet would not): once it is sent, or emptied and folded.
  const delivers = createMemo(() => (!comment.open() && !comment.draft().trim() && pinsComing(n()) ? noticeId() : ""));
  createEffect(delivers, (id) => {
    if (!id) return;
    // Its project as it stands: closed, the sheet has none.
    const project = props.project || null;
    props.onClose();
    // From Home's own Inbox, in it still: its Back leads there.
    const at = inboxScopeOf(untrack(place));
    go(inboxPlace(isHomeScope(at) ? at : project, { notice: id }));
  });
  return (
    <Sheet
      open={!!n()}
      wide={!phone()}
      title={
        // A title line with a link is drawn as its markdown, so the link opens from the head (`noticeSheetParts`).
        <Show when={parts().titleMd} fallback={<bdi>{parts().title || t("asks.notice")}</bdi>}>
          {(md) => <Words text={md()} plain={parts().title} id={`mbi-nt-${str(n()?.id)}`} class="mbi-tw" />}
        </Show>
      }
      // Title-only (no words under the head, no links, no comment open): its who-and-when line is the body's last, so the
      // sheet closes up on its actions rather than keep the room a body would fill (`mbi-solo`, notice-sheet.css).
      class={!body() && links().length === 0 && (replies() || !(comment.open() && from.opens())) ? "mbi-sheet mbi-solo" : "mbi-sheet"}
      onClose={props.onClose}
      foot={
        <>
          {/* One line, over the actions: made afresh for each notice, as its words are. */}
          <Show when={replies() && noticeId()} keyed>
            {(id) => <NoticeCommentBox line to={str(repliesTo()?.title) || undefined} comment={comment} thread={from.opens()!} title={parts().title || t("asks.notice")} notice={id} btn="u-btn" />}
          </Show>
          {/* A notice about an ask opens that in the thread's place, with a thread or none: what is left to do of it is there,
              and so is its own Open thread. One button for the two, so the foot of a narrow phone still holds them all. */}
          <Show when={noticeAsk(n())}>
            {(ask) => (
              <Btn
                onClick={() => {
                  const id = ask();
                  props.onClose();
                  openAsk(id, { fromList: false });
                }}
              >
                {t("asks.not.openAsk")}
              </Btn>
            )}
          </Show>
          <Show when={from.opens()}>
            {(x) => (
              <>
                <Show when={!noticeAsk(n())}>
                  <Btn
                    onClick={() => {
                      const thread = x();
                      props.onClose();
                      openThread(thread, props.project || null);
                    }}
                  >
                    {t("asks.w.openThread")}
                  </Btn>
                </Show>
                <Show when={!replies()}>
                  <CommentButton comment={comment} class="u-btn" />
                </Show>
              </>
            )}
          </Show>
          <Show when={!past()}>
            <SignOutNewDevice notice={n()} class="u-btn danger" onDone={props.onClose} />
          </Show>
          <Show when={!past() && !kept() && props.onDismiss} fallback={<Btn onClick={props.onClose}>{t("asks.w.close")}</Btn>}>
            {(dismiss) => (
              <Btn kind={primary() || (replies() && comment.draft().trim()) ? undefined : "pri"} onClick={() => n() && dismiss()(str(n()!.id))}>
                {t("asks.w.dismiss")}
              </Btn>
            )}
          </Show>
          {/* Last, where a sheet's primary stands: a phone's foot is drawn from its end, so it is on top there. */}
          <Show when={primary()}>
            {(l) => (
              <a class={replies() && comment.draft().trim() ? "u-btn" : "u-btn pri"} href={safeWeb(l().url)!} target="_blank" rel="noopener noreferrer">
                <Ic i="i-open" class="u-ic" />
                <span>{linkName(l())}</span>
              </a>
            )}
          </Show>
        </>
      }
    >
      <p class="mbi-sm">
        <Mark project={props.project || null} />
        <span class="mbi-who">{from.who()}</span>
        {/* When: under a finger (a phone, an iPad) the moment itself ("15 Dec, 14:03"), as its row said only how long ago
            ("1w") or the day, and a finger has no tooltip to ask; a mouse's words are its list's ("3 h ago", then the
            day), the moment in their tooltip. A <bdi>, or right to left "23 Dec, 14:03" reads "Dec, 14:03 23". */}
        <time class="mbi-at num" datetime={isoTime(at())} title={fullTime(at()) || undefined}>
          <bdi>{(finger() ? dayClock : ago)(at())}</bdi>
        </time>
        <Show when={past()}>
          <span class="mbi-chip">{t("asks.dis.dismissed")}</span>
        </Show>
        {/* Its ID, past or active: to name it in a message, where it becomes a chip. */}
        <Show when={noticeId()}>{(id) => <CopyIdButton id={id()} kind="notice" class="ib mbi-cp" small />}</Show>
      </p>
      <Show
        when={newDevice()}
        fallback={
          <Show when={body()}>
            <Words text={body()} id={`mbi-n-${str(n()?.id)}`} class="mbi-words" hubImages project={props.project || undefined} noteTo={picturesNoteTo()} />
          </Show>
        }
      >
        {(d) => <NewDeviceCard notice={n()!} device={d()} on="sheet" onLeave={props.onClose} />}
      </Show>
      <Show when={n()}>{(x) => <NewDeviceNote notice={x()} device={newDevice()} block={kept()} past={past()} />}</Show>
      <Show when={links().length > 0}>
        <section class="mbi-links" aria-label={t("asks.not.links")}>
          <For each={links()}>{(l) => <LinkCard block={l} />}</For>
        </section>
      </Show>
      <Show when={!replies() && comment.open() && from.opens()}>
        {(x) => <NoticeCommentBox comment={comment} thread={x()} title={parts().title || t("asks.notice")} notice={str(n()?.id) || undefined} btn="u-btn" />}
      </Show>
    </Sheet>
  );
}
