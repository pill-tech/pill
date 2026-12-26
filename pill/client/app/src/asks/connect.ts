// A sign-in ask's part (`PartSpec::Connect`, IH-2): the pure rules `ConnectPart.tsx` draws from, wherever it is drawn
// (an ask's page in Inbox, its card in a thread). It names an integration's profile (`integration_id` +
// `integration_profile`, raised by the owner's assistant when a health check finds it signed out), or, from before the
// integrations, a connection (`connection`) or an account in words (`account`). Never both. The record answers it by
// itself once a check passes (`through: "integration_health"`); the member answers Not now, or in words. Pure, so the
// tests read it with no page (test/integration-health-ui.test.mjs).

import type { Row } from "@pill/sync";

const s = (v: unknown): string => (typeof v === "string" ? v.trim() : "");
const rec = (v: unknown): Row => (v && typeof v === "object" && !Array.isArray(v) ? (v as Row) : {});

/** What a sign-in part names: a profile of an integration, a connection, or an account in words alone. */
export type ConnectTarget =
  | { kind: "profile"; integration: string; profile: string }
  | { kind: "connection"; connection: string; account: string }
  | { kind: "account"; account: string };

/** The part's target, read defensively: a profile only when both its integration and its profile are named. */
export function connectTargetOf(spec: unknown): ConnectTarget {
  const x = rec(spec);
  const integration = s(x.integration_id);
  const profile = s(x.integration_profile);
  if (integration && profile) return { kind: "profile", integration, profile };
  const connection = s(x.connection);
  if (connection) return { kind: "connection", connection, account: s(x.account) };
  return { kind: "account", account: s(x.account) };
}

/** Whether a part is a sign-in part, of either kind. */
export const isConnectPart = (p: Row | null | undefined): boolean => s(rec(p?.spec).kind) === "connect";

/** Answered in words: read as any answer in words is (the words as the decision), not as a sign-in's state. */
export const answeredInWords = (p: Row | null | undefined): boolean => s(rec(rec(p?.answer).value).kind) === "text";

/** Whether `ConnectPart` draws it: a sign-in part, open or answered by a sign-in or Not now. */
export const drawsAsConnect = (p: Row | null | undefined): boolean => isConnectPart(p) && !answeredInWords(p);

/** The heading of a sign-in part where the asker gave no question of its own. */
export const CONNECT_PART_HEADING = "Sign in again";

/** The answer the record gives by itself once a check of the profile or the connection passes. */
export const HEALTH_THROUGH = "integration_health";

/** The one action an open sign-in part offers, by what it names and the state its profile is in now. */
export type ConnectAction = "Sign in again" | "Allow again" | "Pair again" | "Open integration" | "Test connection" | "Open connection" | "";

/**
 * The one action that fixes it, in Settings' own words for how it signs in:
 * - a connection opens its own page; an account named in words alone has none here;
 * - a profile already signed in (`ok`) is tested, which runs the passing check that answers the ask (M5);
 * - a machine's permission (`local_permission`, or `permission_revoked`) is allowed again; a browser paired again;
 * - a tool gone from its machine (`missing_binary`) opens the integration, where it is installed again: signing in again
 *   skips the install (P2-3);
 * - anything else signs in again, over the page.
 */
export function connectFix(t: ConnectTarget, state: string, auth = ""): ConnectAction {
  if (t.kind === "connection") return "Open connection";
  if (t.kind === "account") return "";
  if (state === "ok") return "Test connection";
  if (auth === "local_permission" || state === "permission_revoked") return "Allow again";
  if (state === "missing_binary") return "Open integration";
  if (auth === "extension_pair") return "Pair again";
  return "Sign in again";
}

/** Whether the action opens the sign-in sheet over the page (and so needs a host for it). */
export const opensSheet = (a: ConnectAction): boolean => a === "Sign in again" || a === "Allow again" || a === "Pair again";

/**
 * The part's heading, as its action names it: "Allow again", "Pair again", "Test connection"; "Set up again" where its
 * tool is installed again on the integration's page; "Sign in again" otherwise.
 */
export const connectHeading = (a: ConnectAction): string =>
  a === "Allow again" || a === "Pair again" || a === "Test connection" ? a : a === "Open integration" ? "Set up again" : CONNECT_PART_HEADING;

/**
 * An answered part's heading, by how what it names signs in alone: nothing keeps the state it was asked in, and the
 * state now (signed in since, its tool gone since) would name an action it was never asked for.
 */
export const answeredHeading = (t: ConnectTarget, auth = ""): string => connectHeading(connectFix(t, "", auth));

/**
 * An answered sign-in part, as two tokens: what happened, and whether a passing check said so (the record answered it
 * by itself). Never a sentence.
 */
export function connectAnswer(answer: unknown): { word: string; verified: boolean; no: boolean } {
  const a = rec(answer);
  const v = rec(a.value);
  const kind = s(v.kind);
  const verified = s(a.through) === HEALTH_THROUGH;
  if (verified) return { word: "Signed in", verified, no: false };
  if (kind === "no") return { word: "Not now", verified, no: true };
  if (kind === "given" || kind === "yes") return { word: "Signed in", verified, no: false };
  if (kind === "text")
    return {
      word:
        s(v.text)
          .split("\n")
          .map((l) => l.trim())
          .find(Boolean) ?? "Answered",
      verified,
      no: false,
    };
  return { word: "Answered", verified, no: false };
}

/** What an answered sign-in part reads as on a line ("Signed in, verified"; "Not now"; the words' first line). */
export function connectAnswerLine(answer: unknown): string {
  const a = connectAnswer(answer);
  return a.verified ? `${a.word}, verified` : a.word;
}

/** The scope a part says it touches, where it says one: names alone (Personal, Home, open projects), never ids. */
export function affectedOf(spec: unknown): string[] {
  const x = rec(spec);
  const raw = x.affected_scope ?? x.scope;
  const list = Array.isArray(raw) ? raw : typeof raw === "string" ? raw.split(",") : [];
  return list.map((n) => s(n)).filter((n) => n && !/^(prj|thr|ipr|con|int)_[0-9A-Z]{8,}/.test(n));
}
