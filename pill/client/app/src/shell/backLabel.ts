// The name the app gives a screen (the locked glossary): what a swipe's pill says of where Back lands, and what a crumb is
// called (`breadcrumbs.ts`). "Inbox", "Home", a thread's title, "Models". Pure over a resolver of names (`Names`);
// `liveNames` reads them from the device's copy, kept current while a screen reads them.

import { createSignal, getObserver, onCleanup, runWithOwner } from "solid-js";
import type { Accessor } from "solid-js";
import type { Row } from "@pill/sync";
import "../i18n/catalogs/en/shell";
import { t } from "../i18n/t";
import type { Key } from "../i18n/types";
import type { Place } from "../route";
import { the } from "../sync";
import { inboxHistoryActive } from "../asks/historyOffered";
import { terminalAway } from "../terminal/offered";
import { chatTitle } from "../chat/names";
import { titleOf as askTitle } from "../asks/askTitle";
import { noticeSheetParts } from "../asks/mobileInbox";
import { parseTaskTitle } from "../outcome/title";
import { saidName } from "./crumbNames";
import { settingsPageName } from "./settingsPageNames";
import { viewName } from "../views/model";
import { heldWikiPages } from "../wiki/pages";

/** Settings names its pages here as it loads (the leaf `settingsPageNames.ts`, which imports nothing of the app). */
export { nameSettingsPages } from "./settingsPageNames";

/** Names of things the device holds, by id; an empty string when it does not hold the row (yet). */
export interface Names {
  project?: (id: string) => string;
  thread?: (id: string) => string;
  /** A run's task, by its thread and its address there (a run is no row of its own). */
  run?: (thread: string, run: string) => string;
  outcome?: (id: string) => string;
  item?: (id: string) => string;
  routine?: (id: string) => string;
  role?: (id: string) => string;
  contact?: (id: string) => string;
  /** An ask's title, and a notice's first line. */
  ask?: (id: string) => string;
  notice?: (id: string) => string;
  deliverable?: (id: string) => string;
  /** A View's title, by its slug in its project (Home's: `null`). */
  view?: (slug: string, project: string | null) => string;
  /** A wiki doc's title, by its slug in its wiki (a project's, or a contact's). */
  wiki?: (slug: string, scope: { project: string } | { contact: string }) => string;
  /** The assistant's name, as the In-app chat and its sidebar row say it. */
  assistant?: () => string;
  /** A board channel's name, by its address part (a path, or an id). */
  channel?: (channel: string) => string;
  /** A page of Settings by its area and its path there, as the page's own bar names it ("Claude Code", "pill-router"). */
  settings?: (area: string, path: string[]) => string;
}

/** The assistant's name when the workspace names none (`ui.tsx` `ASSISTANT_NAME`). */
const ASSISTANT_FALLBACK = "Pill-E";

/** The owner's own lines in the Assistant (`you-0`, `you-1`: one per channel address): drawn as "You", never as a contact. */
const isYou = (id: string | null | undefined): boolean => /^you-\d+$/.test(id ?? "");

/** An id as the hub writes one (`bch_01…`, `prj_01…`): never a name. */
const isId = (part: string): boolean => /^[a-z]{2,5}_[0-9A-Za-z]{6,}$/.test(part);

/** Settings' areas by their address part, as the list of areas names them. */
const AREA_NAMES = {
  general: "shell.area.general",
  appearance: "shell.area.appearance",
  notifications: "shell.area.notifications",
  agents: "shell.area.agents",
  models: "common.models",
  skills: "shell.area.skills",
  integrations: "shell.area.integrations",
  memory: "common.memory",
  vault: "shell.area.vault",
  voice: "shell.area.voice",
  places: "shell.area.places",
  "isolated-vms": "shell.area.vms",
  devices: "shell.area.devices",
  updates: "shell.area.updates",
  projects: "common.projects",
} as const satisfies Record<string, Key>;
const areaName = (area: string): string => (Object.hasOwn(AREA_NAMES, area) ? t(AREA_NAMES[area as keyof typeof AREA_NAMES]) : "");

