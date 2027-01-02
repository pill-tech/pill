// What the app fetches before its first screen and in what pieces, and the order its stylesheets stand in however they
// arrive. Used by vite.config.ts alone; `tools/boot-graph.mjs` reads what a build came to, `test/boot-budget.test.mjs`
// holds it to its budget.

import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import type { Plugin } from "vite";

const SRC = fileURLToPath(new URL("./src/", import.meta.url));

// ------------------------------------------------------------ the scripts

/** Whether a module's id is one of the source files named (`thread/Thread.tsx`). */
const oneOf = (...files: string[]) => {
  const ids = new Set(files.map((f) => resolve(SRC, f)));
  return (id: string): boolean => ids.has(id);
};

/**
 * The scripts' pieces. Left to itself the bundler gives each module two screens share a file of its own, and the first
 * screen waited on some 140 of them. A group here is a file: each takes its modules and all they import that no group
 * above it has taken, so a file only ever imports the ones above it and none waits on another in a circle. What none
 * takes (a screen opened now and then) is split as before.
 *
 * `App.tsx` says when each is asked for: `vendor` and `boot` with the page, `thread` and `frame` one after the other once
 * its launch is over.
 */
const GROUPS = [
  // The packages the first screen uses, apart: they stay as they are from one release to the next.
  { name: "vendor", tags: ["$initial" as const], test: /[\\/]node_modules[\\/]/ },
  // All of the app the first screen reaches. Not main.tsx: the page's own script, which imports this.
  { name: "boot", tags: ["$initial" as const], test: (id: string) => id !== resolve(SRC, "main.tsx") && !/\.(?:css|html)(?:$|\?)/.test(id) },
  // The bundled integrations, as data: a third of the thread's pane, and the same until one is added.
  { name: "integrations", test: oneOf("settings/integrations/roster.gen.ts", "settings/integrations/icons.gen.ts") },
  // A project's own page: the first screen of a page opened at a project, so never in a file with screens it does not need.
  { name: "overview", test: oneOf("project/ProjectOverview.tsx") },
  // The thread pane, and what draws a file in it.
  { name: "thread", test: oneOf("shell/SplitWorkspace.tsx", "deliverables/boot.ts") },
  // Pill's AppImage followed: a few KB its own shell alone asks for as the app starts, never all of the frame for them.
  { name: "appimage", test: oneOf("shell/appImageShell.ts") },
  // The built-in integrations' names and lines in each: fetched as their catalog is first read in it. A name that starts as
  // the language's own does, so a failure of it is known for one too.
  { name: "i18n-zh-CN-integrations", test: oneOf("settings/integrations/said/zh-CN.ts") },
  { name: "i18n-zh-TW-integrations", test: oneOf("settings/integrations/said/zh-TW.ts") },
  // Each Chinese, whole, by a name `i18n/catalogs.ts` knows a failure of it by: fetched when it is first wanted.
  { name: "i18n-zh-CN", test: /[\\/]i18n[\\/]catalogs[\\/]zh-CN[\\/]/ },
  { name: "i18n-zh-TW", test: /[\\/]i18n[\\/]catalogs[\\/]zh-TW[\\/]/ },
  // What the frame mounts over any screen, and the screens a press on the sidebar opens, Settings among them.
  {
    name: "frame",
    test: oneOf(
      "asks/DismissAsk.tsx",
      "asks/NoticeView.tsx",
      "attach/EntityHover.tsx",
      "craft/LaunchLayer.tsx",
      "craft/ShipLayer.tsx",
      "deliverables/DeliverableOverlay.tsx",
      "deliverables/DeliverablePage.tsx",
      "deliverables/sharedSurface.tsx",
      "files/GoTo.tsx",
      "home/GettingStartedCard.tsx",
      "kit/ContextMenuHost.tsx",
      "onboarding/Onboarding.tsx",
      "project/NewProject.tsx",
      "review/Review.tsx",
      "roles/RolesScreen.tsx",
      "runs/Runs.tsx",
      "search/Search.tsx",
      "settings/Settings.tsx",
      "settings/VaultAdd.tsx",
      "shell/DesktopCountdown.tsx",
      "shell/MiniActivityPill.tsx",
      "shell/MobileOtaModal.tsx",
      "shell/MobilePushPrompt.tsx",
      "shell/MoreSheet.tsx",
      "shell/WhatsNew.tsx",
      "thread/slash/SnippetModal.tsx",
      "thread/slash/VaultPicker.tsx",
      "wiki/HiveReviewModal.tsx",
      "wiki/Wiki.tsx",
      "wiki/WikiMove.tsx",
    ),
  },
];

