// Styles first, in one order, before any component pulls its own: Vite emits CSS in the order modules run, so a
// component's stylesheet imported above would land ahead of the base layers it refines. The boards are wrapped in
// `@scope (.bd)`, so between them order decides: 9a is the older board and 9c's fixes come after it. Unscoped files
// never beat a board rule of the same weight (scope proximity), so a fix to a board rule raises its specificity.
import "./design/fonts.css";
import "./design/selection.css";
import "./design/board9a.css";
import "./design/board9c.css";
import "./design/ask.css";
import "./design/screens.css";
import "./design/picker.css";
import "./design/picker-rows.css";
import "./design/mentions.css";
import "./design/chat.css";
import "./design/board.css";
import "./design/start.css";
import "./design/pierre.css";
import "./design/dictation.css";
import "./design/app.css";
import "./design/unified.css";
// The Appearance choices over the tokens above: the text's scale, a palette, an accent, density, the reading width.
import "./appearance/appearance.css";
import "./design/places.css";
import "./wiki/wiki.css";
import "./design/assistant.css";
import "./design/canvas.css";
import "./design/pillpal.css";
import "./shell/sidebar-reorder.css";
import "./shell/health.css";
import "./design/memory.css";
import "./design/accounts.css";
import "./design/places2.css";
import "./design/settings2.css";
import "./design/settings-fix.css";
import "./design/r5a-pal.css";
import "./design/r5a-work.css";
import "./design/outcome-ledger.css";
import "./design/r5a-settings.css";
import "./design/r5a-assistant.css";
import "./design/r5a-core.css";
import "./design/r5b-ops.css";
import "./design/r5b-accounts-usage.css";
import "./design/r5c-polish.css";
import "./design/r5d-pals-desk.css";
import "./design/forms.css";
import "./design/settle-touch.css";
import "./design/swipe-row.css";
import "./design/mobile-composer-fixes.css";
import "./design/queued-reorder.css";
import "./design/thread-tools.css";
import "./design/picker-fixes.css";
import "./design/asks-fixes.css";
import "./design/asks-pages.css";
import "./design/asks-blocks.css";
import "./design/slot-wait.css";
import "./design/roles.css";
import "./design/roles-ux.css";
import "./design/stepper.css";
import "./design/copy-id.css";
import "./design/exec-location.css";
import "./design/sidebar-ux.css";
import "./design/inline-rename.css";
import "./design/sender-name.css";
import "./design/structured-content.css";
import "./design/whats-new.css";
import "./design/entity-hover.css";
import "./design/asks-dismiss.css";
import "./design/secret.css";
import "./design/vault.css";
import "./design/vault-password.css";
import "./design/card-share.css";
import "./design/integrations.css";
// Views and pinned Deliverables (Sidebar Pages S4): after the base and component sheets it refines.
import "./design/views.css";
import "./design/connections.css";
// The In-app chat (`#/in-app`), Home's row for it, Open on and the new thread's project switcher.
import "./design/in-app.css";
import "./design/cards.css";
// Native context menus and the held finger's preview (kit/ContextMenu.tsx): before the coarse-pointer sheet.
import "./design/context-menu.css";
// After every component sheet: the desktop frame under a finger (a primary coarse pointer, as on an iPad; a touch
// laptop's mouse keeps the desktop measure), every rule a coarse pointer's.
import "./design/tablet-touch.css";
// After it: a trackpad's or a mouse's hover lift (an iPad with a Magic Keyboard too, its finger sizes kept).
import "./design/pointer-hover.css";
// Dictation's bar, pill and marks: after the coarse-pointer sheet, whose 44px composer squares it sizes for its own.
import "./design/dictation-wave.css";
// A message sent while its files upload (thread/UploadSend.tsx): after the coarse-pointer sheet, whose 44px it sizes for its own.
import "./design/upload-send.css";
// A model's capabilities changed in place (settings/Auth.tsx).
import "./design/multimodal.css";
// Two threads side by side and the floating mini pill (Wave N12, shell/SplitWorkspace.tsx, shell/MiniActivityPill.tsx).
import "./design/split-pane.css";
// The Inbox with a reading pane, after the split it is a sibling of.
import "./design/inbox-split.css";
// Finder interop in the desktop app (Wave N4): a file's drag-out grip and its "Preparing file…" state; after the
// coarse-pointer sheet, so a finger's rule (no grip) is its own.
import "./design/files-native.css";
// The desktop app's Menu Bar popover and its Settings rows (`tray/TrayPopover.tsx`, `settings/DesktopCompanionSection.tsx`).
import "./design/desktop-companion.css";
// The layers a spatial transition draws for its moment (Wave N9b, shell/spatialTransition.ts).
import "./design/transitions.css";
// A phone's section bars, their names centred (Proposal 8c).
import "./design/mobile-bar-line.css";
// Every screen's name on one line, on a desktop and an iPad; a phone's bars are the sheet above.
import "./design/title-line.css";
// A pop-out window's frame and bar (Wave N3, `?popout=1`).
import "./design/popout.css";
// Right to left, a chevron or Back points the way the page reads (itm_01MADYCBPSW7G1PF692D8NJ60M).
import "./design/rtl-chevrons.css";
// Capsules (src/craft), where the hub offers them.
import "./design/craft.css";
// The second wave of motion (N9e): an ask handed over, what locks in, a file carried or pulled away.
import "./design/polish.css";
// The composer's one shape: after every sheet that lays its rows out.
import "./design/composer-next.css";
// The icon system's line, tones and places (assets/brand/icon-system): after every sheet that sizes an icon.
import "./design/icon-system.css";
// The app's small motion (Wave N9d, kit/motion.ts): after every sheet whose controls it moves.
import "./design/motion.css";
// Last: no focus outlines anywhere (it wins by `!important`, so later component sheets cannot bring one back).
import "./design/no-focus-outline.css";
// A review build's stand-in for the desktop shell, before anything asks which platform this is (no other build has it).
import "./onboarding/flow/sampleShell";
import { Show, createSignal, flush, untrack } from "solid-js";
import { mode as themeMode, onBeforeMode } from "./theme";
import { stillFrame } from "./appearance/apply";
import { installTextKeys } from "./appearance/keys";
import { appearanceListed, appearanceOffered, changeAppearance, changeDevice, connectAppearance, device, startAppearance, synced } from "./appearance/store";
import { joinAppearance } from "./appearance/hub";
import { render } from "@solidjs/web";
import { App } from "./App";
import { DesktopCompanionSync } from "./tray/CompanionSync";
import { companionApi, shouldMountTray } from "./shell/desktopCompanion";
import { back, brief, go, marks, navTransition, place, replaceAddress, setBrief } from "./route";
import type { Brief } from "./route";
import { askPlainThrough, changeHub, editHub, hubConfig, readPageSecureWith, start, status, the, warm } from "./sync";
import { loadWords } from "./md/Words";
import { openSystem } from "./settings/Settings";
import { offerChunkReload, setMinAway, showUpdate, watchResume } from "./shell/Update";
import { freshReload } from "./shell/freshReload";
import { isChunkLoadError } from "./shell/chunkLoadError";
import { showUpdating } from "./shell/Updating";
import { assumeRunning, autoWhatsNew, closeWhatsNew, openWhatsNew, seenNow, seenSent } from "./shell/WhatsNew";
import { unsaved } from "./shell/unsaved";
import { reads as fleetReads, sent as fleetSent } from "./fleet/data";
import { sent } from "./assistant/data";
import { Pairing, SignIn, appOnly, ask, linkIn, refusesPlain } from "./home/SignIn";
import { isSecretPage, takeOpenedLink, takeSecretLink } from "./home/relayLink";
import type { Config, Fault, Link } from "./home/SignIn";
import sprite from "./design/sprite.svg?raw";
import { startViewport } from "./shell/viewport";
import { startMotion } from "./kit/motion";
import { toast } from "./kit/Toast";
import { isApplePlatform } from "./shell/newShortcut";
import { startScrollPassThrough } from "./shell/scrollPassThrough";
import { HUB_KEY, holdHub, keptConfig, noteKeptHub, openHub, sealHub, unsealed, wipePending, wipeUnopened } from "./shell/link";
import { migrate } from "./hubConfig";
import type { HubConfig } from "./hubConfig";
import { onboardingDebug } from "./onboarding/Onboarding";
import { connectionOf, defaultVia } from "./settings/Devices";
import { getPlatform, shouldProbeOwnOrigin } from "./platform";
import { desktopWorkspace } from "./shell/workspace";
import { OtherNameSync } from "./shell/OtherName";
import type { DeepLinkTarget } from "./platform";

