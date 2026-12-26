// The curated icons a Page draws with `<pill-icon name="...">`: Pill's own icon system, one line and one solid pill, in
// the text colour.
// No other icon, no emoji, no external picture. The same names are the only icons a Page's sidebar row may take.

// ---- Written by assets/brand/icon-system/tools/build.mjs --sprite, from its `views` map. Never edited here.
/** The sprite's symbol for each name: what the app itself draws (`ViewIcon`). */
export const ICON_SYMBOLS: Readonly<Record<string, string>> = {
  "layout-dashboard": "i-overview",
  "bar-chart": "i-chart",
  table: "i-tbl",
  kanban: "i-kanban",
  inbox: "h-inbox",
  bug: "i-bug",
  "git-pull-request": "i-pr",
  wallet: "i-wallet",
  calendar: "i-cal",
  "check-square": "i-allow",
  terminal: "i-term",
  activity: "i-pulse",
  database: "i-database",
  layers: "i-layers",
  sliders: "i-gear",
  compass: "i-compass",
  "file-text": "i-doc",
  clock: "i-clock",
  tag: "i-tag",
  bookmark: "i-bookmark",
  search: "i-search",
  folder: "i-folder",
  globe: "i-globe",
  users: "i-users",
  "book-open": "i-book",
  shield: "i-shield",
  message: "i-bubble",
};