// ------------------------------------------------------------ the stylesheets

/** main.tsx's own sheets, in its order. */
const MAIN = [...readFileSync(resolve(SRC, "main.tsx"), "utf8").matchAll(/^import "\.\/([^"]+\.css)";/gm)].map((m) => m[1]!);
/** Those from one of them up to another (to the last, with none). */
const mainFrom = ([first, to]: readonly [string, string?]): string[] => {
  for (const s of [first, to]) if (s && !MAIN.includes(s)) throw new Error(`pill-cascade: main.tsx no longer imports ${s}, where its sheets part (CASCADE)`);
  return MAIN.slice(MAIN.indexOf(first), to ? MAIN.indexOf(to) : undefined);
};

/**
 * The order the sheets stand in. Two rules of the same weight are settled by which comes later, and the app is drawn, and
 * reviewed, with these in this order: so it is written down, and holds whichever of them is fetched first. A run is one
 * file, `s<rank>-<name>`: its sheets as listed. `BASE` stands for every other sheet the first screen imports (main.tsx's
 * own, in its order). One no first screen needs (`design/late.ts`) has a run of its own where it stands among them, and
 * what main.tsx has after it is the next (`from`): so it is off the first load, and the order is as it was.
 *
 * A package's own sheet is named as it is imported, and always has a line: left out, its rules would win over ours.
 *
 * A new sheet of main.tsx's needs no line here. Any other does, in a run or among those after them all (`AFTER`):
 * `boot-budget.test.mjs` asks for it. A run may move between the first screen and later freely: its place is its rank, not
 * when it comes (`placeSheet`).
 */