// The kept Appearance choices, on the page before anything is drawn; the boot guard put the same there for the first paint.
onBeforeMode(stillFrame);
startAppearance();
startViewport();
// A wheel over a table, a draft or a file inside a thread, an ask or a page goes on scrolling the pane when that is what
// the reader is doing (shell/scrollPassThrough.ts). Let go of when a hot update replaces this module.
const stopScrollPassThrough = startScrollPassThrough();
import.meta.hot?.dispose(stopScrollPassThrough);
const stopMotion = startMotion();
import.meta.hot?.dispose(stopMotion);
// Cmd or Ctrl with +, − and 0 step the text size, where the window is Pill's own: a browser tab keeps its own zoom.
const stopTextKeys = installTextKeys(window, () => document.activeElement, isApplePlatform(), {
  offered: () => untrack(appearanceListed) && (getPlatform().kind === "desktop" || window.matchMedia("(display-mode: standalone)").matches),
  now: () => untrack(device).fontScale,
  set: (fontScale) => changeDevice({ fontScale }),
  say: (percent) => void toast({ id: "text-size", text: `Text size ${percent}%` }),
});
import.meta.hot?.dispose(stopTextKeys);
// For the tests: the choices, made with no screen.
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) (globalThis as { __pillAppearance?: unknown }).__pillAppearance = { changeAppearance, changeDevice, connectAppearance, device, offered: appearanceOffered, synced };
// Whether this page refuses plain ways to other machines, as the platform reads it: a browser's https page does, the
// iOS and Android apps never (`sync.ts` tells the engine, and Settings' Connections offers those ways).
readPageSecureWith(refusesPlain);
// A page brought back to the front takes a hub update it missed while away, when nothing would be lost (`Update.tsx`).
watchResume();

