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

import { For, Match, Show, Switch, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "../ui";
import { Btn } from "../kit/Button";
import { Confirm, Sheet } from "../kit/Sheet";
import { Field, Seg, Toggle } from "../kit/Field";
import { toast } from "../kit/Toast";
import { copyText } from "../clipboard";
import { emptyFrame, frameSrc, handDoc } from "../shell/sandboxFrame";
import { lineDown } from "../sync";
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
import { FILES_RELEASED, cardAction, changedOf, getCard, revokeCard, shareCard, whyNotDrawn } from "./cardsData";
import type { Got } from "./cardsData";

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
  const title = () => view()?.title || props.card.title || "Card";
  const now = () => Date.now();
  const off = () => {
    const v = view();
    return !!v && !live(v, now());
  };
  const content = () => got()?.content ?? null;
  return (
    <div
      class={{ "iac-card": true, off: off() || props.card.gone, fresh: fresh(), wait: !got() && !failed() && !props.card.gone }}
      data-card={props.card.id}
      data-kind={view()?.kind ?? ""}
      data-sub={view()?.subkind ?? ""}
      role="group"
      aria-label={`${view() ? typeWord(view()!) : "Card"}: ${title()}`}
    >
      <div class="iac-card-hd">
        <span class="iac-card-t">{title()}</span>
        <Show when={content()?.kind === "structured" && (content() as { subtitle: string }).subtitle}>{(s) => <span class="iac-card-s">{s()}</span>}</Show>
      </div>
      <Switch>
        <Match when={props.card.gone}>
          <p class="iac-card-gone">This card is no longer kept</p>
        </Match>
        <Match when={view()?.status === "revoked"}>
          <p class="iac-card-gone">{view()?.visibility === "public_link" ? "Link turned off" : "Card removed"}</p>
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
      <Show when={failed() !== FILES_RELEASED && view()}>{(v) => <CardStrip view={v()} content={content()} onExpand={v().status !== "revoked" && expandable(content()) ? () => setExpanded(true) : undefined} />}</Show>
      <Sheet open={expanded() && !!content()} title={title()} wide onClose={() => setExpanded(false)} class="iac-card-sheet">
        <Show when={content()}>{(c) => <CardBody content={c()} thread={props.thread} id={props.card.id} inline={false} drawnIn={props.drawnIn} />}</Show>
      </Sheet>
    </div>
  );
}

/** Whether a card shows more on Expand than in the chat. */
function expandable(c: CardContent | null): boolean {
  if (!c) return false;
  if (c.kind === "interactive_html") return true;
  if (c.kind === "preview") return !!c.page || !!c.table || !!c.picture;
  const d = c.data;
  const many = (v: unknown) => Array.isArray(v) && v.length > INLINE_MOST;
  return many(d.items) || many(d.events) || many(d.rows) || (c.template === "compare" && Array.isArray(d.options) && d.options.length > 2);
}

// ------------------------------------------------------------------ the strip

