// A hosted MCP server's sign-in that could not start (`integration.remote_mcp_oauth_start`), or could not finish once
// the vendor sent the member back (`_poll`, `_finish`), as the member reads it. The hub words its refusal for its logs,
// with the vendor's addresses in it ("…/.well-known/oauth-protected-resource answered 503"), so `plainWords` alone would
// always fall back to a sentence that says nothing of why. The causes a member can act on are said plainly here; any
// other plain sentence of the hub's is said as it is; else a fallback.

import { plainWords } from "../../shell/refusals";
import { failureCopy } from "./failureCopy";
import { checkFailedAfterSignIn } from "./setupEnd";
import type { RawWay } from "./types";

/** Who the sign-in is with, and whether its way has a client ID field to type an OAuth app of the member's own into. */
export interface StartFor {
  who: string;
  /** The way asks for a client ID (`remote_mcp_oauth.client_id`): only then is "enter its client ID here" said. */
  ownClient: boolean;
  /** What the sheet calls the company's subdomain it asks for ("company subdomain"), where the server's address has one. */
  subdomain?: string;
}

/** Where the member may bring an OAuth app of their own, the next step; else nothing to add. */
const ownApp = (f: StartFor) => (f.ownClient ? ` Make an OAuth app in ${f.who}'s developer settings and enter its client ID here.` : "");

type Said<F> = ReadonlyArray<readonly [RegExp, (f: F, m: RegExpExecArray) => string]>;
type Who = Pick<StartFor, "who">;
/** Who a sign-in is with once the vendor sent the member back, and whether the app it signed in with is the member's. */
type FinishFor = Who & { membersApp: boolean };

/**
 * Whether a hosted server's way signs in with an OAuth app of the member's own: its client ID is a setup field, whole
 * (`{client_id}`: Zoom, Slack). Not where the manifest fixes one (ShipHero's), or the hub gets its own (Linear).
 */
export const membersApp = (way: RawWay | undefined): boolean => /^\{[^{}]+\}$/.test(way?.remote_mcp_oauth?.client_id ?? "");

/** What the first cause that `raw` names, and that has something to say of it here, says; else "". */
function causeOf<F>(causes: Said<F>, raw: string, f: F): string {
  for (const [re, said] of causes) {
    const m = re.exec(raw);
    const words = m ? said(f, m) : "";
    if (words) return words;
  }
  return "";
}

/** The vendor's server down, or at a private address, at any step, by what the hub's sentence carries. */
const SERVER_CAUSES: Said<Who> = [
  // The vendor's servers are down or overloaded (Run Cloud's "temporarily offline", 503 with Retry-After): for now. A
  // program's sign-in server says what it was asked too ("answered the code with 503", `oauth_pkce.rs` `read_granted`).
  [/answered (?:the .+ with )?5\d\d\b|temporarily offline|service unavailable/i, (f) => `${f.who}'s server is not answering right now. Try again later.`],
  // The vendor's server is named at an address inside a private network: Pill only calls a public one.
  [/resolves to a private/i, (f) => `${f.who}'s server address leads into a private network. Pill only signs in to public servers.`],
];

/** Pill's hub could not reach the vendor at all: no name found, no connection, no secure one, no answer in time. */
const UNREACHED = /does not resolve|did not resolve within|could not be reached|\bTLS to \S+ (?:failed|did not finish)|did not answer within|did not finish its answer|broke off its answer/i;