const RUNS: ReadonlyArray<{ name: string; sheets: readonly string[] | "BASE" | { from: readonly [string, string?] } }> = [
  { name: "progress", sheets: ["kit/stream-progress.css"] },
  {
    name: "kit",
    sheets: [
      "kit/toast-rich.css",
      "design/pillpal.css",
      "shell/sync.css",
      "kit/model-picker.css",
      "design/assistant-avatar.css",
      "@pierre/words/styles.css",
      "design/thread-reading.css",
    ],
  },
  { name: "places", sheets: ["design/memory.css", "design/accounts.css", "design/places2.css"] },
  // Settings' three come late; what the first screen has of them stands on either side of them, as it stood in them.
  { name: "under", sheets: ["design/first-under-settings.css"] },
  { name: "ops", sheets: ["design/settings2.css", "design/settings-fix.css", "design/r5b-ops.css"] },
  { name: "over", sheets: ["design/first-over-settings.css"] },
  { name: "usage", sheets: ["design/r5b-accounts-usage.css"] },
  {
    name: "companion",
    sheets: [
      "design/desktop-companion.css",
      // `.mk` is the sidebar's mark of a running thread too: with the first screen.
      "design/making.css",
    ],
  },
  {
    name: "settings",
    sheets: [
      "design/detail-pages.css",
      "settings/node-storage.css",
      "settings/node-spotlight.css",
      "design/agent-managed.css",
      "design/stripe-link.css",
    ],
  },
  // A sign-in's return, caught: its panel is Settings' and the setup guide's.
  { name: "capture", sheets: ["design/oauth-capture.css"] },
  {
    name: "areas",
    sheets: [
      "design/isolated-vms.css",
      "design/folder-access.css",
      "design/appearance-settings.css",
      "design/licenses.css",
      "design/notifications.css",
      "design/advanced.css",
      "design/add-models.css",
      "design/new-project.css",
      "design/project-page.css",
      "design/settings-lineless.css",
      "design/settings-ends.css",
      "design/settings-surfaces.css",
      "design/settings-next.css",
    ],
  },
  { name: "deliverables", sheets: ["deliverables/notes/refused.css", "deliverables/notes/notes-rail.css", "deliverables/deliverables.css"] },
  { name: "origin", sheets: ["asks/ask-origin.css"] },
  // First a toast's line at an open ask's foot, which only an ask's or a notice's page has: over the card's own rules (`kit`).
  { name: "ask", sheets: ["kit/toast-foot.css", "asks/ask-view.css", "deliverables/pullRequest/pr-card.css"] },
  { name: "integrations", sheets: ["design/integrations.css"] },
  {
    name: "asks",
    sheets: [
      "design/asks-files.css",
      "design/asks-note-attach.css",
      "design/asks-focus.css",
      "cua/cua-access.css",
      "design/pr-preflight.css",
      "design/ni-p3-asks.css",
      "design/connect-part.css",
      "design/asks-interactive.css",
      "asks/dismiss.css",
    ],
  },
  { name: "base", sheets: "BASE" },
  // The ask card in a thread, among the boards it was pulled with.
  { name: "card", sheets: ["design/ask.css"] },
  { name: "screens", sheets: { from: ["design/screens.css", "design/r5a-core.css"] } },
  // An outcome's and a task's page; what the first screen has of it is the last of `screens`.
  { name: "ledger", sheets: ["design/outcome-ledger.css"] },
  // Settings' snooze times and the Assistant's own screens.
  { name: "assistant", sheets: ["design/r5a-settings.css", "design/r5a-assistant.css"] },
  { name: "core", sheets: { from: ["design/r5a-core.css", "design/picker-fixes.css"] } },
  // A thread's work, live and after, and its times.
  { name: "tools", sheets: ["design/thread-tools.css"] },
  { name: "pickers", sheets: { from: ["design/picker-fixes.css", "design/slot-wait.css"] } },
  // High Contrast's, for what only a later screen draws: where forms.css has the app's own.
  { name: "contrast", sheets: ["design/high-contrast-later.css"] },
  { name: "questions", sheets: ["design/asks-fixes.css", "design/asks-pages.css", "design/asks-blocks.css"] },
  { name: "waits", sheets: { from: ["design/slot-wait.css", "design/copy-id.css"] } },
  { name: "roles", sheets: ["design/roles.css", "design/roles-ux.css", "design/stepper.css"] },
  { name: "parts", sheets: { from: ["design/copy-id.css", "design/structured-content.css"] } },
  // The headers over a group's messages, in a chat.
  { name: "sender", sheets: ["design/sender-name.css"] },
  { name: "words", sheets: { from: ["design/structured-content.css", "design/entity-hover.css"] } },
  { name: "whatsnew", sheets: ["design/whats-new.css"] },
  { name: "hover", sheets: { from: ["design/entity-hover.css", "design/views.css"] } },
  { name: "vault", sheets: ["design/entity-card.css", "design/vault.css", "design/vault-password.css", "design/card-share.css", "design/vault-list.css", "design/vault-item.css"] },
  { name: "views", sheets: { from: ["design/views.css", "design/in-app.css"] } },
  // Settings, Devices, Connections.
  { name: "connections", sheets: ["design/connections.css"] },
  { name: "chats", sheets: { from: ["design/in-app.css", "design/context-menu.css"] } },
  { name: "cards", sheets: ["design/cards.css", "design/cards2.css"] },
  { name: "top", sheets: { from: ["design/context-menu.css"] } },
  // The keyboard's rings on what only a later screen draws: right after no-focus-outline.css, the last of main.tsx's.
  { name: "rings", sheets: ["design/high-contrast-rings-later.css"] },
  { name: "appimage", sheets: ["design/appimage.css"] },
  { name: "runs", sheets: ["runs/runs2.css", "deliverables/DeliverableOverlay.css"] },
  { name: "home", sheets: ["design/composer-superpowers.css", "design/composer-model.css", "design/inline-composer.css", "glance/glance.css"] },
  { name: "search", sheets: ["thread/move-resume.css", "search/search.css", "design/files-explorer.css"] },
  { name: "chrome", sheets: ["thread/cua-preview.css", "shell/session-chrome-pill.css", "shell/dock.css"] },
  {
    name: "thread",
    sheets: [
      "onboarding/onboarding.css",
      "onboarding/flow/flow.css",
      "design/message-actions.css",
      "thread/thread-lineage.css",
      "thread/thread-ergonomics.css",
      "thread/search/search.css",
      "deliverables/sharedSurface.css",
      "thread/media-render.css",
      "thread/session-strip.css",
      "design/peer-consult.css",
      "design/thread-unified.css",
      "thread/discussions.css",
      "thread/actionUi/action-ui.css",
      "hive/legibility.css",
      "textglide/styles.css",
      "deliverables/pdf/pdf-editor.css",
      "deliverables/adapters/adapters.css",
      "deliverables/release/release-card.css",
      "deliverables/release/web-deploy-card.css",
      "asks/notice-sheet.css",
    ],
  },
  { name: "last", sheets: ["design/app-lock.css", "shell/swipe-back.css", "design/new-start.css"] },
  // Chinese type, over all of them: i18n/hub.ts brings it, with the first screen.
  { name: "cjk", sheets: ["design/cjk.css"] },
];