/** Each icon's body, its symbol's at rest: a View's frame has no sprite to read (the element supplies the <svg>). */
export const ICONS: Record<string, string> = {
  "layout-dashboard": '<rect x="4" y="4" width="16" height="16" rx="4.5"/><rect fill="currentColor" stroke="none" x="7" y="7.5" width="8" height="4" rx="2"/><path d="M8 15.5h8"/>',
  "bar-chart": '<path d="M5 20v-6M19 20v-9"/><rect fill="currentColor" stroke="none" x="10" y="4" width="4" height="17" rx="2"/>',
  table: '<rect x="3" y="4" width="18" height="16" rx="4"/><path d="M3 9.5h18M9.5 9.5V20"/><rect fill="currentColor" stroke="none" x="12" y="12.75" width="6.5" height="4" rx="2"/>',
  kanban: '<rect x="3" y="4" width="18" height="16" rx="4"/><path d="M7 8.5v6M17 8.5v3"/><rect fill="currentColor" stroke="none" x="10" y="7.5" width="4" height="9" rx="2"/>',
  inbox: '<g fill="currentColor" stroke="none"><path d="M3 12A3 3 0 0 1 9 12V24H12.3A4.5 4.5 0 0 1 16.3 26.5L16.9 27.7A4.2 4.2 0 0 0 20.65 30H27.35A4.2 4.2 0 0 0 31.1 27.7L31.7 26.5A4.5 4.5 0 0 1 35.7 24H39V12A3 3 0 0 1 45 12V33A12 12 0 0 1 33 45H15A12 12 0 0 1 3 33Z"/></g><rect fill="currentColor" stroke="none" x="12" y="6" width="24" height="12" rx="6"/>',
  bug: '<path d="M8.5 6a3.5 3.5 0 0 1 7 0M9.5 11 5.5 7M14.5 11l4-4M9 14.5H3.5M20.5 14.5H15M9.5 18l-3.5 3.5M14.5 18l3.5 3.5"/><rect fill="currentColor" stroke="none" x="8.5" y="8.5" width="7" height="13" rx="3.5"/>',
  "git-pull-request": '<circle cx="6" cy="5.75" r="2.75"/><path d="M6 8.5v12.5M11.5 5.75H15a3 3 0 0 1 3 3V14M14.25 3 11.5 5.75l2.75 2.75"/><rect fill="currentColor" stroke="none" x="16" y="13" width="4" height="8" rx="2"/>',
  wallet: '<path d="M17.5 8V6.5a3 3 0 0 0-3-3H6a3 3 0 0 0-3 3V11"/><rect x="3" y="8" width="18" height="12.5" rx="3.5"/><rect fill="currentColor" stroke="none" x="14" y="12.25" width="8" height="4" rx="2"/>',
  calendar: '<rect x="4" y="5" width="16" height="15.5" rx="4"/><path d="M4 10h16M8.5 2.75v4M15.5 2.75v4"/><rect fill="currentColor" stroke="none" x="9.5" y="13" width="8" height="4" rx="2"/>',
  "check-square": '<rect x="4" y="4" width="16" height="16" rx="4.5"/><path d="m8 11.35 2.75 2.75"/><path fill="currentColor" stroke="none" d="M12.16 15.51a2 2 0 0 1-2.83-2.83l4.25 -4.25a2 2 0 0 1 2.83 2.83Z"/>',
  terminal: '<rect x="3" y="4" width="18" height="16" rx="4"/><path d="m7.5 9 3 3-3 3"/><rect fill="currentColor" stroke="none" x="13.5" y="8" width="4" height="8" rx="2"/>',
  activity: '<path d="M2.5 12L4.86 12A1 1 0 0 0 5.77 11.42L8.3 6A0.6 0.6 0 0 1 9.43 6.1L12.52 17.68A0.6 0.6 0 0 0 13.66 17.74L15.8 12"/><rect fill="currentColor" stroke="none" x="14" y="10" width="8" height="4" rx="2"/>',
  database: '<path d="M5 11.5V17c0 1.93 3.13 3.5 7 3.5s7-1.57 7-3.5v-5.5"/><path d="M5 11.5c0 1.93 3.13 3.5 7 3.5s7-1.57 7-3.5"/><rect fill="currentColor" stroke="none" x="4" y="2.5" width="16" height="6" rx="3"/>',
  layers: '<path d="M9 3h6M6.5 6.75h11"/><rect x="4" y="10.5" width="16" height="10" rx="3"/><rect fill="currentColor" stroke="none" x="8" y="13.5" width="8" height="4" rx="2"/>',
  sliders: '<path d="M3 7h7.5M19.5 7H21M3 17h2.5M10.5 17H21"/><circle cx="8" cy="17" r="2.5"/><rect fill="currentColor" stroke="none" x="13" y="3" width="4" height="8" rx="2"/>',
  compass: '<circle cx="12" cy="12" r="8.5"/><path fill="currentColor" stroke="none" d="M10.71 16.11A2 2 0 0 1 7.89 13.29L13.29 7.89A2 2 0 0 1 16.11 10.71Z"/>',
  "file-text": '<path d="M8 3.5h4.76a3 3 0 0 1 2.12.88l3.24 3.24A3 3 0 0 1 19 9.74V17.5a3 3 0 0 1-3 3H8a3 3 0 0 1-3-3v-11a3 3 0 0 1 3-3Z"/><rect fill="currentColor" stroke="none" x="8" y="9.5" width="8" height="4" rx="2"/><path d="M9 16.5h3.5"/>',
  clock: '<circle cx="12" cy="12" r="8.5"/><rect fill="currentColor" stroke="none" x="10" y="6" width="4" height="8" rx="2"/><path d="M13 13h3"/>',
  tag: '<path d="M3.5 12.2V6.5a3 3 0 0 1 3-3h5.7a3 3 0 0 1 2.12.88l5.8 5.8a3 3 0 0 1 0 4.24l-5.7 5.7a3 3 0 0 1-4.24 0l-5.8-5.8a3 3 0 0 1-.88-2.12Z"/><path fill="currentColor" stroke="none" d="M7.59 10.41A2 2 0 0 1 10.41 7.59L13.61 10.79A2 2 0 0 1 10.79 13.61Z"/>',
  bookmark: '<path d="M6 6.5A3.5 3.5 0 0 1 9.5 3h5A3.5 3.5 0 0 1 18 6.5v13.2a1 1 0 0 1-1.6.8L12 17.2l-4.4 3.3a1 1 0 0 1-1.6-.8Z"/><rect fill="currentColor" stroke="none" x="10" y="6" width="4" height="8" rx="2"/>',
  search: '<circle cx="9.5" cy="9.5" r="6.5"/><path fill="currentColor" stroke="none" d="M15.89 18.71a2 2 0 0 1 2.82-2.82l2.2 2.2a2 2 0 0 1-2.82 2.82Z"/>',
  folder: '<path d="M3 7.5a3 3 0 0 1 3-3h2.9a3 3 0 0 1 2.12.88L12.14 6.5H18a3 3 0 0 1 3 3v7a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3Z"/><rect fill="currentColor" stroke="none" x="10" y="12.5" width="8" height="4" rx="2"/>',
  globe: '<circle cx="12" cy="12" r="8.5"/><path d="M12 3.5c-2.5 2.3-3.75 5.2-3.75 8.5s1.25 6.2 3.75 8.5c2.5-2.3 3.75-5.2 3.75-8.5S14.5 5.8 12 3.5Z"/><rect fill="currentColor" stroke="none" x="3.5" y="10" width="17" height="4" rx="2"/>',
  users: '<circle cx="9" cy="8" r="4"/><path d="M16 4.4a4 4 0 0 1 0 7.2M18 16.5h1.25a1.75 1.75 0 0 1 0 3.5H18"/><rect fill="currentColor" stroke="none" x="3" y="15.5" width="12" height="5.5" rx="2.75"/>',
  "book-open": '<path d="M19 15.5v-11A1.5 1.5 0 0 0 17.5 3H8a3 3 0 0 0-3 3v12a2.5 2.5 0 0 1 2.5-2.5Z"/><path d="M5 18a2.5 2.5 0 0 0 2.5 2.5H19"/><rect fill="currentColor" stroke="none" x="8" y="7" width="8" height="4" rx="2"/>',
  shield: '<path d="M10.95 3.2a3 3 0 0 1 2.1 0l5 1.85A3 3 0 0 1 20 7.86V12c0 4.2-2.8 7.3-6.9 9a2.9 2.9 0 0 1-2.2 0C6.8 19.3 4 16.2 4 12V7.86a3 3 0 0 1 1.95-2.81Z"/><rect fill="currentColor" stroke="none" x="10" y="7.5" width="4" height="8" rx="2"/>',
  message: '<path d="M9 4h6a6 6 0 0 1 6 6v1a6 6 0 0 1-6 6H9.5L5.7 20.1A.7.7 0 0 1 4.5 19.6V15a6 6 0 0 1-1.5-4v-1A6 6 0 0 1 9 4Z"/><rect fill="currentColor" stroke="none" x="8" y="8.5" width="8" height="4" rx="2"/>',
};

