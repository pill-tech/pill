// The links of words a page on the web wrote, read with no page. Whoever wrote them may name anything: a path, `file:`
// or the app's own fragments (`#/files/…`, `#pill-file:…`), which elsewhere open what an agent or the hub meant by them.
// In a page's words each is only ever another page.

/** A page's address as links in it are read from it: `http:` or `https:`, with no name or password; "" for any other. */
export function webBase(url: string): string {
  try {
    const u = new URL(url.trim());
    if (!/^https?:$/.test(u.protocol) || !u.hostname) return "";
    u.username = "";
    u.password = "";
    return u.href;
  } catch {
    return "";
  }
}

/**
 * Where a link in a page's words leads: `http:`, `https:` and `mailto:` alone, a relative one and a `#` one from the page
 * (`base`), dropped (null) where that is not known. One with a name before its host reads as another's page
 * (`https://github.com@evil.example`): dropped too.
 */
export function webHref(url: string, base: string): string | null {
  const said = url.trim();
  if (!said) return null;
  try {
    const from = webBase(base);
    const u = from ? new URL(said, from) : new URL(said);
    if (u.protocol === "mailto:") return u.href;
    return /^https?:$/.test(u.protocol) && u.hostname && !u.username && !u.password ? u.href : null;
  } catch {
    return null;
  }
}
