// A pill.link card in the In-app chat (`architecture/pill-link-cards` §4, PC-3): drawn with the app's own parts and
// tokens, never a page in a frame, for the six quick cards (price, stat, compare, list, timeline, breakdown); a mini-app
// in a sandboxed frame (`allow-scripts allow-forms`, an opaque origin) at a bubble's height, Expand for the whole of it,
// its actions handed to the hub (`cards.action`); a preview of a website, video, picture, report, deliverable or data.
// When the card's version moves on (the assistant changed it) the bubble reads it again and redraws in place, keeping
// what it showed until the new one is here.
//
// A card is its title and what it holds, never its own metadata: no type word, no "in-app" badge, no version. Under it
// one quiet strip: Expand where there is more, then Share (a card kept in the app: the sheet asks expiry, password and
// preview first; the member's own press is the gate's explicit word) or Copy link (a public one), and Revoke at the far
// end. A mark stands only where it says something: the link's on a public card, a lock when a password guards it, and a
// word when its link ends within a day or has ended (`linkNote`).
// Zero orange (the logo's alone), zero status dots: words and marks only.

import { For, Match, Show, Switch, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "../ui";
import { Btn } from "../kit/Button";
import { Confirm, Sheet } from "../kit/Sheet";
import { Field, Seg, Toggle } from "../kit/Field";
import { toast } from "../kit/Toast";
import { copyText } from "../clipboard";
import { emptyFrame, frameSrc, handDoc, heldHeight } from "../shell/sandboxFrame";
import { frameMoves, type TouchMoves } from "../shell/touchMoves";
import { onPark, useParked, whileShown } from "../thread/parked";
import { afterPolicy, sansFont } from "../views/fonts";
import { palette, shadeFor } from "../appearance/active";
import { mode } from "../theme";
import { oneScheme } from "./frameScheme";
import { afterKit, kitTheme, themeMessage } from "./kitTheme";
import { lineDown } from "../sync";
import { Menu } from "../kit/Menu";
import type { MenuLine } from "../kit/Menu";
import { Blocks } from "../cards2/Blocks";
import { blocksOf, filled, hasMore, withSummary } from "../cards2/model";
import {
  EXPIRY_CHOICES,
  FRAME_SANDBOX,
  breakdownModel,
  cellWords,
  compareModel,
  donutArcs,
  expiryWord,
  inlineHeight,
  linkNote,
  listModel,
  live,
  money,
  numericCell,
  passwordTrouble,
  priceModel,
  readFrameMessage,
  shareArgs,
  sizeWords,
  spark,
  statModel,
  timelineModel,
  typeWord,
} from "./cards";
import type { Big, CardContent, CardTable, CardView, FeedCard, Row } from "./cards";
import { FILES_RELEASED, cardAction, cards2, changedOf, getCard, revokeCard, shareCard, whyNotDrawn } from "./cardsData";
import type { Got } from "./cardsData";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/assistant";
import { labelled } from "../i18n/join";

/** How many rows, items or steps a card shows in the chat before Expand shows them all. */
const INLINE_MOST = 6;

const PREVIEW_ICON: Record<string, string> = { website: "i-open", video: "i-play", image: "i-img", accounting: "i-tbl", deliverable: "i-doc", data: "i-tbl" };

// ------------------------------------------------------------------ the bubble

/** A card the assistant sent, as its bubble in the chat. */
/**
 * `read`: how the card is read (a thread's or a discussion's own, walled to it: `ThreadCard`); the In-app chat's
 * `getCard` when none. `drawnIn`: the thread or discussion it is drawn in, where a mini-app's actions go (PC-3b).
 */
export function InAppCard(props: { card: FeedCard; thread: string | null; onLoad?: () => void; read?: (id: string, version: number) => Promise<Got>; drawnIn?: string }): JSX.Element {
  const [got, setGot] = createSignal<Got | null>(null, { ownedWrite: true });
  const [failed, setFailed] = createSignal("", { ownedWrite: true });
  const [fresh, setFresh] = createSignal(false, { ownedWrite: true });
  const [expanded, setExpanded] = createSignal(false, { ownedWrite: true });
  // Read again when the feed says a newer version, or when the member changed it here (shared it, revoked it).
  createEffect(
    // One key of primitives: a feed read again that changed nothing of this card reads nothing.
    () => `${props.card.id} ${props.card.view?.version ?? 0} ${changedOf(props.card.id)} ${props.card.gone ? 1 : 0}`,
    (key) => {
      const [id, version, , gone] = key.split(" ");
      if (gone === "1" || !id) return;
      let left = false;
      (props.read ?? getCard)(id, Number(version) || 0)
        .then((g) => {
          if (left) return;
          const before = got();
          setFailed("");
          setGot(g);
          // A card changed in place: a moment's cue on the bubble that it is new, never a jump.
          if (before && before.view.version < g.view.version) {
            setFresh(true);
            setTimeout(() => !left && setFresh(false), 900);
          }
          queueMicrotask(() => props.onLoad?.());
        })
        .catch((e: unknown) => !left && setFailed(whyNotDrawn(e)));
      return () => {
        left = true;
      };
    },
  );
  // What the strip says: the newest of the read and the feed's own view.
  const view = createMemo((): CardView | null => {
    const a = got()?.view ?? null;
    const b = props.card.view;
    if (!a) return b;
    if (!b) return a;
    return b.version > a.version ? b : a;
  });
  const title = () => view()?.title || props.card.title || t("assistant.card.name");
  const now = () => Date.now();
  const off = () => {
    const v = view();
    return !!v && !live(v, now());
  };
  const content = () => got()?.content ?? null;
  return (
    <div
      class={{ "iac-card": true, v2: cards2(), off: off() || props.card.gone, fresh: fresh(), wait: !got() && !failed() && !props.card.gone }}
      data-card={props.card.id}
      data-kind={view()?.kind ?? ""}
      data-sub={view()?.subkind ?? ""}
      role="group"
      aria-label={labelled(view() ? typeWord(view()!) : t("assistant.card.name"), title())}
    >
      <div class="iac-card-hd">
        <span class="iac-card-t"><bdi>{title()}</bdi></span>
        <Show when={content()?.kind === "structured" && (content() as { subtitle: string }).subtitle}>{(s) => <span class="iac-card-s"><bdi>{s()}</bdi></span>}</Show>
      </div>
      <Switch>
        <Match when={props.card.gone}>
          <p class="iac-card-gone">{t("assistant.card.gone")}</p>
        </Match>
        <Match when={view()?.status === "revoked"}>
          <p class="iac-card-gone">{view()?.visibility === "public_link" ? t("assistant.card.off") : t("assistant.card.removed")}</p>
        </Match>
        <Match when={failed()}>{(f) => <p class="iac-card-gone">{f()}</p>}</Match>
        <Match when={!content()}>
          <div class="iac-card-ph" aria-hidden="true">
            <i />
            <i />
            <i />
          </div>
        </Match>
        <Match when={content()}>{(c) => <CardBody content={c()} thread={props.thread} id={props.card.id} inline drawnIn={props.drawnIn} onLoad={props.onLoad} onExpand={() => setExpanded(true)} />}</Match>
      </Switch>
      {/* Its files let go, it says so itself: no "Link expired" under it, nor an Expand of what is gone. */}
      <Show when={failed() !== FILES_RELEASED() && !(cards2() && props.card.gone) && view()}>{(v) => <CardStrip view={v()} content={content()} menu={cards2()} onExpand={v().status !== "revoked" && expandable(content()) ? () => setExpanded(true) : undefined} />}</Show>
      <Sheet open={expanded() && !!content()} title={title()} wide onClose={() => setExpanded(false)} class="iac-card-sheet">
        <Show when={content()}>{(c) => <CardBody content={c()} thread={props.thread} id={props.card.id} inline={false} drawnIn={props.drawnIn} />}</Show>
      </Sheet>
    </div>
  );
}

/** A card of blocks stays in Pill (`cards::blocks::stays`): it has no `pill.link` page yet, so no Share is offered of it. */
const stays = (v: CardView, c: CardContent | null): boolean => v.subkind === "blocks" || (c?.kind === "structured" && c.template === "blocks");

/** Whether a card shows more on Expand than in the chat. */
function expandable(c: CardContent | null): boolean {
  if (!c) return false;
  if (c.kind === "interactive_html") return true;
  if (c.kind === "preview") return !!c.page || !!c.table || !!c.picture;
  if (cards2()) return hasMore(blocksOf(c.template, c.data));
  const d = c.data;
  const many = (v: unknown) => Array.isArray(v) && v.length > INLINE_MOST;
  return many(d.items) || many(d.events) || many(d.rows) || (c.template === "compare" && Array.isArray(d.options) && d.options.length > 2);
}

// ------------------------------------------------------------------ the strip

/** What can be done with a card, in one quiet strip under it; nothing at all under one that is revoked. */
export function CardStrip(props: { view: CardView; content: CardContent | null; onExpand?: () => void; menu?: boolean }): JSX.Element {
  const [sharing, setSharing] = createSignal(false, { ownedWrite: true });
  const [revoking, setRevoking] = createSignal(false, { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const on = () => live(props.view, Date.now());
  const isPublic = () => props.view.visibility === "public_link";
  const shares = () => on() && !isPublic() && !stays(props.view, props.content);
  const note = () => linkNote(props.view, Date.now());
  const copy = async () => {
    const url = props.view.url;
    if (!url) return void toast(t("assistant.card.linkOff"));
    toast((await copyText(url)) ? t("assistant.links.copied") : t("assistant.couldntCopy"));
  };
  const revoke = async () => {
    setBusy(true);
    try {
      await revokeCard(props.view.id);
      setRevoking(false);
      toast(isPublic() ? t("assistant.card.off") : t("assistant.card.removed"));
    } catch (e) {
      toast(lineDown(e) ? t("assistant.offlineRetry") : String((e as Error)?.message || t("assistant.couldntRevoke")));
    } finally {
      setBusy(false);
    }
  };
  // The second design's: one button on the title's line, and the link's own beside it on a card that has one.
  const above = (): MenuLine[] => [
    ...(props.onExpand ? [{ value: "expand", label: t("assistant.expand"), icon: "i-full" }] : []),
    ...(on() && isPublic() && props.view.url ? [{ value: "copy", label: t("assistant.card.copyLink"), icon: "i-link", hint: expiryWord(props.view, Date.now()) }] : []),
    ...(shares() ? [{ value: "share", label: t("assistant.card.shareAs"), icon: "i-out" }] : []),
  ];
  const lines = (): MenuLine[] => [...above(), ...(on() ? [...(above().length ? (["-"] as const) : []), { value: "revoke", label: t("assistant.revoke"), icon: "i-x", danger: true }] : [])];
  const act = (v: string) => (v === "expand" ? props.onExpand?.() : v === "copy" ? void copy() : v === "share" ? setSharing(true) : v === "revoke" ? setRevoking(true) : undefined);
  return (
    <>
      <Show when={props.menu && (on() || note() || props.onExpand)}>
        <div class="c2-top">
          {/* No link while pill.link is off on the hub: said so, as the first design's strip says it. */}
          <Show when={note() || (on() && isPublic() && !props.view.url ? t("assistant.links.linkOff") : "")}>{(n) => <span class="iac-card-n num">{n()}</span>}</Show>
          <Show when={on() && isPublic() && props.view.url}>
            <button type="button" class="c2-lk" aria-label={props.view.password ? t("assistant.card.copyLocked") : t("assistant.card.copyLink")} data-tip={t("assistant.card.copyFor", { left: expiryWord(props.view, Date.now()) })} onClick={() => void copy()}>
              <Ic i={props.view.password ? "i-lock" : "i-link"} class="ic xs" />
            </button>
          </Show>
          <Show when={lines().length}>
            <Menu label={t("assistant.card.actions")} trigger={<Ic i="i-more" class="u-ic" />} items={lines()} onSelect={act} align="end" />
          </Show>
        </div>
      </Show>
      <Show when={!props.menu && (on() || note() || props.onExpand)}>
        <div class="iac-card-acts">
          <Show when={props.onExpand}>
            {(go) => (
              <button type="button" class="iac-card-b" onClick={() => go()()}>
                <span>{t("assistant.expand")}</span>
              </button>
            )}
          </Show>
          <Show when={on()}>
            <Show
              when={isPublic()}
              fallback={
                <Show when={shares()}>
                  <button type="button" class="iac-card-b" aria-label={t("assistant.card.shareAs")} title={t("assistant.card.shareAs")} onClick={() => setSharing(true)}>
                    <span>{t("assistant.w.share")}</span>
                  </button>
                </Show>
              }
            >
              {/* No link while pill.link is off on the hub: said so, never a Copy link that copies nothing. */}
              <Show when={props.view.url} fallback={<span class="iac-card-n">{t("assistant.links.linkOff")}</span>}>
                <button type="button" class="iac-card-b" aria-label={props.view.password ? t("assistant.card.copyLocked") : t("assistant.card.copyLink")} title={expiryWord(props.view, Date.now())} onClick={() => void copy()}>
                  <Ic i="i-link" class="ic xs" />
                  <span>{t("assistant.card.copyLink")}</span>
                  <Show when={props.view.password}>
                    <Ic i="i-lock" class="ic xs" />
                  </Show>
                </button>
              </Show>
            </Show>
          </Show>
          <Show when={note()}>{(n) => <span class="iac-card-n num">{n()}</span>}</Show>
          <Show when={on()}>
            <button type="button" class="iac-card-b bad" onClick={() => setRevoking(true)}>
              <span>{t("assistant.revoke")}</span>
            </button>
          </Show>
        </div>
      </Show>
      <ShareSheet open={sharing()} view={props.view} onClose={() => setSharing(false)} />
      <Confirm
        open={revoking()}
        title={t("assistant.card.revokeAsk")}
        lead={isPublic() ? t("assistant.card.revokePublic") : t("assistant.card.revokeApp")}
        ok={t("assistant.revoke")}
        danger
        busy={busy()}
        onOk={() => void revoke()}
        onCancel={() => setRevoking(false)}
      />
    </>
  );
}

/** Share as pill.link: expiry (7 days unless picked), an optional password, and whether link previews name it. */
export function ShareSheet(props: { open: boolean; view: CardView; onClose: () => void }): JSX.Element {
  const [days, setDays] = createSignal("7", { ownedWrite: true });
  const [password, setPassword] = createSignal("", { ownedWrite: true });
  // Hide preview starts as the card is now (a card shared hidden stays hidden unless turned off here).
  const [hide, setHide] = createSignal(props.view.og_mode === "minimal", { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const [said, setSaid] = createSignal("", { ownedWrite: true });
  const trouble = () => passwordTrouble(password());
  createEffect(
    () => props.open,
    (open) => {
      // Shut, the password goes: its card may be kept long after (a thread out of sight).
      if (!open) return void setPassword("");
      setDays("7");
      setPassword("");
      setHide(props.view.og_mode === "minimal");
      setSaid("");
    },
  );
  const share = async () => {
    if (trouble()) return;
    setBusy(true);
    setSaid("");
    try {
      const out = await shareCard(shareArgs(props.view.id, Number(days()), password(), hide()));
      props.onClose();
      if (!out.view.url) toast(t("assistant.card.sharedOff"));
      else toast((await copyText(out.view.url)) ? t("assistant.card.sharedCopied") : t("assistant.card.shared"));
    } catch (e) {
      setSaid(lineDown(e) ? t("assistant.offlineRetry") : String((e as Error)?.message || t("assistant.card.couldntShare")));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Sheet
      open={props.open}
      title={t("assistant.card.shareAs")}
      onClose={props.onClose}
      class="iac-share"
      foot={
        <>
          <Btn onClick={props.onClose}>{t("assistant.w.cancel")}</Btn>
          <Btn kind="pri" disabled={busy() || !!trouble()} aria-busy={busy() ? "true" : "false"} onClick={() => void share()}>
            {t("assistant.w.share")}
          </Btn>
        </>
      }
    >
      <p class="iac-share-t">{props.view.title}</p>
      <div class="u-field">
        <label>{t("assistant.card.expires")}</label>
        <Seg label={t("assistant.card.expires")} value={days()} options={EXPIRY_CHOICES.map((c) => ({ value: String(c.days), name: c.name }))} onChange={(v) => setDays(v)} />
      </div>
      <Field label={t("assistant.card.password")} type="password" value={password()} onInput={(v) => setPassword(v)} hint={t("assistant.card.passwordHow")} error={trouble()} />
      <Toggle label={t("assistant.card.hide")} hint={t("assistant.card.hideHow")} checked={hide() || !!password()} disabled={!!password()} onChange={(v) => setHide(v)} />
      <p class="iac-share-note">{t(password().trim() ? "assistant.card.anyoneLocked" : "assistant.card.anyone")}</p>
      <Show when={said()}>
        <p class="iac-share-err" role="alert">
          {said()}
        </p>
      </Show>
    </Sheet>
  );
}

// ------------------------------------------------------------------ what a card holds

function CardBody(props: { content: CardContent; thread: string | null; id: string; inline: boolean; drawnIn?: string; onLoad?: () => void; onExpand?: () => void }): JSX.Element {
  const c = () => props.content;
  return (
    <div class={{ "iac-card-bd": true, full: !props.inline }}>
      <Switch>
        <Match when={c().kind === "structured" && (c() as Extract<CardContent, { kind: "structured" }>)}>
          {(s) => (
            <Show when={cards2()} fallback={<Structured c={s()} inline={props.inline} />}>
              <Drawn c={s()} inline={props.inline} />
            </Show>
          )}
        </Match>
        <Match when={c().kind === "interactive_html" && (c() as Extract<CardContent, { kind: "interactive_html" }>)}>
          {(m) => (
            <>
              <Show when={props.inline && (m().caption || m().subcaption || m().summary)}>
                <p class="iac-card-cap">{[m().subcaption, m().summary].filter(Boolean).join(" · ") || m().caption}</p>
              </Show>
              <Frame page={m().page} title={m().title} card={props.id} inline={props.inline} actions kit={m().kit} drawnIn={props.drawnIn} onLoad={props.onLoad} onExpand={props.onExpand} />
            </>
          )}
        </Match>
        <Match when={c().kind === "preview" && (c() as Extract<CardContent, { kind: "preview" }>)}>
          {(p) => <Preview p={p()} thread={props.thread} id={props.id} inline={props.inline} onLoad={props.onLoad} onExpand={props.onExpand} />}
        </Match>
      </Switch>
    </div>
  );
}

/** A card's blocks. One with none this app can read (a newer hub's) says what it holds in words, or that it cannot. */
function Drawn(props: { c: Extract<CardContent, { kind: "structured" }>; inline: boolean }): JSX.Element {
  const read = createMemo(() => blocksOf(props.c.template, props.c.data));
  // The first templates' summary is the agent's own last word; a card of blocks has the hub's, for older apps.
  const blocks = createMemo(() => (TEMPLATES.includes(props.c.template) ? withSummary(read().filter(filled), props.c) : read().filter(filled)));
  const words = () => (read().length ? t("assistant.card.nothing") : (props.c.template !== "blocks" && props.c.summary) || t("assistant.card.update"));
  return (
    <Show when={blocks().length} fallback={<p class="iac-card-cap">{words()}</p>}>
      <Blocks blocks={blocks()} on={{ inline: props.inline, title: props.c.title }} />
    </Show>
  );
}

/** A frame's channel: 96 random bits, as hex (`shell/sandboxFrame.ts`). */
function channel(): string {
  const bytes = new Uint8Array(12);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

/**
 * A mini-app's page, or a website's, in a sandboxed frame: never `srcdoc` (which takes the app's own policy, and that
 * runs no inline script on any surface: desktop, iPad, phone or PWA). The frame loads the app's sandbox host page
 * (`/sandbox/frame.html`, `SANDBOX_FRAME_CSP`: inline script and style, `data:` pictures, nothing fetched; the page
 * carries that policy itself too, `cards::app::PAGE_POLICY`, for the mobile apps' header-less host page) on a channel
 * of its own and is handed the page once it says it is ready (`handDoc`). Its origin stays opaque; its height is its
 * page's, within a bubble's. A new page (the card changed) is a new frame on a new channel.
 *
 * Its thread kept out of sight (`thread/parked.ts`), the page is let go of, as it was when the thread was taken down: a
 * page still running there could take the keyboard, act, play and count on. Come back to, it is loaded anew at the height
 * it had.
 */
function Frame(props: { page: string; title: string; card: string; inline: boolean; actions: boolean; kit?: boolean; drawnIn?: string; onLoad?: () => void; onExpand?: () => void }): JSX.Element {
  let frame: HTMLIFrameElement | undefined;
  let unhand: (() => void) | undefined;
  let moves: TouchMoves | undefined;
  const [height, setHeight] = createSignal<number | null>(null, { ownedWrite: true });
  // A new frame only for a new page: a re-read that brings the same page (a Share, a revoke, another version of the
  // card) keeps the running one and its state. The page is held by its text, not by the read it came in.
  const page = createMemo(() => props.page, { equals: (a, b) => a === b });
  const parked = useParked();
  // Out of sight there is no frame; back, one is made. Its place keeps its height all the while (`h`).
  const made = createMemo(() => (parked() ? null : { page: page(), channel: channel() }));
  const tall = heldHeight(height, setHeight);
  // A page dressed by Pill's card kit reads the way the app does; its frame's name is the one word it can be told
  // before it draws (`cards2/kit/kit.ts`). Any other page is told nothing.
  const name = () => (props.kit && getComputedStyle(document.documentElement).direction === "rtl" ? "pill-kit-rtl" : undefined);
  // And it is dressed in the member's theme: given the one there is as its page is handed over, which for a frame out of
  // view is when it is scrolled to, and told of one taken on after that. It hears from when it has said its height: its
  // page is there by then.
  const theme = createMemo(() => (props.kit ? kitTheme(page(), palette(), shadeFor(mode())) : ""));
  let worn = "";
  let hears = false;
  const dress = (css: string) => {
    if (!props.kit || !hears || css === worn) return;
    worn = css;
    // Its origin is opaque: no target origin names it.
    frame?.contentWindow?.postMessage(themeMessage(css), "*");
  };
  createEffect(theme, dress);
  const hear = (e: MessageEvent) => {
    if (!frame || e.source !== frame.contentWindow) return;
    const m = readFrameMessage(e.data);
    if (!m) return;
    if (m.kind === "size") {
      hears = true;
      dress(untrack(theme));
      return tall.say(m.height);
    }
    if (!props.actions) return;
    cardAction(props.card, m.payload, props.drawnIn).then(
      () => toast(t("assistant.card.sent")),
      (err: unknown) => toast(lineDown(err) ? t("assistant.card.offlineSent") : String((err as Error)?.message || t("assistant.card.notSent"))),
    );
  };
  whileShown(parked, () => {
    window.addEventListener("message", hear);
    return () => window.removeEventListener("message", hear);
  });
  /** The page last drawn: the same one loaded again keeps its height until it says another. */
  let drawn: string | null = null;
  const mount = (el: HTMLIFrameElement, m: { page: string; channel: string }) => {
    unhand?.();
    moves?.stop();
    frame = el;
    // What a finger drags on the page keeps it once a toast has shown.
    moves = frameMoves(document, m.page);
    const again = drawn === m.page && untrack(height) !== null;
    if (!again) {
      tall.stop();
      setHeight(null);
    }
    drawn = m.page;
    hears = false;
    let css = "";
    // A page dressed by the card kit has the app's typeface too, which it cannot fetch: given with it, after its policy.
    // Any page is held to the one scheme its frame is, where it names both.
    const face = props.kit ? sansFont() : null;
    const page = face ? () => face.then((rule) => oneScheme(afterPolicy(afterKit(m.page, (css = untrack(theme))), rule))) : oneScheme(m.page);
    // Held from when its page starts, not from when its frame is made: one out of view (`loading="lazy"`) starts only once
    // it is scrolled to.
    unhand = handDoc(el, m.channel, page, window, () => {
      if (again) tall.hold();
      worn = css;
      props.onLoad?.();
    });
  };
  const letGo = () => {
    unhand?.();
    unhand = undefined;
    moves?.stop();
    tall.stop();
    if (frame) emptyFrame(frame);
    frame = undefined;
  };
  onPark(parked, letGo);
  onCleanup(letGo);
  // Expanded: the page's own height once it says it (180 to 2000), 560 until then.
  // The second design gives a mini-app its own height in the chat, to 560: its controls are the point of it.
  const h = () => (props.inline ? (cards2() ? Math.max(120, Math.min(height() ?? 220, 560)) : inlineHeight(height())) : height() !== null ? Math.max(180, Math.min(height()!, 2000)) : 560);
  const cut = () => props.inline && (height() ?? 0) > h();
  return (
    <div class={{ "iac-frame": true, inline: props.inline, "is-kit": !!props.kit, "is-cut": cut() }} style={{ height: `${h()}px` }}>
      <Show when={made()} keyed>
        {(m) => <iframe ref={(el) => mount(el, m)} name={name()} sandbox={FRAME_SANDBOX} src={frameSrc(m.channel)} title={props.title} referrerpolicy="no-referrer" loading="lazy" />}
      </Show>
      {/* The second design's alone: in the first, Expand is a word right under the card, and a button here lay over the
          page's own last control. */}
      <Show when={cut() && cards2()}>
        <button type="button" class="iac-frame-more" onClick={() => props.onExpand?.()} data-tip={t("assistant.expand")} aria-label={t("assistant.card.expandWhat", { title: props.title })}>
          <Ic i="i-full" class="ic xs" />
        </button>
      </Show>
    </div>
  );
}

function Preview(props: { p: Extract<CardContent, { kind: "preview" }>; thread: string | null; id: string; inline: boolean; onLoad?: () => void; onExpand?: () => void }): JSX.Element {
  const p = () => props.p;
  const open = () => {
    const s = p().source;
    if (!s) return;
    if (s.kind === "deliverable") {
      if (!props.thread) return void toast(t("assistant.card.fromProject"));
      void import("../thread/DeliverableCard").then((m) => m.openDeliverable(props.thread!, s.deliverable)).catch(() => toast(t("assistant.card.couldntOpen")));
      return;
    }
    void import("../files/threadFile").then((f) => f.openKeptFile(props.thread, s.attachment, p().title || t("assistant.file"), false)).catch(() => toast(t("assistant.card.couldntOpen")));
  };
  return (
    <>
      <Show when={props.inline && p().description}>
        <p class="iac-card-cap">{p().description}</p>
      </Show>
      <Switch
        fallback={
          <button type="button" class="iac-media" onClick={open} disabled={!p().source}>
            <span class="iac-media-i">
              <Ic i={PREVIEW_ICON[p().preview] ?? "i-doc"} class="ic s" />
            </span>
            <span class="iac-media-t">
              <span>{p().preview === "video" ? t("assistant.card.play") : t("assistant.w.open")}</span>
              <Show when={sizeWords(p().size)}>{(w) => <span class="num">{w()}</span>}</Show>
            </span>
            <Ic i="i-chev" class="ic xs" />
          </button>
        }
      >
        <Match when={p().page}>{(page) => <Frame page={page()} title={p().title} card={props.id} inline={props.inline} actions={false} onLoad={props.onLoad} onExpand={props.onExpand} />}</Match>
        <Match when={p().table}>{(t) => <Table t={t()} inline={props.inline} />}</Match>
        <Match when={p().picture}>
          {(src) => (
            <button type="button" class="iac-pic" onClick={() => (props.inline ? props.onExpand?.() : open())} aria-label={`${props.inline ? t("assistant.expand") : t("assistant.w.open")} ${p().title}`}>
              <img src={src()} alt="" draggable="false" onLoad={() => props.onLoad?.()} />
            </button>
          )}
        </Match>
      </Switch>
    </>
  );
}

function Table(props: { t: CardTable; inline: boolean }): JSX.Element {
  const rows = () => (props.inline ? props.t.rows.slice(0, INLINE_MOST) : props.t.rows);
  const numeric = createMemo(() => props.t.columns.map((_, i) => props.t.rows.length > 0 && props.t.rows.every((r) => r[i] == null || numericCell(r[i]))));
  return (
    <div class="iac-tbl-w">
      <table class="iac-tbl num">
        <thead>
          <tr>
            <For each={props.t.columns}>{(c, i) => <th class={{ r: numeric()[i()] }}>{c}</th>}</For>
          </tr>
        </thead>
        <tbody>
          <For each={rows()}>
            {(r) => (
              <tr>
                <For each={props.t.columns}>{(_, i) => <td class={{ r: numeric()[i()] }}>{cards2() && numeric()[i()] ? cellWords(r[i()]).replace(/^-/, "\u2212") : cellWords(r[i()])}</td>}</For>
              </tr>
            )}
          </For>
        </tbody>
      </table>
      <More n={props.t.total - rows().length} />
    </div>
  );
}

// ------------------------------------------------------------------ the six quick cards, drawn natively

/** The templates drawn here; a card of any other is its summary alone. */
const TEMPLATES = ["price", "stat", "compare", "list", "timeline", "breakdown"];

function Structured(props: { c: Extract<CardContent, { kind: "structured" }>; inline: boolean }): JSX.Element {
  const d = () => props.c.data;
  return (
    <div class="iac-qc" data-template={props.c.template} data-tips="off">
      <Switch fallback={<p class="iac-card-cap">{props.c.summary}</p>}>
        <Match when={props.c.template === "price"}>
          <Price d={d()} inline={props.inline} />
        </Match>
        <Match when={props.c.template === "stat"}>
          <Stat d={d()} inline={props.inline} />
        </Match>
        <Match when={props.c.template === "compare"}>
          <Compare d={d()} inline={props.inline} />
        </Match>
        <Match when={props.c.template === "list"}>
          <ListCard d={d()} inline={props.inline} />
        </Match>
        <Match when={props.c.template === "timeline"}>
          <Timeline d={d()} inline={props.inline} />
        </Match>
        <Match when={props.c.template === "breakdown"}>
          <Breakdown d={d()} inline={props.inline} />
        </Match>
      </Switch>
      <Show when={props.c.summary && TEMPLATES.includes(props.c.template)}>
        <p class="iac-q-sum">{props.c.summary}</p>
      </Show>
    </div>
  );
}

function BigFigure(props: { big: Big; class?: string }): JSX.Element {
  return (
    <span class={["iac-q-big num", props.class ?? ""].join(" ")}>
      <Show when={props.big.code}>
        <small>{props.big.code} </small>
      </Show>
      {props.big.text}
      <Show when={props.big.unit}>
        <small> {props.big.unit}</small>
      </Show>
    </span>
  );
}

let sparks = 0;
/** A line over its own fading area, from edge to edge of its box (the pad `spark` leaves at each end cut off). */
function Spark(props: { pts: ReadonlyArray<readonly [number, number]>; tone?: "up" | "down" | ""; tall?: boolean }): JSX.Element {
  const w = 320;
  const pad = 2;
  const h = () => (props.tall ? 120 : 64);
  const path = createMemo(() => spark(props.pts, w, h(), pad));
  const fade = `iac-sp${(++sparks).toString(36)}`;
  return (
    <svg class={["iac-spark", props.tone ?? ""].join(" ")} viewBox={`${pad} 0 ${w - pad * 2} ${h()}`} preserveAspectRatio="none" aria-hidden="true">
      <defs>
        <linearGradient id={fade} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stop-color="currentColor" stop-opacity="0.2" />
          <stop offset="1" stop-color="currentColor" stop-opacity="0" />
        </linearGradient>
      </defs>
      <path d={path().area} fill={`url(#${fade})`} />
      <path class="iac-line" d={path().line} />
    </svg>
  );
}

function Rows(props: { rows: Row[]; inline: boolean }): JSX.Element {
  const shown = () => (props.inline ? props.rows.slice(0, INLINE_MOST) : props.rows);
  return (
    <Show when={shown().length}>
      <dl class="iac-q-rows">
        <For each={shown()}>
          {(r) => (
            <div>
              <dt>
                {r.label}
                <Show when={r.note}>
                  <span>{r.note}</span>
                </Show>
              </dt>
              <dd class={["num", r.tone].join(" ")}>{r.value}</dd>
            </div>
          )}
        </For>
      </dl>
    </Show>
  );
}

/** How many more Expand shows (or the hub holds), when any. */
function More(props: { n: number }): JSX.Element {
  return (
    <Show when={props.n > 0}>
      <p class="iac-more num">{t("assistant.card.nMore", { n: props.n })}</p>
    </Show>
  );
}

function Note(props: { note: string }): JSX.Element {
  return (
    <Show when={props.note}>
      <p class="iac-q-note">{props.note}</p>
    </Show>
  );
}

function Price(props: { d: Record<string, unknown>; inline: boolean }): JSX.Element {
  const m = createMemo(() => priceModel(props.d));
  const [pick, setPick] = createSignal<number | null>(null, { ownedWrite: true });
  const on = () => m().ranges[pick() ?? m().on];
  const fmt = (v: number) => money(v, m().currency, m().decimals);
  return (
    <>
      <div class="iac-q-head">
        <BigFigure big={m().big} />
        <Show when={on()}>
          {(r) => (
            <span class={["iac-q-chg num", r().up ? "up" : "down"].join(" ")}>
              <b>
                {r().up ? "+" : "\u2212"}
                {Math.abs(r().pct).toFixed(2)}%
              </b>
              <span>
                {r().up ? "+" : "\u2212"}
                {fmt(Math.abs(r().change))}
                <Show when={m().ranges.length < 2}> · {r().name}</Show>
              </span>
            </span>
          )}
        </Show>
      </div>
      <Show when={on()}>{(r) => <Spark pts={r().pts} tone={r().up ? "up" : "down"} tall={!props.inline} />}</Show>
      <Show when={m().ranges.length > 1}>
        <div class="iac-q-tabs" role="group" aria-label={t("assistant.card.range")}>
          <For each={m().ranges}>
            {(r, i) => (
              <button type="button" aria-pressed={(pick() ?? m().on) === i() ? "true" : "false"} onClick={() => setPick(i())}>
                {r.name}
              </button>
            )}
          </For>
        </div>
      </Show>
      <Show when={on()}>
        {(r) => (
          <dl class="iac-q-lohi num">
            <div>
              <dt>{t("assistant.card.low")}</dt>
              <dd>{fmt(r().lo)}</dd>
            </div>
            <div>
              <dt>{t("assistant.card.high")}</dt>
              <dd>{fmt(r().hi)}</dd>
            </div>
          </dl>
        )}
      </Show>
      <Rows rows={m().rows} inline={props.inline} />
      <Note note={m().note} />
    </>
  );
}

function Stat(props: { d: Record<string, unknown>; inline: boolean }): JSX.Element {
  const m = createMemo(() => statModel(props.d));
  return (
    <>
      <div class="iac-q-head">
        <BigFigure big={m().big} />
        <Show when={m().change}>
          <span class={["iac-q-chg num", m().up === true ? "up" : m().up === false ? "down" : ""].join(" ")}>
            <b>{m().change}</b>
            <Show when={m().changeNote}>
              <span>{m().changeNote}</span>
            </Show>
          </span>
        </Show>
      </div>
      <Show when={m().pts.length >= 2}>
        <Spark pts={m().pts} tall={!props.inline} />
      </Show>
      <Show when={m().stats.length}>
        <div class={{ "iac-q-stats": true, "iac-q-two": m().stats.length === 4 || m().stats.some((s) => s.value.length > 9) }}>
          <For each={m().stats}>
            {(s) => (
              <div>
                <span>{s.label}</span>
                <b class="num">{s.value}</b>
              </div>
            )}
          </For>
        </div>
      </Show>
      <Rows rows={m().rows} inline={props.inline} />
      <Note note={m().note} />
    </>
  );
}

function Compare(props: { d: Record<string, unknown>; inline: boolean }): JSX.Element {
  const m = createMemo(() => compareModel(props.d));
  // In the chat: the best pick (else the first) and the next; Expand shows them all side by side.
  const shown = () => {
    if (!props.inline) return m().options.map((o, i) => ({ o, i }));
    const all = m().options.map((o, i) => ({ o, i }));
    const b = m().best;
    const first = b != null ? all.filter((x) => x.i === b) : [];
    return [...first, ...all.filter((x) => x.i !== b)].slice(0, 2);
  };
  // The pick is said once, on its own option; over them only a verdict someone wrote, never a counted one.
  const verdict = () => (typeof props.d.verdict === "string" ? props.d.verdict : "");
  return (
    <>
      <Show when={verdict()}>{(v) => <p class="iac-q-say">{v()}</p>}</Show>
      <ul class={{ "iac-q-opts": true, "iac-q-all": !props.inline }}>
        <For each={shown()}>
          {(x) => (
            <li class={{ best: m().best === x.i }}>
              <div class="iac-q-on">
                <span>{x.o.name}</span>
                <Show when={m().best === x.i}>
                  <span class="iac-tag">{m().bestLabel}</span>
                </Show>
              </div>
              <dl>
                <For each={m().fields}>
                  {(f) => (
                    <div>
                      <dt>{f}</dt>
                      <dd class="num">{x.o.values[f] || "\u2013"}</dd>
                    </div>
                  )}
                </For>
              </dl>
              <Show when={x.o.note}>
                <p class="iac-q-note">{x.o.note}</p>
              </Show>
            </li>
          )}
        </For>
      </ul>
      <More n={m().options.length - shown().length} />
      <Note note={m().note} />
    </>
  );
}

function Check(props: { done: boolean }): JSX.Element {
  return (
    <span class={{ "iac-q-box": true, done: props.done }} aria-hidden="true">
      <Show when={props.done}>
        <Ic i="i-check" class="ic xs" />
      </Show>
    </span>
  );
}

function ListCard(props: { d: Record<string, unknown>; inline: boolean }): JSX.Element {
  const m = createMemo(() => listModel(props.d));
  const shown = () => (props.inline ? m().items.slice(0, INLINE_MOST) : m().items);
  return (
    <>
      <Show when={m().check && m().items.length}>
        <div class="iac-q-prog">
          <div class="iac-q-bar" role="progressbar" aria-valuemin="0" aria-valuemax={m().items.length} aria-valuenow={m().done} aria-label={t("assistant.card.doneOf", { done: m().done, n: m().items.length })}>
            <i style={{ width: `${(100 * m().done) / Math.max(1, m().items.length)}%` }} />
          </div>
          <span class="num" aria-hidden="true">
            {m().headline}
          </span>
        </div>
      </Show>
      <ul class={{ "iac-q-list": true, check: m().check }}>
        <For each={shown()}>
          {(it) => (
            <li class={{ done: it.done }}>
              <Show when={m().check}>
                <Check done={it.done} />
              </Show>
              <span class="iac-q-l">
                {it.text}
                <Show when={it.note}>
                  <span class="iac-q-n">{it.note}</span>
                </Show>
              </span>
              <Show when={it.value}>
                <span class="iac-q-v num">{it.value}</span>
              </Show>
            </li>
          )}
        </For>
      </ul>
      <More n={m().items.length - shown().length} />
      <Note note={m().note} />
    </>
  );
}

function Timeline(props: { d: Record<string, unknown>; inline: boolean }): JSX.Element {
  const m = createMemo(() => timelineModel(props.d));
  // In the chat: the steps about the current one.
  const shown = () => {
    const all = m().events.map((e, i) => ({ e, i }));
    if (!props.inline || all.length <= INLINE_MOST) return all;
    const start = Math.max(0, Math.min(m().now - 2, all.length - INLINE_MOST));
    return all.slice(start, start + INLINE_MOST);
  };
  // A headline only when the card was given one: the current step is said once, in its place on the line.
  const given = () => (props.d.big != null && props.d.big !== "" ? m().headline : "");
  return (
    <>
      <Show when={given()}>{(g) => <span class="iac-q-big sm num">{g()}</span>}</Show>
      <ol class="iac-q-tl">
        <For each={shown()}>
          {(x) => (
            <li class={x.e.state} aria-current={x.e.state === "now" ? "step" : undefined}>
              <span class="iac-q-mk" aria-hidden="true">
                <Show when={x.e.state === "done"}>
                  <Ic i="i-check" class="ic xs" />
                </Show>
              </span>
              <span class="iac-q-t">{x.e.text}</span>
              <span class="iac-q-w num">{x.e.when}</span>
              <Show when={x.e.note}>
                <span class="iac-q-n">{x.e.note}</span>
              </Show>
            </li>
          )}
        </For>
      </ol>
      <More n={m().events.length - shown().length} />
      <Note note={m().note} />
    </>
  );
}

const DONUT_R = 50;
/** A slice's dash: its own length less a hair, so slices stand apart by the card's own tone (a whole ring has no gap). */
const donutGap = (share: number, of: number): string | undefined => (of > 1 ? `${Math.max(1, (share / 100) * 2 * Math.PI * DONUT_R - 2.5).toFixed(2)} 400` : undefined);

function Breakdown(props: { d: Record<string, unknown>; inline: boolean }): JSX.Element {
  const m = createMemo(() => breakdownModel(props.d));
  const slices = () => m().items.filter((x) => x.share > 0);
  const shown = () => (props.inline ? m().items.slice(0, INLINE_MOST) : m().items);
  return (
    <>
      <div class="iac-q-head">
        <BigFigure big={m().big} />
        <span class="iac-q-chg">
          <span>{m().totalLabel}</span>
        </span>
      </div>
      <Show
        when={m().donut}
        fallback={
          <ul class="iac-q-bars">
            <For each={shown()}>
              {(it) => (
                <li>
                  <span class="iac-q-bl">
                    <span>{it.label}</span>
                    <span class="num">
                      {it.shown}
                      <em>{Math.round(it.share)}%</em>
                    </span>
                  </span>
                  <span class="iac-q-tr">
                    <i style={{ width: `${it.bar.toFixed(1)}%`, background: it.colour }} />
                  </span>
                </li>
              )}
            </For>
          </ul>
        }
      >
        <div class="iac-q-donut">
          <svg viewBox="3 3 114 114" aria-hidden="true">
            <For each={donutArcs(m().items, 60, DONUT_R)}>{(a, i) => <path d={a[0]} stroke={a[1]} stroke-dasharray={donutGap(slices()[i()]!.share, slices().length)} />}</For>
          </svg>
          <ul>
            <For each={shown()}>
              {(it) => (
                <li>
                  <i style={{ background: it.colour }} />
                  <span>{it.label}</span>
                  <span class="num">{Math.round(it.share)}%</span>
                </li>
              )}
            </For>
          </ul>
        </div>
      </Show>
      <More n={m().items.length - shown().length} />
      <Note note={m().note} />
    </>
  );
}
