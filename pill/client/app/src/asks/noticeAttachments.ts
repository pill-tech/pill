// What a notice carries besides its words: the files pinned to it (`deliverable_pin`, 1 to 12, in the order pinned) and
// the web links posted with it (`notice_post` `links`, 1 to 12). Pure, for the Inbox's rows (`NeedsYou`,
// `MobileInbox`), Notice Focus (`NoticeView`) and the notice's sheet (`NoticeDetailSheet`) alike.

import type { Row } from "@pill/sync";
import { pinsComing } from "./askPin";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";

/** The most links one notice carries (`NOTICE_LINKS_MOST`, the hub's own bound). */
export const NOTICE_LINKS_MOST = 12;

const text = (v: unknown): string => (typeof v === "string" ? v : "");

/** A web address an ask or a notice may link to: `https://` or `http://` only. */
export const safeWeb = (url: unknown): string | null => {
  const u = text(url).trim();
  return /^https?:\/\/\S+$/i.test(u) ? u : null;
};

/** A web address's host (`example.com`), else nothing. */
export const hostOf = (url: string): string => {
  try {
    return new URL(url).host;
  } catch {
    return "";
  }
};

/**
 * What a link card says, line by line: its head (the title, else the host, else the address), its note, and the host
 * under them only when the head does not already say it (an untitled link, or one titled by its host, names it once).
 */
export function linkCardLines(block: { url?: unknown; title?: unknown; note?: unknown }): { head: string; note: string; host: string } | null {
  const url = safeWeb(block.url);
  if (!url) return null;
  const host = hostOf(url);
  const head = text(block.title).trim() || host || url;
  return { head, note: text(block.note).trim(), host: host && host !== head ? host : "" };
}

/** A notice's links that may be drawn (`https://` or `http://` alone), in the order posted, at most 12. */
export function noticeLinks(notice: Row | null | undefined): Row[] {
  const all = (notice as { links?: unknown } | null | undefined)?.links;
  if (!Array.isArray(all)) return [];
  return all.filter((l): l is Row => !!l && typeof l === "object" && safeWeb((l as Row).url) !== null).slice(0, NOTICE_LINKS_MOST);
}

/**
 * The one link that is what a notice is for, drawn as its first action in place of a link card: the only link, by name,
 * of an active notice Pill itself wrote for the member (`for_member`), with no file (a payment Link did not cancel: Open
 * in Link). Never a link of anyone else's notice, an agent's least of all: that stays a card, its address said.
 */
export function noticePrimaryLink(notice: Row | null | undefined): Row | null {
  if (!notice || notice.past || notice.for_member !== true || (notice.from as { kind?: unknown } | undefined)?.kind !== "hub" || pinsComing(notice)) return null;
  const links = noticeLinks(notice);
  return links.length === 1 && text(links[0]!.title).trim() ? links[0]! : null;
}

/** The hub's notices of a payment the member denied that Link did not cancel, or has not said it did, by how their keys start
 *  (`proto/src/rows.rs` `SPEND_NOT_CANCELLED_NOTICE`, `SPEND_CANCEL_UNCONFIRMED_NOTICE`); the rest is their ask's id. */
const SPEND_NOTICE = /^spend-(?:not-cancelled|cancel-unconfirmed):(ask_[0-9A-HJKMNP-TV-Z]{26})$/;

/**
 * The ask a notice of Pill's own is about: answered, it has left the Inbox and its thread, and what is left to do of it
 * (Cancel again) is only there. None of any other notice, whoever posted it: a key anyone else gives is kept under their
 * own name.
 */
export function noticeAsk(notice: Row | null | undefined): string | null {
  if (!notice || (notice.from as { kind?: unknown } | undefined)?.kind !== "hub") return null;
  return SPEND_NOTICE.exec(text(notice.key))?.[1] ?? null;
}

/** What a link is called on one line: its title, else its host, else its address. */
export function linkName(link: Row): string {
  const url = safeWeb(link.url) ?? "";
  return text(link.title).trim() || hostOf(url) || url;
}

/** A count said as a token: `1 link`, `3 links`. */
const linksSaid = (n: number) => (n === 1 ? t("asks.link1") : t("asks.links", { n }));

/**
 * A notice's attachments as one line of its row: the first file's name (else the first link's) and short tokens after
 * it, never a sentence, joined with commas as the Inbox's meta is (`meta`). One file: its card word (`Rev 6,
 * delivered`). More: `+N more`. Files and links both: the links counted after the files (`2 links`). Links alone:
 * `+N more` past the first, else the first link's host when its title names it. Nothing attached: null. Files not
 * read yet (`undefined`): null too, so a row of links and files never shows its first link before its first file.
 */
export function noticeAttachLine(i: { files: readonly { name: string }[] | undefined; links: readonly Row[]; cardWord?: string }): { icon: "i-doc" | "i-link"; name: string; tokens: string[]; meta: string } | null {
  if (i.files === undefined) return null;
  const files = i.files.length;
  const links = i.links.length;
  if (files > 0) {
    const tokens = [files === 1 ? (i.cardWord ?? "") : t("asks.nMore", { n: files - 1 })];
    if (links > 0) tokens.push(linksSaid(links));
    const kept = tokens.filter(Boolean);
    return { icon: "i-doc", name: i.files[0]!.name.trim() || t("asks.w.untitled"), tokens: kept, meta: kept.join(t("asks.listComma")) };
  }
  const first = i.links[0];
  if (!first) return null;
  const name = linkName(first);
  const host = hostOf(safeWeb(first.url) ?? "");
  const tokens = links > 1 ? [t("asks.nMore", { n: links - 1 })] : host && host !== name ? [host] : [];
  return { icon: "i-link", name, tokens, meta: tokens.join(t("asks.listComma")) };
}