const NAMED = new Set(RUNS.flatMap((run) => (Array.isArray(run.sheets) ? (run.sheets as readonly string[]) : [])));
export const CASCADE = RUNS.map(({ name, sheets }): { name: string; sheets: readonly string[] | "BASE" } => ({ name, sheets: typeof sheets === "object" && "from" in sheets ? mainFrom(sheets.from).filter((s) => !NAMED.has(s)) : sheets }));

/** main.tsx's sheets no run names: `BASE`. */
const BASE = MAIN.filter((s) => !CASCADE.some((run) => run.sheets !== "BASE" && run.sheets.includes(s)));

/**
 * The sheets of screens opened now and then, which come with their scripts and stand after all of the above: one script's
 * in the order it imports them, two scripts' in the order they come, so no two of those may name the same thing. Named,
 * so a new one is put here on purpose.
 */
export const AFTER: readonly string[] = [
  "agents/agents.css",
  "asks/ask-bundle.css",
  "asks/ask-expand.css",
  "asks/ask-stage.css",
  "asks/inbox-history.css",
  "asks/inbox-rows.css",
  "asks/inbox-scope.css",
  "asks/mobile-inbox.css",
  "asks/new-device.css",
  "asks/review-queue.css",
  "assistant/setup/setup.css",
  "deliverables/archive/archive.css",
  "deliverables/library/showcase.css",
  "deliverables/library.css",
  "deliverables/office/css/deck.css",
  "deliverables/office/css/document.css",
  "deliverables/office/css/office.css",
  "deliverables/office/css/redline.css",
  "deliverables/office/css/sheet-po2b.css",
  "deliverables/office/css/sheet.css",
  "deliverables/office/docs-parity.css",
  "deliverables/office/sheets-parity.css",
  "deliverables/office/slides-parity.css",
  "design/ask-gist.css",
  "design/scan.css",
  "design/terminal.css",
  "design/usage2.css",
  "kit/crumbs.css",
  // A project's Overview, and the outcomes in it.
  "outcome/ledger.css",
  "project/overview.css",
  // The `pill.link/secret` form's own page.
  "secret-form/standalone.css",
  // A machine's Resource usage page.
  "settings/machineTelemetry.css",
  "shell/DesktopCountdown.css",
  "shell/MobileOtaModal.css",
  "shell/MobilePushPrompt.css",
  "views/customize.css",
  "views/icon-choice.css",
];

/** A run's file name: its rank in two digits, then its name (`s09-base`). */
const fileOf = (rank: number): string => `s${String(rank + 1).padStart(2, "0")}-${CASCADE[rank]!.name}`;
/** The rank a sheet's address says, or none (100, after them all): the same in the page, whose copy of this is `placeSheet`. */
export const rankOf = (href: string): number => Number(/\/s(\d\d)-[^/]*\.css(?:$|\?)/.exec(href)?.[1] ?? 100);

/** Whether a sheet in `CASCADE` is one of ours, or a package's, named as it is imported. */
const ours = (sheet: string): boolean => existsSync(resolve(SRC, sheet));
const RUN_OF = new Map(CASCADE.flatMap((run, rank) => (run.sheets === "BASE" ? [] : run.sheets.map((s) => [ours(s) ? resolve(SRC, s) : s, rank] as const))));
/** A run as the build reads it: one sheet that imports its own, under no file's name. */
const runId = (rank: number): string => resolve(SRC, `${fileOf(rank)}.cascade.css`);
const RUN_ID = /[\\/](s\d\d-[a-z]+)\.cascade\.css$/;

/**
 * In the page, as Vite's preload helper puts a late script's sheet in: before the first one that ranks after it, rather
 * than at the end. Written out as text into that helper (`cascade`), so it stands alone.
 */
const placeSheet = `(link) => {
  const rank = (href) => Number(/\\/s(\\d\\d)-[^/]*\\.css(?:$|\\?)/.exec(href)?.[1] ?? 100);
  const next = [...document.querySelectorAll('link[rel="stylesheet"]')].find((l) => rank(l.href) > rank(link.href));
  if (next) next.before(link);
  else document.head.appendChild(link);
}`;
const APPENDS = "document.head.appendChild(link)";

/**
 * Builds the sheets as `CASCADE` says: each run one file, linked by rank in index.html and put in by rank when it comes
 * later. The dev server is left as it is.
 */