/** The Assistant's tabs as drawn. */
const TAB_NAMES = { approved: "shell.crumb.approved", lines: "shell.crumb.channels", requests: "shell.crumb.requests" } as const satisfies Record<string, Key>;
const tabName = (tab: string): string => (Object.hasOwn(TAB_NAMES, tab) ? t(TAB_NAMES[tab as keyof typeof TAB_NAMES]) : t("common.assistant"));

/** A word of an address read as a name ("prices" → "Prices"); none for an id (`int_01…`). */
const wordName = (part: string): string => (isId(part) ? "" : part.charAt(0).toUpperCase() + part.slice(1).replace(/[-_]+/g, " "));

/** A path's last name: a folder's or a file's. */
const lastName = (path: string): string => path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path;

/** A wiki page's or folder's name from its slug: its last part, words spaced. */
const slugName = (slug: string): string => wordName(slug.split("/").pop() || slug);

/**
 * The name of the screen a place opens, as a Back or Forward says it. Never an id: what the device does not hold yet
 * falls back to the kind of screen it is ("Thread", "Outcome").
 */
export function placeLabel(p: Place, names: Names = {}): string {
  const s = p.screen;
  const projectName = () => (p.project ? names.project?.(p.project) || t("common.project") : t("common.home"));
  switch (s.kind) {
    case "none":
      return projectName();
    case "thread":
      if (s.lineage) return t("common.lineage");
      return (s.run && names.run?.(s.id, s.run)) || names.thread?.(s.id) || t("common.thread");
    case "new":
      return p.project ? t("common.newDiscussion") : t("common.newThread");
    case "needs":
      if (s.ask) return names.ask?.(s.ask) || t("common.ask");
      if (s.notice) return names.notice?.(s.notice) || t("common.notice");
      if (inboxHistoryActive(s)) return s.home ? t("shell.crumb.homeInboxHistory") : t("shell.crumb.inboxHistory");
      return t("common.inbox");
    case "runs":
      if (s.id) return names.routine?.(s.id) || t("common.routine");
      return t("common.routines");
    case "outcome":
      if (s.item) return names.item?.(s.item) || t("common.task");
      if (s.id === "other") return t("common.other");
      return names.outcome?.(s.id) || t("common.outcome");
    case "board":
      if (s.post) return t("common.post");
      // A channel by its name; one addressed by its id with no name held yet is the Board, never the id.
      if (s.channel) return names.channel?.(s.channel) || (isId(s.channel) ? t("common.board") : s.channel);
      return t("common.board");
    case "wiki":
      if (s.slug) return names.wiki?.(s.slug, s.contact ? { contact: s.contact } : { project: p.project ?? "" }) || slugName(s.slug) || t("common.wikiDoc");
      if (s.folder) return slugName(s.folder) || t("common.wiki");
      if (isYou(s.contact)) return t("shell.crumb.yourWiki");
      if (s.contact) return t("shell.crumb.wikiOf", { name: names.contact?.(s.contact) || t("common.contact") });
      return t("common.wiki");
    case "files":
      if (s.path) return lastName(s.path) || t("common.files");
      return t("common.files");
    case "terminal":
      return terminalAway(s) ? t("common.home") : t("common.terminal");
    case "deliverable":
      return names.deliverable?.(s.id) || t("common.deliverable");
    case "settings-page": {
      if (s.unknown || !s.area) return t("common.settings");
      if (s.area === "projects" && s.path?.length) return names.project?.(s.path[0]!) || t("shell.crumb.projectSettings");
      // A page under an area by the name its own bar draws; the address's last word only while that name is not known.
      const named = s.path?.length ? names.settings?.(s.area, s.path) : "";
      if (named) return named;
      const last = s.path?.at(-1);
      return (last && wordName(last)) || areaName(s.area) || t("common.settings");
    }
    case "settings":
      return t("common.settings");
    case "assistant":
      if (isYou(s.sel) && s.tab === "approved") return t("common.you");
      if (s.sel && s.tab === "approved") return names.contact?.(s.sel) || t("common.contact");
      if (s.tab) return tabName(s.tab);
      return t("common.assistant");
    case "chat":
      return isYou(s.contact) ? t("common.you") : names.contact?.(s.contact) || t("shell.crumb.chat");
    case "usage":
      return t("common.usage");
    case "roles":
      return s.role ? names.role?.(s.role) || t("common.role") : t("common.roles");
    case "queue":
      return t("common.queue");
    case "overview":
      return t("common.overview");
    case "agent-discussions":
      return t("common.agentActivity");
    case "deliverables":
      return t("common.deliverables");
    case "views":
      return t("common.views");
    case "view":
      return names.view?.(s.slug, p.project) || t("common.view");
    case "onboarding":
      return t("shell.crumb.setup");
    case "in-app":
      // The In-app chat is named as its sidebar row names it: the assistant's own name (`ui.tsx` ASSISTANT_NAME else).
      return names.assistant?.() || ASSISTANT_FALLBACK;
  }
}