/** What can be done with a card, in one quiet strip under it; nothing at all under one that is revoked. */
export function CardStrip(props: { view: CardView; content: CardContent | null; onExpand?: () => void }): JSX.Element {
  const [sharing, setSharing] = createSignal(false, { ownedWrite: true });
  const [revoking, setRevoking] = createSignal(false, { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const on = () => live(props.view, Date.now());
  const isPublic = () => props.view.visibility === "public_link";
  const note = () => linkNote(props.view, Date.now());
  const copy = async () => {
    const url = props.view.url;
    if (!url) return void toast("pill.link is off on this hub");
    toast((await copyText(url)) ? "Link copied" : "Couldn't copy");
  };
  const revoke = async () => {
    setBusy(true);
    try {
      await revokeCard(props.view.id);
      setRevoking(false);
      toast(isPublic() ? "Link turned off" : "Card removed");
    } catch (e) {
      toast(lineDown(e) ? "Offline: try again" : String((e as Error)?.message || "Couldn't revoke"));
    } finally {
      setBusy(false);
    }
  };
  return (
    <>
      <Show when={on() || note() || props.onExpand}>
        <div class="iac-card-acts">
          <Show when={props.onExpand}>
            {(go) => (
              <button type="button" class="iac-card-b" onClick={() => go()()}>
                <span>Expand</span>
              </button>
            )}
          </Show>
          <Show when={on()}>
            <Show
              when={isPublic()}
              fallback={
                <button type="button" class="iac-card-b" aria-label="Share as pill.link" title="Share as pill.link" onClick={() => setSharing(true)}>
                  <span>Share</span>
                </button>
              }
            >
              {/* No link while pill.link is off on the hub: said so, never a Copy link that copies nothing. */}
              <Show when={props.view.url} fallback={<span class="iac-card-n">pill.link off</span>}>
                <button type="button" class="iac-card-b" aria-label={props.view.password ? "Copy link, password required" : "Copy link"} title={expiryWord(props.view, Date.now())} onClick={() => void copy()}>
                  <Ic i="i-link" class="ic xs" />
                  <span>Copy link</span>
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
              <span>Revoke</span>
            </button>
          </Show>
        </div>
      </Show>
      <ShareSheet open={sharing()} view={props.view} onClose={() => setSharing(false)} />
      <Confirm
        open={revoking()}
        title="Revoke this card?"
        lead={isPublic() ? "Its pill.link and every unlock stop at once. It stays listed as revoked." : "It stops showing here and can never be shared."}
        ok="Revoke"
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
      if (!open) return;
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
      if (!out.view.url) toast("Shared · pill.link is off on this hub");
      else toast((await copyText(out.view.url)) ? "Shared · link copied" : "Shared");
    } catch (e) {
      setSaid(lineDown(e) ? "Offline: try again" : String((e as Error)?.message || "Couldn't share"));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Sheet
      open={props.open}
      title="Share as pill.link"
      onClose={props.onClose}
      class="iac-share"
      foot={
        <>
          <Btn onClick={props.onClose}>Cancel</Btn>
          <Btn kind="pri" disabled={busy() || !!trouble()} aria-busy={busy() ? "true" : "false"} onClick={() => void share()}>
            Share
          </Btn>
        </>
      }
    >
      <p class="iac-share-t">{props.view.title}</p>
      <div class="u-field">
        <label>Expires</label>
        <Seg label="Expires" value={days()} options={EXPIRY_CHOICES.map((c) => ({ value: String(c.days), name: c.name }))} onChange={(v) => setDays(v)} />
      </div>
      <Field label="Password" type="password" value={password()} onInput={(v) => setPassword(v)} hint="Optional · 6 characters or more" error={trouble()} />
      <Toggle label="Hide preview" hint="Link previews show only Shared via Pill" checked={hide() || !!password()} disabled={!!password()} onChange={(v) => setHide(v)} />
      <p class="iac-share-note">Anyone with the link{password().trim() ? " and password" : ""} can open it · not end-to-end encrypted</p>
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
          {(s) => <Structured c={s()} inline={props.inline} />}
        </Match>
        <Match when={c().kind === "interactive_html" && (c() as Extract<CardContent, { kind: "interactive_html" }>)}>
          {(m) => (
            <>
              <Show when={props.inline && (m().caption || m().subcaption || m().summary)}>
                <p class="iac-card-cap">{[m().subcaption, m().summary].filter(Boolean).join(" · ") || m().caption}</p>
              </Show>
              <Frame page={m().page} title={m().title} card={props.id} inline={props.inline} actions drawnIn={props.drawnIn} onLoad={props.onLoad} onExpand={props.onExpand} />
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
 */
function Frame(props: { page: string; title: string; card: string; inline: boolean; actions: boolean; drawnIn?: string; onLoad?: () => void; onExpand?: () => void }): JSX.Element {
  let frame: HTMLIFrameElement | undefined;
  let unhand: (() => void) | undefined;
  const [height, setHeight] = createSignal<number | null>(null, { ownedWrite: true });
  // A new frame only for a new page: a re-read that brings the same page (a Share, a revoke, another version of the
  // card) keeps the running one and its state. The page is held by its text, not by the read it came in.
  const page = createMemo(() => props.page, { equals: (a, b) => a === b });
  const made = createMemo(() => ({ page: page(), channel: channel() }));
  const hear = (e: MessageEvent) => {
    if (!frame || e.source !== frame.contentWindow) return;
    const m = readFrameMessage(e.data);
    if (!m) return;
    if (m.kind === "size") return void setHeight(m.height);
    if (!props.actions) return;
    cardAction(props.card, m.payload, props.drawnIn).then(
      () => toast("Sent"),
      (err: unknown) => toast(lineDown(err) ? "Offline: not sent" : String((err as Error)?.message || "Not sent")),
    );
  };
  window.addEventListener("message", hear);
  const mount = (el: HTMLIFrameElement, m: { page: string; channel: string }) => {
    unhand?.();
    frame = el;
    setHeight(null);
    unhand = handDoc(el, m.channel, m.page, window, () => props.onLoad?.());
  };
  onCleanup(() => {
    window.removeEventListener("message", hear);
    unhand?.();
    if (frame) emptyFrame(frame);
  });
  // Expanded: the page's own height once it says it (180 to 2000), 560 until then.
  const h = () => (props.inline ? inlineHeight(height()) : height() !== null ? Math.max(180, Math.min(height()!, 2000)) : 560);
  return (
    <div class={{ "iac-frame": true, inline: props.inline }} style={{ height: `${h()}px` }}>
      <Show when={made()} keyed>
        {(m) => <iframe ref={(el) => mount(el, m)} sandbox={FRAME_SANDBOX} src={frameSrc(m.channel)} title={props.title} referrerpolicy="no-referrer" loading="lazy" />}
      </Show>
      <Show when={props.inline && (height() ?? 0) > inlineHeight(height())}>
        <button type="button" class="iac-frame-more" onClick={() => props.onExpand?.()} aria-label={`Expand ${props.title}`}>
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
      if (!props.thread) return void toast("Open it from its project");
      void import("../thread/DeliverableCard").then((m) => m.openDeliverable(props.thread!, s.deliverable)).catch(() => toast("Couldn't open it"));
      return;
    }
    void import("../files/threadFile").then((f) => f.openKeptFile(props.thread, s.attachment, p().title || "File", false)).catch(() => toast("Couldn't open it"));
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
              <span>{p().preview === "video" ? "Play" : "Open"}</span>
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
            <button type="button" class="iac-pic" onClick={() => (props.inline ? props.onExpand?.() : open())} aria-label={`${props.inline ? "Expand" : "Open"} ${p().title}`}>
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
                <For each={props.t.columns}>{(_, i) => <td class={{ r: numeric()[i()] }}>{cellWords(r[i()])}</td>}</For>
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

function Structured(props: { c: Extract<CardContent, { kind: "structured" }>; inline: boolean }): JSX.Element {
  const d = () => props.c.data;
  return (
    <div class="iac-qc" data-template={props.c.template}>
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
      <Show when={props.c.summary && props.c.template !== ""}>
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
      <p class="iac-more num">+{props.n} more</p>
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
        <div class="iac-q-tabs" role="group" aria-label="Range">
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
              <dt>Low</dt>
              <dd>{fmt(r().lo)}</dd>
            </div>
            <div>
              <dt>High</dt>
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
          <div class="iac-q-bar" role="progressbar" aria-valuemin="0" aria-valuemax={m().items.length} aria-valuenow={m().done} aria-label={`${m().done} of ${m().items.length} done`}>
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