/** The grid of an icon that is not on 24: Pill's own marks are drawn on 48. */
export const ICON_BOXES: Record<string, string> = {
  inbox: "0 0 48 48",
};
// ---- End of what build.mjs writes.

export const ICON_NAMES: readonly string[] = Object.freeze(Object.keys(ICONS));

/**
 * Defines `<pill-icon>` in the frame it runs in. Runs inside the Page's frame (serialized into the bootstrap), so it
 * names nothing outside itself. An unknown name draws nothing and says so once on the console.
 */
export function defineIcons(icons: Record<string, string>, win: typeof globalThis = globalThis, boxes: Record<string, string> = {}): void {
  const ce = (win as unknown as { customElements?: CustomElementRegistry }).customElements;
  const Base = (win as unknown as { HTMLElement?: typeof HTMLElement }).HTMLElement;
  if (!ce || !Base || ce.get("pill-icon")) return;
  const warned = new Set<string>();
  const NS = "http://www.w3.org/2000/svg";
  const draw = (el: HTMLElement) => {
    const name = el.getAttribute("name") || "";
    const body = Object.prototype.hasOwnProperty.call(icons, name) ? icons[name] : undefined;
    el.setAttribute("aria-hidden", el.hasAttribute("label") ? "false" : "true");
    if (el.hasAttribute("label")) {
      el.setAttribute("role", "img");
      el.setAttribute("aria-label", el.getAttribute("label") || "");
    }
    if (body === undefined) {
      el.textContent = "";
      if (!warned.has(name)) {
        warned.add(name);
        console.warn(`pill-icon: no icon named "${name}". Icons: ${Object.keys(icons).join(", ")}`);
      }
      return;
    }
    // The bodies are the kit's own constants, never the Page's words.
    el.innerHTML = `<svg xmlns="${NS}" viewBox="${boxes[name] || "0 0 24 24"}" focusable="false">${body}</svg>`;
  };
  class PillIcon extends Base {
    static get observedAttributes() {
      return ["name", "label"];
    }
    connectedCallback() {
      draw(this);
    }
    attributeChangedCallback() {
      if (this.isConnected) draw(this);
    }
  }
  ce.define("pill-icon", PillIcon);
}
