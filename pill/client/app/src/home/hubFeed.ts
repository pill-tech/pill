// What this screen takes from an address that says it is a hub (`pair.ts` `ask`). Pure, so it is tested without a page.

/**
 * The hub's feed as `/pill.json` at `base` names it (`url`: `/`, or an address whole), or null when it is no address
 * this screen may take from it: the same host and port that answered, and never in the clear when it was asked over TLS.
 * Whoever answered would otherwise choose where this device sends its token.
 */
export function hubFeedAt(said: string, base: URL): string | null {
  let url: URL;
  try {
    url = new URL(said, base);
  } catch {
    return null;
  }
  const secure = base.protocol === "https:" || base.protocol === "wss:";
  if (url.protocol === "https:") url.protocol = "wss:";
  else if (url.protocol === "http:") url.protocol = "ws:";
  if (url.protocol !== "wss:" && (secure || url.protocol !== "ws:")) return null;
  if (url.username || url.password) return null;
  // Compared as one scheme, so a port written out and the scheme's own read alike.
  const at = new URL(base.href);
  at.protocol = secure ? "wss:" : "ws:";
  return url.host === at.host ? url.href : null;
}