/**
 * A lazy chunk that will not load: on a static host (app.pill.link) a deploy replaces every hashed file, so a page
 * opened before it asks for chunks that are gone, and gets the app's index.html instead. The page loads again, once:
 * a second failure within a minute is left to fail, so a chunk that is really broken never reloads in a loop. Only
 * when a reload loses nothing and lands somewhere: words typed and not kept, a hold (`unsaved.ts`), commands not yet
 * answered, or no network, and the import fails as it is and "Update ready" offers the reload instead. A chunk that came
 * and threw as it was evaluated is not this: a reload would bring the same one, so its error is left to whoever asked.
 */
const RELOADED = "pill.chunk-reload";
window.addEventListener("vite:preloadError", (e) => {
  if (!isChunkLoadError(e.payload)) return;
  const last = Number(sessionStorage.getItem(RELOADED) ?? 0);
  if (Date.now() - last < 60_000) return;
  if (unsaved() || (status()?.waiting ?? 0) > 0 || !navigator.onLine) {
    offerChunkReload();
    return;
  }
  sessionStorage.setItem(RELOADED, String(Date.now()));
  e.preventDefault();
  void freshReload();
});

/**
 * The pairing link this page was opened at, whole (a pill.link relay link names its relay and hub in its address,
 * either as `/pair/<hub>` or, after pill.link's redirect to this app, as `?relay=<origin>&hub=<id>`), and taken out
 * of the address as soon as it is read, before anything is awaited: its fragment's secret (`#k=…&t=…`) and a
 * redirect's `relay` and `hub` never stay in the address bar or the tab's history, whether it pairs, fails or waits
 * for Retry. Any other query stays. The link itself is kept in memory only, for this try.
 */
function openedLink(): Link | null {
  // Through the router, so the entry keeps its stamp: wiped, it would read as one arrived from outside.
  return takeOpenedLink(location, (url) => replaceAddress(url));
}

/**
 * Which hub and which device: kept on the device once known, so a start never waits for it. Opened from a pairing
 * link (`#k=…&t=…`, or a pill.link relay link `/pair/<hub>#k=…&t=…`) with no hub yet: the link, which the pairing
 * screen takes (`Pairing`). A screen that is signed in already keeps its own and drops the link. A kept config with
 * no `mode` is a direct line, as every config kept before the relay was.
 */
async function config(): Promise<Config | Fault | { link: Link }> {
  // Read (and so taken out of the address) first, even on a screen signed in already, which drops it.
  const link = openedLink();
  // On Android, before any hub is asked: a plain address goes through the app's own bridge (`plainWay.ts`).
  const way = await getPlatform().plainWay?.();
  if (way) askPlainThrough(way);
  // A copy a sign-out left to delete (its engine had it open then): deleted now, before any engine opens it.
  await wipePending();
  // On the phone, the device token is read from the vault (Keychain / Keystore), and in the desktop app it is handed
  // over by its shell (the system's key store): never left in `localStorage`.
  const held = keptConfig(await openHub(getPlatform()));
  // A kept config that does not parse (cut short, written corrupt) is read as none: the sign-in page or the link.
  if (held) return held as unknown as Config;
  if (link) return { link };
  // Bundled mobile shells (capacitor://localhost on iOS, https://localhost on Android) never host a hub at their own origin.
  if (!shouldProbeOwnOrigin()) return "missing";
  const got = await ask(location.origin);
  if (typeof got !== "string") holdHub(got);
  return got;
}

