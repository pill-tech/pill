// Where the keyboard stands after a climb (`breadcrumbs.ts` `climb`): on the title of the screen gone up to, unless that
// screen puts it somewhere of its own first (a list on the row that was left, Settings on what opened the page). The crumb
// pressed is gone with its header, or names another screen now, so it never keeps it.

const TITLES = ":is(#wk-dt, #wk-ovt, h1)";

/** The title of the screen the main pane shows, drawn: its own heading, a wiki doc's over the wiki's name. */
function titleShown(): HTMLElement | null {
  const all = [...document.querySelectorAll<HTMLElement>(`.app.r27 > :is(.main, .th):not([data-parked]) ${TITLES}`)].filter((e) => !e.closest("[inert]") && e.getClientRects().length > 0);
  return all.find((e) => e.matches("#wk-dt, #wk-ovt")) ?? all[0] ?? null;
}

let gen = 0;

/** Once `landed()` says the screen is up: its title takes the keyboard, looked for a second at most. The newest climb alone. */
export function focusLanded(landed: () => boolean): void {
  if (typeof document === "undefined" || typeof requestAnimationFrame === "undefined") return;
  const mine = ++gen;
  const until = performance.now() + 1000;
  const look = (): void => {
    if (mine !== gen) return;
    const again = () => void (performance.now() < until && requestAnimationFrame(look));
    if (!landed()) return again();
    const at = document.activeElement;
    // The screen's own choice, or the member's, stands.
    if (at && at !== document.body && at.isConnected && !at.closest(".u-cr")) return;
    const title = titleShown();
    if (!title) return again();
    if (!title.hasAttribute("tabindex")) title.setAttribute("tabindex", "-1");
    title.focus({ preventScroll: true });
  };
  // Three frames on: a list that gives a row the keyboard does so within two.
  requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(look)));
}