/** A row a name reads, kept current while a screen reads it: watched for as long as one reader holds it. */
interface HeldRow {
  /** The copy it is watched in: a copy started since (another hub, signed in again) watches its own. */
  pill: object;
  value: Accessor<unknown>;
  stop: () => void;
  readers: number;
}

/** Rows read by names on screen, by kind and id: none is kept once its last reader is gone. */
const heldRows = new Map<string, HeldRow>();

/** Stops a row's watch; one in a copy stopped already (signed out) has nothing left to stop. */
const unwatch = (held: HeldRow): void => {
  try {
    held.stop();
  } catch {
    // Its copy is gone.
  }
};

/** Lets go of a row nobody reads any more: after the reader's own run, so a reader read again keeps its watch. */
const release = (key: string, held: HeldRow): void => {
  if (held.readers > 0) return;
  queueMicrotask(() => {
    if (held.readers > 0 || heldRows.get(key) !== held) return;
    heldRows.delete(key);
    unwatch(held);
  });
};

/**
 * A row from the device's copy. Read by what a screen tracks (a label in its markup, a memo, an effect), it is watched
 * until that reader runs again or is gone, so a name drawn before its row arrives is drawn again once it lands ("Back
 * to Noor", never stuck on "Back to Contact"); read untracked (a click, a component's body), it is the copy as it is.
 * Throws when the app is not started.
 */
export const heldRow = (kind: string, id: string): unknown => {
  const p = the();
  if (!getObserver() || typeof p.watchRow !== "function") return p.row(kind, id);
  const key = `${kind}\u0000${id}`;
  let held = heldRows.get(key);
  if (held && held.pill !== p) {
    heldRows.delete(key);
    unwatch(held);
    held = undefined;
  }
  if (!held) {
    // Made and watched outside the reader: the row outlives one run of it, and the watch may tell its value at once.
    held = runWithOwner(null, () => {
      const [value, set] = createSignal<unknown>(p.row(kind, id), { ownedWrite: true });
      const made: HeldRow = { pill: p, value, stop: () => {}, readers: 0 };
      made.stop = p.watchRow(kind, id, (row) => void set(() => row));
      return made;
    });
    heldRows.set(key, held);
  }
  const mine = held;
  try {
    onCleanup(() => {
      mine.readers--;
      release(key, mine);
    });
  } catch {
    // A scope that takes no cleanup (Solid's dev build throws for one inside `createTrackedEffect` or a ref callback):
    // the copy as it is, and nothing held for it.
    release(key, mine);
    return p.row(kind, id);
  }
  mine.readers++;
  return mine.value();
};

/** A row's name or title from the device's copy; empty when it is not held (or the app is not started). */
const rowName = (kind: string, field: string) => (id: string): string => {
  try {
    const v = (heldRow(kind, id) as Record<string, unknown> | null | undefined)?.[field];
    return typeof v === "string" ? v.trim() : "";
  } catch {
    return "";
  }
};

/** A row's name as `words` reads it; empty when the copy does not hold it. */
const rowWords = (kind: string, words: (row: Row) => string) => (id: string): string => {
  try {
    const row = heldRow(kind, id) as Row | null | undefined;
    return row ? words(row).trim() : "";
  } catch {
    return "";
  }
};