/** The vendor's side of a refused start, in the order they are checked. */
const START_CAUSES: Said<StartFor> = [
  // A company's own address (`{subdomain}.bamboohr.com`) that names another host for its sign-in: never followed.
  [/on another host than its own/i, (f) => `${f.who} pointed the sign-in at a different address, so Pill stopped.${f.subdomain ? ` Check the ${f.subdomain}, then try again.` : ""}`],
  ...SERVER_CAUSES,
  [UNREACHED, (f) => `Your hub could not reach ${f.who}'s server. Check the hub's internet connection and the server address, then try again.`],
  // The vendor refused to register Pill's app for its return address: both the hub's own and the pasted-back one, or
  // the pasted-back one alone. The hub says "refused the registration" of a 4xx alone (a 5xx is "answered 5xx", above),
  // whatever the endpoint's path. For good, not for now.
  [/refused the registration/i, (f) => `${f.who} refused to register Pill for sign-in.${ownApp(f)}`],
  [
    /offers neither client id metadata documents nor dynamic client registration|offers no dynamic client registration/i,
    (f) => (f.ownClient ? `${f.who} needs an OAuth app of your own.${ownApp(f)}` : `${f.who} doesn't let Pill register for sign-in.`),
  ],
  [/no protected resource metadata was found|names no authorization server|no authorization server metadata was found/i, (f) => `${f.who}'s server did not say how to sign in. Check the server address, then try again.`],
  // A name no company has: the vendor sends it on to its own site. The server's own address alone, asked first, says so
  // (a redirect further on is in "no protected resource metadata was found", above); any other server's is left as it was.
  [/answered with a redirect/i, (f) => (f.subdomain ? `${f.who} has no company at that address. Check the ${f.subdomain}.` : "")],
  [/does not offer PKCE|does not offer the authorization code flow/i, (f) => `${f.who}'s sign-in does not support the secure flow Pill uses.`],
  [/sign-ins are waiting already/i, () => "Too many sign-ins are waiting. Finish or stop one, then try again."],
];

/**
 * Why a hosted MCP server's sign-in could not start, in words: the cause the hub's refusal names (`who`'s server down,
 * not reached or private, refusing Pill's app, needing the member's own app where the way takes one, saying nothing of
 * its sign-in), else the hub's own sentence where it is plain, else `fallback`. Never the raw text: no address, code
 * or id.
 */
export function remoteStartWords(reason: unknown, f: StartFor, fallback: string): string {
  const raw = typeof reason === "string" ? reason : reason instanceof Error ? reason.message : "";
  return causeOf(START_CAUSES, raw, f) || plainWords(raw, fallback) || fallback;
}

/** The member said no on the vendor's page: the vendor sent them back with that, and no code. */
export const NOT_APPROVED = "The sign-in was not approved.";
const TURNED_DOWN = /server refused the sign-in: (?:access_denied|user_denied|\w*cancel)|you did not approve the sign-in/i;

/** A sign-in that failed after the vendor's page, where nothing plainer is known. */
export const couldNotFinish = (who: string): string => `${who}'s sign-in could not finish. Try again.`;