async function main() {
  // The `pill.link/secret` form (VC-3): its link's key and token leave the address first, before anything is drawn or
  // awaited, and before a pairing link is looked for (`config`), which would read the same fragment as one. The form
  // needs no hub of its own: no config is read, no copy opened, nothing kept.
  if (isSecretPage(location)) {
    const parts = takeSecretLink(location, (url) => history.replaceState(null, "", url));
    document.body.insertAdjacentHTML("afterbegin", sprite);
    const { SecretForm } = await import("./secret-form/SecretForm");
    render(() => <SecretForm parts={parts} mode={themeMode()} phone={window.matchMedia("(max-width: 600px)").matches} />, mount());
    return;
  }
  document.body.insertAdjacentHTML("afterbegin", sprite);
  const mode = themeMode();
  // Track keyboard focus navigation so auto-focused dialog inputs (.pal, .srp .pf)
  // keep caret and focus on open without showing a heavy ring until keyboard use.
  window.addEventListener(
    "keydown",
    (e) => {
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if (e.key === "Tab") document.documentElement.dataset.kbd = "1";
    },
    true,
  );
  window.addEventListener(
    "pointerdown",
    () => {
      delete document.documentElement.dataset.kbd;
    },
    true,
  );
  // The desktop app with no Pill to show: disconnected from another device, or its sign-in there could not be read.
  const shell = desktopWorkspace();
  if (shell && (shell.mode === "choosing" || shell.fault)) {
    // What the pairing before left to delete: nothing has it open now.
    void wipePending().catch(() => {});
    // No config is read here, so what is kept of the other device is taken note of: choosing again lets go of that.
    if (shell.fault) noteKeptHub();
    const { Choosing } = await import("./onboarding/flow/Choosing");
    render(() => <Choosing shell={shell} />, mount());
    return;
  }
  const c = await config();
  if (typeof c === "string" || "link" in c) {
    // The address it was opened from gives it no hub: the sign-in page, until one does; from a pairing link, the
    // pairing screen first. A phone's page as the window is now, and again whenever it crosses the width.
    const narrow = window.matchMedia("(max-width: 600px)");
    const [phone, setPhone] = createSignal(narrow.matches);
    const turned = (e: MediaQueryListEvent) => setPhone(e.matches);
    narrow.addEventListener("change", turned);
    // A page served by a host with no hub behind it (app.pill.link): nothing is wrong yet, and its own address is
    // no hub's, so the sign-in page opens empty and says where a pairing link is made. Opened from a pairing link,
    // that is not known yet: this page's own address is asked meanwhile, and stays empty until the answer is in, so
    // a sign-in page opened before it (a pairing cancelled) never shows this page's address as
    // a hub's. A link the hub refuses lands on the sign-in page only once the answer is in.
    const own = typeof c === "string" ? Promise.resolve(c) : shouldProbeOwnOrigin() ? ask(location.origin) : Promise.resolve<Fault>("missing");
    const [address, setAddress] = createSignal(typeof c === "string" && !appOnly(c) ? location.host : "");
    const settled = own.then((got) => {
      setAddress(typeof got === "string" && appOnly(got) ? "" : location.host);
    });
    const [fault, setFault] = createSignal<Fault | null>(typeof c === "string" && !appOnly(c) ? c : null);
    // The pairing link this screen pairs with: from the address it was opened at, a newer one opened in this tab
    // (only its fragment changes, so the page does not load again), or one pasted on the sign-in page. Each try is
    // a pairing of its own. The address lost each link as it was read (`openedLink`); a link the hub refused, or one
    // cancelled, is dropped from memory too, never tried again. `trying`: it is connecting or waiting for an approval.
    const [pairing, setPairing] = createSignal<{ link: Link; at: string; n: number; trying: boolean } | null>(
      typeof c === "string" ? null : { link: c.link, at: location.origin, n: 0, trying: false },
    );
    let tries = 0;
    // Signed in, once: a second answer, or a link opened after, changes nothing here any more.
    let finished = false;
    const pairAnew = (link: Link, at = location.origin) => {
      if (finished) return;
      // The same link opened again while it is tried: left to it. A new line for it would close the one that waits, and
      // the hub takes a link once.
      const cur = pairing();
      if (cur?.trying && cur.link.k === link.k && cur.link.t === link.t && cur.at === at) return;
      setFault(null);
      setPairing({ link, at, n: ++tries, trying: false });
      // At once: a signal reads as it was until it is flushed, and until then the pairing this one replaces would still
      // pass for this screen's. Flushed, its screen is gone and its line closed.
      flush();
    };
    const opened = () => {
      const link = openedLink();
      if (link) pairAnew(link);
    };
    window.addEventListener("hashchange", opened);
    // The phone app opened at a pairing link (a QR code scanned by the camera, a link tapped elsewhere): the pairing
    // screen, which asks before anything pairs. Any other link waits for a hub.
    const platform = getPlatform();
    const pairFrom = (t: DeepLinkTarget | null) => {
      const got = t?.kind === "pair" ? linkIn(t.link) : null;
      if (got) pairAnew(got.link, got.at);
    };
    void platform.links.launch().then(pairFrom, () => {});
    const offLinks = platform.links.onOpen(pairFrom);
    const signedIn = (got: Config) => {
      if (finished) return;
      finished = true;
      holdHub(got);
      offLinks();
      narrow.removeEventListener("change", turned);
      window.removeEventListener("hashchange", opened);
      stop();
      // The kept config this start could not open (its vault gave no token: a restored backup) is given up by this
      // pairing, so its copy is marked now (`wipeUnopened`). A copy still marked to delete (that one, a sign-out's
      // delete that ran late) is deleted before the line starts, so a pairing to the same hub never reuses it
      // (`wipePending`). Then, on the phone, the token moves into the vault before the line starts, so nothing that
      // writes `pill.hub` after (the upgrade to version 2, keys a welcome says) writes it back: the line starts from
      // `got`, which holds it.
      wipeUnopened();
      // Between the sign-in page and the app, while the line starts: the boot's sweep and words at once, never a blank page.
      showBoot();
      void wipePending()
        .catch(() => {})
        .then(() => sealHub(platform))
        .finally(() => void begin(got, mode).catch(bootFailed));
    };
    const stop = render(
      () => (
        <Show
          when={!fault() && pairing()}
          keyed
          fallback={
            <SignIn
              address={address()}
              fault={fault()}
              phone={phone()}
              mode={mode}
              onSignedIn={(got) => {
                // Not once a pairing link took over: that pairing alone signs in then.
                if (!pairing()) signedIn(got);
              }}
              onLink={(link, at) => pairAnew(link, at)}
            />
          }
        >
          {(p) => (
            <Pairing
              link={p.link}
              address={p.at}
              phone={phone()}
              mode={mode}
              onSignedIn={(got) => {
                // Only the pairing on screen signs in: never one cancelled, or replaced by a newer link.
                if (pairing() === p) signedIn(got);
              }}
              onRefused={(why) => {
                void settled.then(() => {
                  // Cancelled, or replaced by a newer link, while this page's own address was asked: nothing to say.
                  if (finished || pairing() !== p) return;
                  // Refused before anything was asked (a plain tailnet link on this https page): the fault is said under
                  // the address the link named, not this page's own.
                  if (why === "mixedContent") setAddress(hostOf(p.at) ?? address());
                  setPairing(null);
                  setFault(why);
                });
              }}
              onCancel={() => {
                // At once, with no wait for this page's own address: the screen goes the moment Cancel is pressed. Only
                // this pairing is dropped: a newer link opened in this tab meanwhile is left to pair.
                setPairing((cur) => (cur === p ? null : cur));
                // Flushed, as `pairAnew` is: a refusal said in this same moment finds the pairing gone, and says nothing.
                flush();
              }}
              onTrying={(now) => (p.trying = now)}
            />
          )}
        </Show>
      ),
      mount(),
    );
    return;
  }
  await begin(c, mode).catch(bootFailed);
}