/** The first row of `kind` listed under `where` that `match` takes; null when none is held. */
export const listedRow = (kind: string, where: Record<string, string> | undefined, match: (row: Row) => boolean): Row | null => {
  try {
    const ids = the().list({ kind, ...(where ? { where } : {}) }) ?? [];
    for (const id of ids) {
      const row = the().row(kind, id) as Row | null | undefined;
      if (row && match(row)) return row;
    }
  } catch {
    // Not started yet.
  }
  return null;
};

/** The title of the row of `kind` listed under `where` whose fields match `match`; empty when none is held. */
const listedTitle = (kind: string, where: Record<string, string> | undefined, match: (row: Row) => boolean): string => {
  const titled = (row: Row): string => (typeof row.title === "string" ? row.title.trim() : "");
  const row = listedRow(kind, where, (r) => match(r) && !!titled(r));
  return row ? titled(row) : "";
};

/** A Wiki doc's title: from the whole rows while its Wiki is open, else as the sidebar's list of its project's docs has it. */
const wikiTitle = (slug: string, scope: { project?: string; contact?: string } | undefined): string => {
  const whole = listedTitle("wiki_page", scope as Record<string, string> | undefined, (r) => r.slug === slug);
  if (whole) return whole;
  try {
    const title = heldWikiPages(scope?.project).find((r) => r.slug === slug)?.title;
    return typeof title === "string" ? title.trim() : "";
  } catch {
    // Not started yet.
    return "";
  }
};

const placed = (screen: Place["screen"]): string => saidName({ project: null, screen });
/** A row's name in the device's copy, else the one its own screen said this session (`nameCrumb`). */
const nameOr = (row: (id: string) => string, screen: (id: string) => Place["screen"]) => (id: string): string => row(id) || placed(screen(id));

/** The names the device's copy holds, else those the screens that showed them said. */
export const liveNames: Names = {
  project: rowName("project", "name"),
  thread: nameOr(rowName("thread", "title"), (id) => ({ kind: "thread", id })),
  run: (id, run) => placed({ kind: "thread", id, run }),
  outcome: rowName("outcome", "title"),
  // Held while it is open: a closed task is named by the screen that showed it.
  // Without the code it opens with, as its page's own title is drawn.
  item: nameOr(rowWords("item", (i) => parseTaskTitle(typeof i.title === "string" ? i.title : "").title), (item) => ({ kind: "outcome", id: "", item })),
  // An answered ask and a dismissed notice leave the copy; an ask's title and a notice's first line as their pages say them.
  ask: nameOr(rowWords("ask", askTitle), (ask) => ({ kind: "needs", ask })),
  notice: nameOr(
    rowWords("notice", (n) => noticeSheetParts(typeof n.text === "string" ? n.text : "").title),
    (notice) => ({ kind: "needs", notice }),
  ),
  routine: rowName("routine", "name"),
  // As Roles names it: a project's Hive and Workhorse are kept in small letters.
  role: (id) => rowName("role", "name")(id).replace(/^./, (c) => c.toUpperCase()),
  // A contact's name as its page draws it: a group with no title of its own, or one that is only a member's number or
  // a provider's id, is "Group chat" (G44, `chat/names.ts`), never "Back to +1 (555) 010-0199".
  contact: (id) => {
    try {
      const c = heldRow("contact", id) as Row | null | undefined;
      return c ? chatTitle(c) : "";
    } catch {
      return "";
    }
  },
  // No device holds a deliverable's row: its surface says its name as it loads it (`DeliverableView`).
  deliverable: (id) => placed({ kind: "deliverable", id }),
  // An address its area does not know ("Not found") is named by its words instead.
  settings: settingsPageName,
  // A View's title as the app shows it (`views/model.ts`): hidden characters dropped, so one of only those is "View".
  view: (slug, project) => viewName(listedTitle("sidebar_page", undefined, (r) => r.slug === slug && ((r.project as string | null | undefined) ?? null) === project)),
  wiki: wikiTitle,
  assistant: () => {
    try {
      const ws = the().list({ kind: "workspace" })?.[0];
      const v = ws ? (heldRow("workspace", ws) as Record<string, unknown> | null | undefined)?.assistant_name : undefined;
      return typeof v === "string" ? v.trim() : "";
    } catch {
      return "";
    }
  },
};
