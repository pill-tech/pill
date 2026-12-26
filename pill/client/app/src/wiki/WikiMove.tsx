// "Move to" (UNIFIED_SPEC 7.9, "Moving a page"; slice Wiki 7; A5, A19 points 13 and 15 to 18): a page, or a whole
// sub-wiki with every page under it (`recursive: true`), moved to a place picked from a list. The kit's sheet, titled
// "Move to" (for a sub-wiki, how many pages move), named for what moves ("Move Restore a backup to"). Its body: the
// page's title, then one radio group named "Place": "Top of the wiki" first, then every sub-wiki in list order (on the
// desktop each name steps as in the list; on the phone each says where it sits in a second line); the place it sits in
// now says "Here now". "New sub-wiki" is one more row: a "Name" field with "Add" makes a place inside the chosen one
// (nothing is stored until the page moves), and a name typed and not added is added by Move first, with the same
// checks. Past about 12 places a search field stands above them. Under the places, main's one field for the last part
// of the address, "Name in the address": left alone, a move renames nothing. The picker's own line stands last, right
// over "Move". While a move is on its way Move reads "Moving" and keeps the focus, the places are held, and Cancel and
// Close stay live; leaving takes no move back, and a toast tells its outcome. Done: the sheet closes, a toast says
// "Moved to Recovery", the page stays open at its new address and the focus lands on its title. A move that waits for
// approval says "Sent to Inbox", as shipped (A5); left before the answer, a toast says it, with View ask. Mounted once,
// in the app's frame.

import { For, Show, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Sheet } from "../kit/Sheet";
import { toast } from "../kit/Toast";
import { go, hashOf, phone, place } from "../route";
import { send, status, the, useRows } from "../sync";
import { Ic, str } from "../ui";
import {
  NEW_NAME_MOST,
  PLACES_SEARCH_FROM,
  SLUG_MOST,
  alreadyWords,
  madeWords,
  moveOutcome,
  moveToast,
  newSubProblem,
  pickProblem,
  planMove,
  resolveAdd,
  pickerTitle,
  placeLabel,
  placeNames,
  placesOf,
  plain,
  slugFrom,
  stepOf,
  subName,
  topicTree,
} from "./words";
import type { Place } from "./words";
import { folderOf } from "./wikiLinks";
import { projectOnly, scopeArgs, wikiPlace } from "./scope";
import type { WikiScope } from "./scope";

/** The rows of a wiki's pages, archived ones too: a project's, or a contact's. */
export const wikiRows = (s: WikiScope) => ({ kind: "wiki_page", where: scopeArgs(s) });

/**
 * What is being moved: a page by its slug, or with `folder` every page at and under a sub-wiki's path, in `scope`'s
 * wiki.
 */
interface Moving {
  scope: WikiScope;
  from: string;
  folder: boolean;
  /** What it is called: the page's title, or the sub-wiki's name. */
  title: string;
}

const [moving, setMoving] = createSignal<Moving | null>(null, { ownedWrite: true });

/** Opens the picker. The kit's sheet gives the focus back to what opened it. */
export function openMove(m: Moving): void {
  setMoving(m);
}

/** Focus put on what a move or a pick opened, its title, once it is drawn: never left in the list. */
export function land(id: string, tries = 20): void {
  requestAnimationFrame(() => {
    const h = document.getElementById(id);
    if (h) return h.focus({ preventScroll: true });
    if (tries > 0) land(id, tries - 1);
  });
}

const FAILED = (folder: boolean) => `${folder ? "The docs did not move" : "The doc did not move"}. Check the connection and try again.`;