export function cascade(): Plugin {
  return {
    name: "pill-cascade",
    apply: "build",
    enforce: "pre",
    resolveId(source, importer) {
      if (RUN_ID.test(source)) return source;
      if (!importer || !source.endsWith(".css")) return null;
      const rank = RUN_OF.get(source.startsWith(".") ? resolve(importer, "..", source) : source);
      // Its own run's `@import` is the sheet itself.
      return rank === undefined || RUN_ID.test(importer) ? null : runId(rank);
    },
    load(id) {
      const name = RUN_ID.exec(id)?.[1];
      if (!name) return null;
      const run = CASCADE[Number(name.slice(1, 3)) - 1]!;
      return (run.sheets as readonly string[]).map((s) => `@import "${ours(s) ? `./${s}` : s}";`).join("\n");
    },
    transform: {
      order: "post",
      handler(code, id) {
        if (!id.includes("vite/preload-helper")) return null;
        const parts = code.split(APPENDS);
        if (parts.length !== 2) return this.error(`pill-cascade: Vite's preload helper puts a sheet in another way now (${parts.length - 1} of ${APPENDS}): a late sheet would lose its place`);
        return { code: parts.join(`(link.rel === "stylesheet" ? (${placeSheet})(link) : ${APPENDS})`), map: null };
      },
    },
    transformIndexHtml: {
      order: "post",
      handler(html) {
        const links = html.match(/<link rel="stylesheet"[^>]*>/g) ?? [];
        const href = (tag: string) => /href="([^"]*)"/.exec(tag)?.[1] ?? "";
        const sorted = links.map((tag, i) => ({ tag, i, rank: rankOf(href(tag)) })).sort((a, b) => a.rank - b.rank || a.i - b.i);
        let at = 0;
        return html.replace(/<link rel="stylesheet"[^>]*>/g, () => sorted[at++]!.tag);
      },
    },
  };
}

/**
 * The dev server's sheets, which it puts on the page as each script that names them runs: all of them asked for at
 * main.tsx's head in `CASCADE`'s order, so what is seen there is what a build draws.
 */
export function cascadeInDev(): Plugin {
  const main = resolve(SRC, "main.tsx");
  return {
    name: "pill-cascade-dev",
    apply: "serve",
    enforce: "pre",
    transform(code, id) {
      if (id.split("?")[0] !== main) return null;
      const all = CASCADE.flatMap((run) => (run.sheets === "BASE" ? BASE : run.sheets));
      return { code: `${all.map((s) => `import "${ours(s) ? `./${s}` : s}";`).join(" ")} ${code}`, map: null };
    },
  };
}

/** The sync library's own modules, but its worker's entry, which runs as it is read (and is a build of its own). */
const SYNC_MODULE = /[\\/]client[\\/]sync[\\/]src[\\/](?!worker\.ts$)[^?]+\.ts$/;

/**
 * Says that importing a module of `@pill/sync` does nothing by itself, so each one goes with the screens that use it.
 * Without it the first screen, which asks the library's index for a few names, brought every module any screen uses: the
 * vault's among them. A module that does something as it is read has no place there (`boot-budget.test.mjs`).
 */
export function quietSync(): Plugin {
  return { name: "pill-quiet-sync", apply: "build", transform: { filter: { id: SYNC_MODULE }, handler: () => ({ moduleSideEffects: false }) } };
}

/**
 * `build.rolldownOptions.output.chunkFileNames`. What `import()` asks for of a group is often a file of one line in front
 * of it, named after its module (`zh-CN-<hash>.js` before `i18n-zh-CN-<hash>.js`), and a browser names that one when either
 * does not load. So the one in front of a Chinese has its group's name too, which `catalogFailed` knows it by.
 */
export function chunkFileNames(chunk: { facadeModuleId?: string | null }): string {
  const said = /[\\/](?:(i18n)[\\/]catalogs|settings[\\/]integrations[\\/]said)[\\/](zh-CN|zh-TW)(?:[\\/]index)?\.ts$/.exec(chunk.facadeModuleId ?? "");
  return `assets/${said ? `i18n-${said[2]}${said[1] ? "" : "-integrations"}` : "[name]"}-[hash].js`;
}

/** `build.rolldownOptions.output.codeSplitting`: the sheets' runs, then the scripts' groups, each ahead of those below it. */
export const codeSplitting = {
  groups: [
    { name: (id: string): string | null => RUN_ID.exec(id)?.[1] ?? null, test: RUN_ID, debugName: "sheets" },
    { name: fileOf(CASCADE.findIndex((run) => run.sheets === "BASE")), tags: ["$initial" as const], test: /\.css$/ },
    ...GROUPS,
  ].map((group, i, all) => ({ ...group, priority: all.length - i })),
};
