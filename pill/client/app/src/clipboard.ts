// Copying to the clipboard wherever the app runs: a browser on https, the PWA, the phone's and the desktop's webviews,
// and a hub opened over plain http (a tailnet address), where the Clipboard API is not there at all.

/**
 * The old way, through a selection: an offscreen field, selected and copied. Runs at once, so it still counts as the
 * tap that asked for it where that matters (Safari). 16px keeps iOS from zooming to the field; `setSelectionRange`
 * is what selects it in iOS's webviews; focus goes back where it was, without a scroll.
 */
function bySelection(text: string): boolean {
  if (typeof document === "undefined" || !document.body) return false;
  const was = document.activeElement as HTMLElement | null;
  const el = document.createElement("textarea");
  el.value = text;
  el.setAttribute("readonly", "");
  el.setAttribute("aria-hidden", "true");
  el.tabIndex = -1;
  Object.assign(el.style, { position: "fixed", top: "0", left: "-9999px", opacity: "0", fontSize: "16px" });
  document.body.append(el);
  let ok = false;
  try {
    el.focus({ preventScroll: true });
    el.select();
    el.setSelectionRange(0, text.length);
    ok = document.execCommand("copy");
  } catch {
    ok = false;
  } finally {
    el.remove();
    if (was && was !== document.body && typeof was.focus === "function") {
      try {
        was.focus({ preventScroll: true });
      } catch {}
    }
  }
  return ok;
}

/** Puts `text` on the clipboard: true only when it is there. */
export async function copyText(text: string): Promise<boolean> {
  if (!text) return false;
  const clip = typeof navigator === "undefined" ? undefined : navigator.clipboard;
  if (!clip?.writeText) return bySelection(text);
  try {
    await clip.writeText(text);
    return true;
  } catch {
    // Refused (no permission, a page the browser won't let write): the old way. It runs after the promise settles,
    // past the tap that asked: Chromium and Firefox still allow it, WebKit may not; what it returns says which.
    return bySelection(text);
  }
}

export type EntityKind = "thread" | "task" | "outcome" | "ask" | "notice";

const NAMES: Record<EntityKind, string> = { thread: "Thread", task: "Task", outcome: "Outcome", ask: "Ask", notice: "Notice" };

/** What the toast says after a copy: never the ID itself. */
export function copiedWords(kind: EntityKind, ok: boolean): string {
  return ok ? `${NAMES[kind]} ID copied` : "Couldn't copy ID";
}

/** The one toast's listeners (`CopyToast`): told every copy's words. */
const heard = new Set<(words: string) => void>();
export function onCopied(listen: (words: string) => void): () => void {
  heard.add(listen);
  return () => void heard.delete(listen);
}

/** Copies a thread's, task's, outcome's, ask's or notice's ID, and says how that went. */
export async function copyEntityId(kind: EntityKind, id: string): Promise<boolean> {
  const ok = await copyText(id);
  const words = copiedWords(kind, ok);
  for (const listen of heard) listen(words);
  return ok;
}
