// Fleet updates in words a person reads: why a node's update did not go, by
// its code (`pill_proto::fleet::FailureCode`), never in the node's own words
// (a URL, an OS error, an order's id stay in the hub's log); a version as
// released, without its build's commit; and a refusal only when it reads as
// a sentence. Pure, so the units test it without a page.

export type FailureCode =
  | "no_artifact"
  | "fetch_failed"
  | "no_space"
  | "verify_failed"
  | "incompatible"
  | "busy"
  | "swap_failed"
  | "start_failed"
  | "timed_out"
  | "no_ack"
  | "stalled"
  | "unsupported"
  | "release_unavailable"
  | "desktop_managed"
  | "no_watchdog"
  | "too_many_failed"
  | "different_channel"
  | "sandbox"
  | "other";

/** Each code in words. `other` says nothing more than the state beside it does. */
export const FAILURE: Readonly<Record<FailureCode, string>> = {
  no_artifact: "No build for this system",
  fetch_failed: "Download failed",
  no_space: "Not enough free disk space",
  verify_failed: "Failed verification",
  incompatible: "Not compatible with this machine",
  busy: "Another update was under way",
  swap_failed: "Couldn't install",
  start_failed: "New version didn't start",
  timed_out: "Timed out",
  no_ack: "Machine didn't respond",
  stalled: "Update stalled",
  unsupported: "Can't update itself",
  release_unavailable: "Release not available",
  desktop_managed: "Updates with the desktop app",
  no_watchdog: "Updates by hand",
  too_many_failed: "Too many machines failed",
  different_channel: "On another release track",
  sandbox: "New sandboxes start updated",
  other: "",
};

/** A code's words; one this app does not know reads as `other`. */
export function failure(code: unknown): string {
  return typeof code === "string" && Object.hasOwn(FAILURE, code) ? FAILURE[code as FailureCode] : FAILURE.other;
}

/** A version as released: no quotes, no `v`, no build metadata (`+…`), no `git describe` tail (`-3-g1a2b3c4`, `-dirty`). */
export function plainVersion(v: unknown): string {
  let s = typeof v === "string" ? v.trim() : "";
  s = s.replace(/^["'`]+|["'`]+$/g, "").replace(/^v(?=\d)/, "");
  s = s.replace(/\+.*$/, "");
  s = s.replace(/-dirty$/, "");
  s = s.replace(/(?:-\d+)?-g[0-9a-f]{6,40}$/i, "");
  return s;
}

/**
 * A refusal in a sentence, else `fallback`. A reason that names a command, a field, an id, an address or a
 * quoted value is the hub's grammar, not words for a person.
 */
export function refusal(reason: unknown, fallback: string): string {
  const r = typeof reason === "string" ? reason.trim() : "";
  if (!r || r.length > 140) return fallback;
  if (/[`"{}[\]<>\\/|=]|_|:\/\/|\b[a-z]{3}-[0-9a-z]{6,}|\b(error|errno|exit|panic|os)\b|\.[a-z]/i.test(r)) return fallback;
  return r.charAt(0).toUpperCase() + r.slice(1);
}