function Move(props: { m: Moving; close: () => void }): JSX.Element {
  const pages = useRows("wiki_page", () => wikiRows(props.m.scope));
  // A project's Rules page stays where it is; a contact's `rules` moves like any page.
  const rules = projectOnly(props.m.scope);
  const uid = `wkm-${Math.random().toString(36).slice(2, 8)}`;
  const here = folderOf(props.m.from);
  const [chosen, setChosen] = createSignal(here, { ownedWrite: true });
  const [name, setName] = createSignal(props.m.from.slice(here ? here.length + 1 : 0), { ownedWrite: true });
  // Places made here, kept until the page moves (nothing is stored before).
  const [made, setMade] = createSignal<Place[]>([], { ownedWrite: true });
  const [adding, setAdding] = createSignal(false, { ownedWrite: true });
  const [typed, setTyped] = createSignal("", { ownedWrite: true });
  const [addTried, setAddTried] = createSignal(false, { ownedWrite: true });
  const [find, setFind] = createSignal("", { ownedWrite: true });
  const [line, setLine] = createSignal("", { ownedWrite: true });
  const [sending, setSending] = createSignal(false, { ownedWrite: true });
  const [asked, setAsked] = createSignal<string | null>(null, { ownedWrite: true });
  let gone = false;
  onCleanup(() => {
    gone = true;
  });
  let moveBtn: HTMLButtonElement | undefined;
  let sentHeading: HTMLElement | undefined;

  // Every place in list order, the made ones under the place they were made in.
  const places = createMemo<Place[]>(() => {
    // A sub-wiki that holds only archived pages is not offered: it is not in the list either (M8).
    const base = placesOf(topicTree(pages().filter((p) => !p.archived), rules, rules), props.m.folder ? props.m.from : undefined);
    const out: Place[] = [];
    for (const p of base) {
      out.push(p);
      for (const n of made()) if (folderOf(n.path) === p.path) out.push(n);
    }
    // A place made under another made one.
    for (const n of made()) if (!out.includes(n)) out.splice(out.findIndex((p) => p.path === folderOf(n.path)) + 1, 0, n);
    return out;
  });
  const shown = createMemo(() => {
    const q = find().trim().toLowerCase();
    if (!q) return places();
    return places().filter((p) => p.path === chosen() || placeLabel(p).toLowerCase().includes(q));
  });
  const moveCount = () => (props.m.folder ? pages().filter((p) => p.slug === props.m.from || String(p.slug).startsWith(`${props.m.from}/`)).length : 1);
  const problem = createMemo(() => pickProblem(props.m.from, chosen(), name(), pages(), props.m.folder, rules));
  const chosenName = () => (chosen() ? subName(chosen()) : "the top of the wiki");
  // The third check is said as soon as the field shows under a place five deep already; the other two once Add is pressed.
  const addWhy = () => {
    const p = newSubProblem(typed(), chosen());
    return p.startsWith("A sub-wiki can sit") || addTried() ? p : "";
  };

  /**
   * Adds the typed name as a place inside the chosen one and chooses it; one already there is chosen instead. Returns
   * the place's path, or null when the name is refused: a signal just written reads its old value until the next
   * flush, so the caller uses this path and never reads `chosen()` back in the same step.
   */
  const add = (): string | null => {
    setAddTried(true);
    const up = untrack(chosen);
    const r = resolveAdd(untrack(typed), up, untrack(places));
    if (r.path === null) return null;
    if (r.existing) setLine(alreadyWords(r.existing.name));
    else {
      const p: Place = { path: r.path, name: subName(r.path), depth: placeNames(r.path).length, within: up ? `In ${placeNames(up).join(", ")}` : "" };
      setMade((m) => [...m, p]);
      setLine(madeWords(p.name, props.m.folder));
    }
    setChosen(r.path);
    setAdding(false);
    setTyped("");
    setAddTried(false);
    return r.path;
  };

  // Its project's Inbox, open on the ask the move waits on when the hub named it. Never under the screen shown: the toast
  // that offers it is over any (`GoOpts.under`).
  const project = props.m.scope.kind === "project" ? props.m.scope.project : null;
  const toInbox = (ask: string | null) => go({ project, screen: ask ? { kind: "needs", ask } : { kind: "needs" } }, { under: null });
  /** Said when the sheet is gone by the time a move waits for approval: what waits, and where. */
  const sentToast = (ask: string | null) => {
    const where = project ? str(the().row("project", project)?.name).trim() : "";
    return {
      text: "Move sent to Inbox for approval",
      subtitle: where ? `${props.m.title} in ${where}` : props.m.title,
      actions: [{ label: ask ? "View ask" : "Open Inbox", run: () => toInbox(ask) }],
    };
  };

  const submit = async () => {
    if (sending()) return;
    // A name typed under "New sub-wiki" and not added is added first, with the same checks; a fault holds the move.
    // The place it makes is used from here on as returned, never read back from `chosen` (Solid 2 reads the old value
    // of a signal until the next flush).
    let dest = untrack(chosen);
    if (untrack(adding) && untrack(typed).trim()) {
      const made = add();
      if (made === null) return;
      dest = made;
    }
    const plan = planMove(props.m.from, dest, untrack(name), untrack(pages), props.m.folder, rules);
    if (plan.off) {
      if (plan.why) setLine(plan.why);
      return;
    }
    if (status()?.line !== "open") return void setLine(FAILED(props.m.folder));
    const to = plan.to;
    const from = hashOf(untrack(place));
    const own = hashOf(wikiPlace(props.m.scope, props.m.folder ? { folder: props.m.from } : { slug: props.m.from }));
    setSending(true);
    setLine("");
    try {
      const a = await send("wiki.move", { ...scopeArgs(props.m.scope), from: props.m.from, to, recursive: props.m.folder }).answer;
      const o = moveOutcome(a, props.m.from, to, props.m.folder);
      if (o.kind === "refused") {
        // A refusal the hub does give is said in its own words.
        const why = a.ok ? FAILED(props.m.folder) : plain(a.reason, FAILED(props.m.folder));
        if (gone) return toast({ text: moveToast(false, to, props.m.folder), tone: "fault" });
        setLine(why);
        return void requestAnimationFrame(() => moveBtn?.focus());
      }
      if (o.kind === "asked") {
        if (gone) return toast(sentToast(o.ask));
        setAsked(o.ask);
        return void requestAnimationFrame(() => sentHeading?.isConnected && sentHeading.focus());
      }
      toast(moveToast(true, o.to, props.m.folder));
      const stayed = hashOf(untrack(place)) === from;
      const still = hashOf(untrack(place)) === own;
      if (!gone) props.close();
      // The page (or sub-wiki) stays open at its new address: its entry is written over, so Back does not land on the
      // old one, which holds nothing now. Gone elsewhere meanwhile, the move opens nothing.
      if (still || (stayed && !gone)) {
        go(wikiPlace(props.m.scope, props.m.folder ? { folder: o.to } : { slug: o.to }), { replace: still });
        if (!gone || still) land(props.m.folder ? "wk-ovt" : "wk-dt");
      }
    } catch {
      if (gone) return toast({ text: moveToast(false, to, props.m.folder), tone: "fault" });
      setLine(FAILED(props.m.folder));
      requestAnimationFrame(() => moveBtn?.focus());
    } finally {
      if (!gone) setSending(false);
    }
  };

  return (
    <Show
      when={asked() === null}
      fallback={
        <div class="wkm-sent" role="status">
          <p class="wkm-st" tabindex="-1" ref={(el) => (sentHeading = el)}>
            <Ic i="i-ask" class="ic" />
            Sent to Inbox
          </p>
          <p class="wkm-d">It touches a pinned doc, so it waits for approval. It stays where it is until then.</p>
          <div class="wk-acts end">
            <Show when={asked()}>
              {(ask) => (
                <button
                  type="button"
                  class="wk-btn sec wkm-open"
                  onClick={() => {
                    props.close();
                    toInbox(ask());
                  }}
                >
                  Open in Inbox
                </button>
              )}
            </Show>
            <button type="button" class="wk-btn pri wkm-done" onClick={() => props.close()}>
              Done
            </button>
          </div>
        </div>
      }
    >
      <form
        class="wkm-f"
        novalidate
        aria-busy={sending() ? "true" : undefined}
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <p class="wkm-what">{props.m.title}</p>
        <Show when={places().length > PLACES_SEARCH_FROM}>
          <label class="wkm-find">
            <Ic i="i-search" class="ic" />
            <input type="search" autocorrect="off" spellcheck="false" aria-label="Search places" placeholder="Search places" autocomplete="off" value={find()} disabled={sending()} onInput={(e) => setFind(e.currentTarget.value)} />
          </label>
        </Show>
        <fieldset class="wkm-places" disabled={sending()}>
          <legend class="sr">Place</legend>
          <For each={shown()} keyed={(p) => p.path}>
            {(p) => {
              const isHere = () => p().path === here && !made().includes(p());
              return (
                <label class="wkm-pl" data-chosen={chosen() === p().path ? "" : undefined} style={{ "--wk-step": String(phone() ? 0 : stepOf(p().depth)) }}>
                  <input
                    type="radio"
                    name={`${uid}-place`}
                    class="wkm-r"
                    value={p().path}
                    checked={chosen() === p().path}
                    aria-label={isHere() ? `${placeLabel(p())}, here now` : placeLabel(p())}
                    onChange={() => {
                      setChosen(p().path);
                      setLine("");
                      setAdding(false);
                    }}
                  />
                  <span class="wkm-pt">
                    <span class="wkm-pn">{p().name}</span>
                    <Show when={isHere() || (phone() && p().within)}>
                      <span class="wkm-ps">{isHere() ? (phone() && p().within ? `Here now, ${p().within.charAt(0).toLowerCase()}${p().within.slice(1)}` : "Here now") : p().within}</span>
                    </Show>
                  </span>
                  <Show when={chosen() === p().path}>
                    <Ic i="i-check" class="ic wkm-ck" />
                  </Show>
                </label>
              );
            }}
          </For>
          <Show
            when={adding()}
            fallback={
              <button type="button" class="wkm-pl wkm-new" onClick={() => (setAdding(true), setAddTried(false))}>
                <span class="wkm-pt">
                  <span class="wkm-pn">New sub-wiki</span>
                </span>
                <Ic i="i-plus" class="ic" />
              </button>
            }
          >
            <div class="wkm-add">
              <label class="wk-fld">
                <span class="wk-lb">Name</span>
                <span class="wkm-addr">
                  <input
                    name="sub"
                    autocomplete="off"
                    maxlength={NEW_NAME_MOST}
                    value={typed()}
                    aria-invalid={addWhy() ? "true" : "false"}
                    aria-describedby={`${uid}-goes ${uid}-ae`}
                    ref={(el) => queueMicrotask(() => el.focus())}
                    onInput={(e) => {
                      setTyped(e.currentTarget.value);
                      setAddTried(false);
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        add();
                      } else if (e.key === "Escape") {
                        e.preventDefault();
                        e.stopPropagation();
                        setAdding(false);
                      }
                    }}
                  />
                  <button type="button" class="wk-btn sec wkm-addb" onClick={() => add()}>
                    Add
                  </button>
                </span>
                <span id={`${uid}-goes`} class="wkm-goes">
                  It goes in {chosenName()}.
                </span>
                <span id={`${uid}-ae`} class="wk-err" aria-live="polite">
                  {addWhy()}
                </span>
              </label>
            </div>
          </Show>
        </fieldset>
        <label class="wk-fld">
          <span class="wk-lb">Name in the address</span>
          <input
            name="name"
            class="wk-mono"
            autocomplete="off"
            autocorrect="off"
            spellcheck="false"
            autocapitalize="off"
            maxlength={SLUG_MOST}
            value={name()}
            disabled={sending()}
            aria-invalid={problem().why && name() !== untrack(() => props.m.from.slice(here ? here.length + 1 : 0)) ? "true" : "false"}
            onInput={(e) => {
              const v = e.currentTarget.value.toLowerCase();
              if (v !== e.currentTarget.value) e.currentTarget.value = v;
              setName(v);
              setLine("");
            }}
            onBlur={(e) => {
              // A name typed as words is made an address part, as a new page's is.
              const v = e.currentTarget.value;
              if (v && slugFrom(v) && slugFrom(v) !== v) setName(slugFrom(v));
            }}
          />
        </label>
        {/* The picker's one line: last in the body, right over Move; empty until there is something to say. */}
        <p class="wkm-line" role="status">
          {line() || problem().why}
        </p>
        <div class="wk-acts end wkm-foot">
          <button type="button" class="wk-btn sec wkm-cancel" onClick={() => props.close()}>
            Cancel
          </button>
          <button
            type="submit"
            ref={(el) => (moveBtn = el)}
            class="wk-btn pri wkm-go"
            aria-disabled={sending() || problem().off ? "true" : undefined}
            data-count={moveCount()}
          >
            {sending() ? "Moving" : "Move"}
          </button>
        </div>
      </form>
    </Show>
  );
}

/** The picker itself: mounted once, in the app's frame. Cancel and Close stay live while a move is on its way. */
export function WikiMoveDialog(): JSX.Element {
  const close = () => setMoving(null);
  const pages = useRows("wiki_page", () => (moving()?.folder ? wikiRows(moving()!.scope) : null));
  const count = () => {
    const m = moving();
    if (!m?.folder) return 1;
    return pages().filter((p) => p.slug === m.from || String(p.slug).startsWith(`${m.from}/`)).length;
  };
  return (
    <Sheet
      open={!!moving()}
      title={pickerTitle(!!moving()?.folder, count())}
      label={moving() ? `${moving()!.folder ? `Move ${moving()!.title} and its docs` : `Move ${moving()!.title}`} to` : undefined}
      onClose={close}
      class="wkm"
      initialFocus=".wkm-pl[data-chosen] input"
    >
      <Show when={moving()} keyed>
        {(m) => <Move m={m} close={close} />}
      </Show>
    </Sheet>
  );
}