/**
 * The kept config as version 2 (`hubConfig.ts`): a version 1 config (kept by an earlier app, a sign-in, or the
 * desktop's window) is upgraded in place, its fields as they were, while it is still this device's. A config kept as
 * version 2 or later is read as it is and never written back here: only a change the person makes writes it.
 */
function upgraded(c: Config): HubConfig {
  const h = migrate(c) ?? ({ ...c, v: 2, cacheName: c.url, routes: [], pinned: null, keys: {} } as HubConfig);
  try {
    const raw = localStorage.getItem(HUB_KEY);
    // On a sealed phone and the desktop the kept config has no token of its own: it is put back, in memory only.
    const kept = raw ? unsealed(JSON.parse(raw) as { token?: unknown; v?: unknown }) : null;
    if (kept?.token === h.token && kept.v === undefined) holdHub(h);
  } catch {
    /* a storage the page may not touch: the upgrade holds for this screen alone */
  }
  return h;
}

async function begin(c: Config, mode: "ink" | "paper") {
  await start(upgraded(c), place().project);
  // The member's Appearance choices, followed and sent on this line from here on.
  joinAppearance();
  // Markdown's renderer, its own chunk: asked for now, so the first message needs no wait.
  loadWords();
  // The desktop app's Menu Bar popover (`#/tray`, a window of its own) is drawn alone, with no app around it; the main
  // window tells the tray its counts (`DesktopCompanionSync`, nothing outside a desktop shell).
  // Only in the popover's own window (the shell says so, `companion.isTray`): `#/tray` anywhere else is the app.
  if (shouldMountTray(location.hash, companionApi())) {
    const { TrayApp } = await import("./tray/TrayPopover");
    // Said on the document for its rules (desktop-companion.css): this window is the popover alone.
    document.documentElement.setAttribute("data-tray", "");
    render(() => <TrayApp />, mount());
  } else
    render(
      () => (
        <>
          <App mode={mode} />
          <DesktopCompanionSync />
          <OtherNameSync />
        </>
      ),
      mount(),
    );
  // For the measurements (bench/switch.mjs), the tests and the layout lint: open a screen or the system modal, and when it was put up.
  // Never in a shipped build: only in dev, or when a test harness sets `__PILL_TEST__` before the page loads.
  if (debugHooks()) {
    // The Assistant's stand-in (`assistant/fixture.ts`, its own chunk): its rows and the commands sent to it.
    const assistant = {
      fixture: async (opts: Record<string, boolean> = {}) => (await import("./assistant/fixture")).install(opts),
      clear: async () => (await import("./assistant/fixture")).remove(),
      sent: () => sent,
      attachmentReads: async () => (await import("./assistant/fixture")).attachmentReads,
    };
    // Review on any subject, and what a draft carries, for the canvas tests.
    const canvas = {
      review: async (subject: unknown, draft: string) => (await import("./review/Review")).openReview(subject as never, draft),
      // Any file in the Deliverable Overlay, as an ask's attachment or a thread's file opens: `bytes` (base64) with its
      // type for a file on this device, else the target as given; and the notes an ask's part holds.
      overlay: async (req: Record<string, unknown> & { bytes?: string; mime?: string; name?: string }) => {
        const { openDeliverableOverlay } = await import("./deliverables/overlayStore");
        const { bytes, ...rest } = req;
        const target = bytes !== undefined ? { kind: "local", blob: new Blob([Uint8Array.from(atob(bytes), (c) => c.charCodeAt(0))], { type: req.mime ?? "application/octet-stream" }), name: req.name ?? "file" } : rest.target;
        openDeliverableOverlay({ ...(rest as object), target } as never);
      },
      askNotes: async (ask: string, part: string) => (await import("./asks/askNotes")).askNotesFor(ask, part),
      notes: async (draft: string) => (await import("./attach/batch")).notesFor(draft),
      refs: async (draft: string) => (await import("./attach/batch")).refsFor(draft),
      addRef: async (draft: string, ref: unknown) => (await import("./attach/batch")).addRef(draft, ref as never),
    };
    // The brief a new discussion carries, for the composer's tests.
    const briefs = { get: () => brief(), set: (b: Brief | null) => setBrief(b) };
    const woken: Record<string, number> = {};
    // Drafts kept on the device, for the drafts tests: what one holds, and a citation, comment or reference put on it.
    const drafts = {
      has: async (key: string) => (await import("./drafts")).hasDraft(key),
      preview: async (key: string) => (await import("./drafts")).draftPreview(key),
      cite: async (key: string, excerpt: string, comment = "") => (await import("./thread/cites")).addCite(key, excerpt, comment),
      cites: async (key: string) => (await import("./thread/cites")).citesFor(key).map((c) => c.comment),
      note: async (key: string, text: string, at: { path?: string; line?: number; side?: "old" } = {}) =>
        (await import("./attach/batch")).addNote(key, { on: "diff", path: at.path ?? "README.md", line: at.line ?? 1, ...(at.side ? { side: at.side } : {}) }, text),
      ref: async (key: string, ref: { kind: "thread" | "project"; id: string; title: string }) => (await import("./attach/batch")).addRef(key, ref),
      // How often a reader of one of a draft's lists is woken: typing its words wakes none of them.
      watch: async (name: string, part: "cites" | "notes" | "refs", key: string) => {
        const [{ partOf }, { createRoot, createEffect }] = await Promise.all([import("./drafts"), import("solid-js")]);
        woken[name] = 0;
        createRoot(() =>
          createEffect(
            () => ((woken[name] = (woken[name] ?? 0) + 1), partOf(part, key).length),
            () => {},
          ),
        );
      },
      woken: (name: string) => woken[name] ?? 0,
    };
    // A stand-in fleet (`fleet/fixture.ts`, its own chunk): the update fields, `fleet.status`, the commands sent to it.
    const fleet = {
      fixture: async (opts: Record<string, unknown> = {}) => (await import("./fleet/fixture")).install(opts),
      finish: async () => (await import("./fleet/fixture")).finish(),
      clear: async () => (await import("./fleet/fixture")).remove(),
      held: async () => (await import("./fleet/fixture")).held(),
      answer: async (n?: number, fail?: boolean) => (await import("./fleet/fixture")).answer(n, fail),
      sent: () => fleetSent,
      reads: () => fleetReads.n,
    };
    // Cloud sandboxes' live job counts, stood in (`settings/Sandboxes.tsx`): two more providers, jobs waiting, budgets
    // (or, given, each provider's counts in order: threads and jobs running for the rows' pictures);
    // and the words a provider's jobs line and the cap note say for given counts.
    const sandboxJobs = {
      fixture: async (counts?: import("@pill/sync").Row[]) => (await import("./settings/Sandboxes")).standInJobs(true, counts),
      clear: async () => (await import("./settings/Sandboxes")).standInJobs(false),
      line: async (j: import("@pill/sync").Row, overflows = false) => (await import("./settings/Sandboxes")).jobsLine(j, overflows),
      note: async (now: import("./settings/Sandboxes").JobsNow) => (await import("./settings/Sandboxes")).capNote(now),
    };
    // What's New: opened by hand (a stand-in feed or the hub's), closed, and the decision on load for a stand-in feed.
    const whatsNew = { auto: autoWhatsNew, seen: seenNow, sent: () => seenSent, running: assumeRunning };
    // A sync state put up by hand (`shell/InitialSync.tsx`): the first sync's screen, the rest behind the app, the
    // health mark's words. Null takes it down.
    const showSync = async (p: unknown) => (await import("./shell/InitialSync")).showSyncState(p as never);
    // The setup guide: opened, closed and read by the tests and the layout lint; and the way a pairing link goes by default.
    const onboarding = { ...onboardingDebug, defaultVia: (connection: unknown) => defaultVia(connectionOf({ connection } as never)) };
    // A toast put up by hand (`kit/Toast.tsx`): the tests raise one over an open modal.
    const toast = async (...a: unknown[]) => (await import("./kit/Toast")).toast(...(a as [string]));
    // Every toast taken down (an answer's undo, say), for screenshots of what sits under them.
    const toasts = { dismissAll: async () => (await import("./kit/Toast")).dismissAllToasts() };
    // A recording put up by hand (`dictation/record.ts`): a composer's mic shown starting, recording (with a stand-in
    // voice, the same at every run) or transcribing, and its words given to it, for the screenshots and the tests.
    const dictation = {
      stage: async (phase: string | null, opts: { who?: string; since?: number; text?: string; said?: string; levels?: "demo" | null } = {}) => {
        const r = await import("./dictation/record");
        if (opts.levels !== undefined) r.standInLevels(opts.levels);
        const who = opts.who ?? document.querySelector<HTMLElement>("form.comp [data-mic]")?.dataset.mic ?? null;
        return r.stage(phase as never, who, { since: opts.since, text: opts.text, said: opts.said });
      },
      levels: async (levels: "demo" | null) => (await import("./dictation/record")).standInLevels(levels),
      // A staged recording's detached handle answered as the hub would (the newest waiting, or `id`'s): the words, a
      // refusal, nothing heard (waves/active #50045).
      settle: async (heard: { ok: boolean; text?: string; error?: string; needs_setup?: boolean; cleanup_warning?: string }, id?: string) => (await import("./dictation/record")).settleStaged(heard, id),
      // The Send pill over a recording's tick put up by hand: shown, armed, or taken down.
      swipe: async (s: "revealed" | "armed" | null) => (await import("./dictation/VoiceComposerBar")).stageSwipe(s),
    };
    // An integration's sign-in sheet opened by hand (`settings/integrations/launch.ts`), as a thread's card opens it
    // (`remote`: from a thread on another machine), for the screenshots of states a card alone cannot reach.
    const integrations = { openSetup: async (r: unknown) => (await import("./settings/integrations/launch")).openSetup(r as never) };
    // The ways this device keeps to its hub (`pill.hub` version 2): read, and changed as Settings changes them.
    const hub = { config: hubConfig, change: changeHub, edit: editHub };
    // The In-app chat with a stand-in channel and conversation (`chat/inAppData.ts`), for the screenshots and the tests.
    // Its pill.link cards on stand-ins too (`chat/cardsData.ts`): the cards, the member's Share and Revoke applied to them,
    // and what a mini-app posted.
    const inApp = {
      standIn: async (s: unknown) => (await import("./chat/inAppData")).standIn(s as never),
      cards: async (s: unknown) => (await import("./chat/cardsData")).standInCards(s as never),
      cardActions: async () => (await import("./chat/cardsData")).standInActions(),
    };
    // Which way the last move went, and the app's one Back (Wave N9b's transitions), for the tests.
    const nav = { back, transition: navTransition };
    // The line said opened again by hand (the engine's `sayLineOpen`): what a reconnect asks again, asked, for the tests;
    // and the copy said caught up on it (`sayCaughtUp`), what follows a reconnect's catch-up; and the hub said switched
    // under the page (`shell/hubSwitch.ts`), what an engine started on another hub says.
    const line = { open: () => the().sayLineOpen(), caughtUp: () => the().sayCaughtUp(), hubSwitched: async () => (await import("./shell/hubSwitch")).hubSwitched() };
    (window as unknown as { __pill: unknown }).__pill = { go, nav, marks, warm, the, openSystem, showUpdate, showUpdating, showSync, openWhatsNew, closeWhatsNew, whatsNew, update: { minAway: setMinAway }, assistant, canvas, drafts, fleet, sandboxJobs, briefs, onboarding, toast, toasts, dictation, integrations, hub, inApp, line };
  }
}

