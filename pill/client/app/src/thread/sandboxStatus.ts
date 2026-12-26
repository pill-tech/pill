// What a turn waiting on its cloud sandbox says (`Thread.sandbox_status`, told by `hub.sandbox_status`): the thread's
// live end, the Desk's line and the sidebar's mark all read it here. Pure.

/** The words for each way a sandbox is made ready; one this app does not know says nothing. */
export const SANDBOX_WORDS: Record<string, string> = { starting: "Starting cloud sandbox", waking: "Waking cloud sandbox", updating: "Updating cloud sandbox" };

/** `raw` (the row's `sandbox_status`) in words; "" when no sandbox is waited on. */
export function sandboxStatusTitle(raw: unknown): string {
  return typeof raw === "string" && Object.hasOwn(SANDBOX_WORDS, raw) ? SANDBOX_WORDS[raw]! : "";
}

/**
 * Those words where there is room for more (the thread's live end, a sidebar row's tooltip): an update can hold a turn
 * for minutes, so it says so. The Desk's one line keeps `sandboxStatusTitle`.
 */
export function sandboxStatusLine(raw: unknown): string {
  const title = sandboxStatusTitle(raw);
  return raw === "updating" ? `${title}. This may take a few minutes.` : title;
}

/** The icon beside those words. */
export function sandboxStatusIcon(raw: unknown): "i-dl" | "i-cloud" {
  return raw === "updating" ? "i-dl" : "i-cloud";
}