/** What stopped a sign-in once the vendor sent the member back, in the order they are checked. */
const FINISH_CAUSES: Said<FinishFor> = [
  [TURNED_DOWN, () => NOT_APPROVED],
  // The server's answer to its check (its list of tools) is past what the hub reads (`remote_mcp.rs`
  // `failure::TOO_LONG`; "or it was longer than" from an older hub). A token endpoint's is no sign-in yet.
  [/did not take the new sign-in: .*(?:answered with more than|or it was longer than)/i, (f) => `Signed in, but ${f.who} sent more than Pill can read.`],
  // Pill's own broker, never the vendor's server (`oauth_broker.rs` `granted`).
  [/the sign-in broker could not be reached/i, () => "Your hub could not reach Pill's sign-in service. Try again later."],
  ...SERVER_CAUSES,
  // The address was good enough to approve at, so it is not the member's to check now.
  [UNREACHED, (f) => `Your hub could not reach ${f.who}'s server. Check the hub's internet connection, then try again.`],
  // The new sign-in was had, and the vendor's server then refused it or did not list its tools.
  [/did not take the new sign-in/i, (f) => checkFailedAfterSignIn(f.who)],
  // Zoho's account is kept in another region than the way's Data center (`oauth_pkce.rs` `wrong_region`).
  [/data center \(([a-z0-9.-]+)\), not the one this profile names/i, (_, m) => `Your account is in another data center. Set Data center to ${m[1]}, then try again.`],
  // A hosted server's Read-only held by scopes: more was granted, or nothing said of it (`remote_mcp_oauth.rs`
  // `held_to_level`). What mends it turns on whose app it is. The member's own gives what it holds, or was ever granted
  // (Zoom's scopes, Slack's, Xero's): the same app may be refused every time, so another one is used. Pill's adds what it
  // was given there before, so that goes first; "If asked", since some vendors' page has the member choose (ShipHero,
  // Dovetail) and most do not. Never "pick another level": some offer Read-only alone, and a profile signed in again
  // keeps its own.
  [
    /the server granted more than reading, or did not say what it granted/i,
    (f) =>
      `${f.who} did not confirm Read-only access, so Pill did not keep the sign-in. ` +
      (f.membersApp ? "Use an app that has never had write access, then try again." : `Remove Pill's access in ${f.who}, then try again. If asked, choose read-only.`),
  ],
  // A program's, at any level: its server named no access (`oauth_pkce.rs` `Breach::Unclear`).
  [/the sign-in server did not say what it granted/i, (f) => `${f.who} did not say what access it gave, so Pill did not keep the sign-in. Try again.`],
  // Any other word on the servers' talk, or on the address the vendor sent back: the hub's own stay under Details. Not
  // where it says what the member must do first (approve offline access, remove the app at the provider: `keep` in
  // `oauth_pkce.rs`), which trying again alone would not mend: that is said as it is.
  [/^(?!the sign-in server (?:gave no refresh token|granted more than))(?:the sign-in server|the authorization server|that address)\b/i, (f) => couldNotFinish(f.who)],
];

/**
 * An address, a part of its query (`code=…`), or an id: a sign-in's own (`rmo_…`, `opk_…`, `oac_…`), or any run as long as
 * one with an underscore and a digit in it. Never in a line said. A machine's name (`Build_01`) is none of them; a code's
 * (`invalid_grant`) is `plainWords`' to refuse.
 */
const RAW = /:\/\/|\w=\S|\b(?:rmo|opk|oac)_[\w-]|\b(?=[\w-]{20})(?=[\w-]*\d)[\w-]*_/i;

/**
 * Why a sign-in the hub runs (a hosted MCP server's, or a program's own) could not finish, in words: `NOT_APPROVED`
 * only where the member turned it down at the vendor; else what stopped it after (`who`'s server down or not reached,
 * its answer too long, its check not passed, more access than asked for, another data center), the hub's own sentence
 * where it is plain, or that it could not finish. Never the raw text, and never that the member did not approve what
 * they did. `own`: it signed in with an OAuth app of the member's own (`membersApp`).
 */
export function remoteFinishWords(reason: string, who: string, own = false): string {
  const cause = causeOf(FINISH_CAUSES, reason, { who, membersApp: own });
  if (cause) return cause;
  const said = failureCopy(reason, couldNotFinish(who), "hub").summary;
  return RAW.test(said) ? couldNotFinish(who) : said;
}

/**
 * The hub's word on a pasted address that is not this sign-in's return, the sign-in still waiting so it can be put right
 * in the field (`remote_mcp_oauth.rs` `pasted_return`, `oauth_pkce.rs` `checked_return`): fixed sentences with nothing
 * of the address in them, said as they are. Any other word on an address comes once the sign-in has ended.
 */
const PASTE_MISSED = /^that (?:address (?:carries no sign-in code|is from another sign-in:|is too long)|is not the address this sign-in)/i;

/**
 * Why a pasted address did not finish the sign-in, for the line under its field: what is wrong with the address, where
 * that is it; else as `remoteFinishWords` says it. A refusal that ended the sign-in is the sheet's own failure, not this
 * field's (`waitRemoteMcpOauth`'s `finish` waits for the poll that says so): only one the poll did not end comes here.
 */
export const pasteMissWords = (reason: string, who: string, own = false): string => (PASTE_MISSED.test(reason) ? plainWords(reason, couldNotFinish(who)) : remoteFinishWords(reason, who, own));