/**
 * The boot loader `index.html` shows until the app is drawn, put back (at once, with its words) while the app starts
 * after a sign-in: `mount` takes it down as the app is drawn.
 */
function showBoot(): void {
  const root = document.getElementById("root");
  if (!root) return;
  const boot = document.createElement("div");
  boot.className = "boot now";
  boot.setAttribute("role", "status");
  boot.append(document.createElement("i"), Object.assign(document.createElement("b"), { textContent: "Connecting…" }));
  root.replaceChildren(boot);
}

/**
 * The app could not start after the boot loader went up (its copy would not open, its worker would not load): the
 * page loads again, once, from what is kept; a second failure within a minute says so with a Reload, never a
 * "Connecting…" that waits for good.
 */
const BOOT_RELOADED = "pill.boot-reload";
function bootFailed(e: unknown): void {
  console.error("Pill could not start", e);
  let last = 0;
  try {
    last = Number(sessionStorage.getItem(BOOT_RELOADED) ?? 0);
    if (Date.now() - last >= 60_000) {
      sessionStorage.setItem(BOOT_RELOADED, String(Date.now()));
      location.reload();
      return;
    }
  } catch {
    /* no session storage: said below, with no reload in a loop */
  }
  const root = document.getElementById("root");
  if (!root) return;
  const boot = document.createElement("div");
  boot.className = "boot now failed";
  boot.setAttribute("role", "alert");
  const again = Object.assign(document.createElement("button"), { type: "button", textContent: "Reload" });
  again.addEventListener("click", () => location.reload());
  boot.append(Object.assign(document.createElement("b"), { textContent: "Pill couldn't start" }), again);
  root.replaceChildren(boot);
}

/** The host (and port) of an address, as the sign-in page's field holds one: null when it is not one. */
function hostOf(at: string): string | null {
  try {
    return new URL(at).host || null;
  } catch {
    return null;
  }
}

/** The page's root, emptied of the boot loader `index.html` shows until the app is drawn: `render` adds to what is there. */
function mount(): HTMLElement {
  const root = document.getElementById("root")!;
  root.replaceChildren();
  return root;
}

function debugHooks(): boolean {
  return import.meta.env.DEV || import.meta.env.MODE === "test" || (globalThis as { __PILL_TEST__?: unknown }).__PILL_TEST__ === true;
}

// Whatever `main` throws (a kept config, a native call, a chunk that would not load) says so, never "Connecting…" for good.
// This module and every one it imports evaluated: from here, what fails is `bootFailed`'s, not the boot loader's guard's
// (`public/boot-guard.js`, which covers a module that throws as it is evaluated, or a script that would not load).
(window as { __pillBootGuard?: { off(): void } }).__pillBootGuard?.off();
void main().catch(bootFailed);
