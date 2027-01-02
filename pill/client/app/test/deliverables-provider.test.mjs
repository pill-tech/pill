// DL-4: a cloud provider's document in the Deliverable Surface. The link allowlist (`providerUrl.ts`) in Node with no
// page: only Google Docs, Sheets and Slides addresses rebuilt from their id are ever framed, Notion and Figma are
// named and opened, anything else fails closed. Then the provider's row, live frame, honest panel and card badge
// rendered on the server through the app's own Vite and Solid: the Synced copy ▾ / Live view ▾ switcher, Pull latest (Read-only
// pulls too), Push only once there are edits made in Pill and on only when the hub says they can go (DL-4B, its reason
// the tooltip when off), Conflict as a one-press Pull latest, one quiet row that never wraps (ghost actions, one primary,
// Open never underlined), words only (no mid-dots), and the frame sandboxed, sending no referrer, at its rebuilt address.
// Bytes of a provider's copy held on this device are tagged and swept with it.

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { load } from "./ts.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src/deliverables");

const url = await load("deliverables/providerUrl");
const held = await load("deliverables/localBytes");

const ID = "1AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_abcd";
const NOTION = "0123456789abcdef0123456789abcdef";

// ----------------------------------------------------------------------------------------------- the allowlist

describe("provider links", () => {
  test("Google Docs, Sheets and Slides links are read to their id and rebuilt without their tails", () => {
    for (const [link, kind, word, product] of [
      [`https://docs.google.com/document/d/${ID}/edit?usp=sharing#heading=h.1`, "document", "document", "Google Docs"],
      [`https://docs.google.com/spreadsheets/d/${ID}/edit#gid=0`, "spreadsheet", "spreadsheets", "Google Sheets"],
      [`https://docs.google.com/presentation/d/${ID}/preview`, "presentation", "presentation", "Google Slides"],
      [`https://docs.google.com/u/1/document/d/${ID}/view`, "document", "document", "Google Docs"],
    ]) {
      const d = url.parseProviderUrl(link);
      assert.ok(d, link);
      assert.equal(d.provider, "google_workspace");
      assert.equal(d.kind, kind);
      assert.equal(d.productName, product);
      assert.equal(d.externalId, ID);
      assert.equal(d.openUrl, `https://docs.google.com/${word}/d/${ID}/edit`);
      assert.equal(d.embedUrl, `https://docs.google.com/${word}/d/${ID}/edit?rm=minimal`);
      assert.equal(d.previewUrl, `https://docs.google.com/${word}/d/${ID}/preview`);
      assert.ok(url.isFramableProviderUrl(d.embedUrl) && url.isFramableProviderUrl(d.previewUrl));
      assert.equal(d.syncs, true);
    }
  });

  test("anything else is no provider's link, and nothing else is ever framed", () => {
    for (const bad of [
      `http://docs.google.com/document/d/${ID}/edit`,
      `https://docs.google.com.evil.example/document/d/${ID}`,
      `https://evil.example/docs.google.com/document/d/${ID}`,
      `https://user@docs.google.com/document/d/${ID}`,
      `https://docs.google.com:8443/document/d/${ID}`,
      `https://docs.google.com/document/d/e/${ID}/pub`,
      `https://docs.google.com/forms/d/${ID}/edit`,
      `https://docs.google.com/document/d/${ID}%2F..%2Fx/edit`,
      `https://docs.google.com/document/d/short/edit`,
      `javascript:alert(1)//https://docs.google.com/document/d/${ID}`,
      `data:text/html,https://docs.google.com/document/d/${ID}`,
      `https://docs.google.com/document/d/${ID}\t/edit`,
      `https://docs.google.com/document/d/${ID}​/edit`,
      " https://docs.google.com/document/d/x",
      "",
      null,
      42,
    ]) {
      assert.equal(url.parseProviderUrl(bad), null, String(bad));
    }
    for (const notFramed of [
      `https://docs.google.com/document/d/${ID}/edit`,
      `https://docs.google.com/document/d/${ID}/edit?rm=minimal&x=1`,
      `https://docs.google.com/document/d/${ID}/edit?rm=minimal#x`,
      `https://www.notion.so/${NOTION}`,
      `https://www.figma.com/design/AbCdEfGhIjKl`,
      `https://docs.google.com.evil.example/document/d/${ID}/preview`,
    ]) {
      assert.equal(url.isFramableProviderUrl(notFramed), false, notFramed);
    }
  });

  test("Notion and Figma are named and opened, never framed", () => {
    const n = url.parseProviderUrl(`https://www.notion.so/acme/Launch-plan-${NOTION}?pvs=4`);
    assert.deepEqual([n.provider, n.externalId, n.openUrl, n.embedUrl, n.syncs], ["notion", NOTION, `https://www.notion.so/${NOTION}`, null, false]);
    const f = url.parseProviderUrl("https://www.figma.com/design/AbCdEfGhIjKlMnOp/Landing?node-id=1-2");
    assert.deepEqual([f.provider, f.externalId, f.openUrl, f.embedUrl], ["figma", "AbCdEfGhIjKlMnOp", "https://www.figma.com/design/AbCdEfGhIjKlMnOp", null]);
    assert.equal(url.parseProviderUrl(`https://notion.so.evil.example/${NOTION}`), null);
  });

  test("a stored link is trusted only when it names the source's own provider and id", () => {
    const source = { kind: "provider", provider: "google_workspace", external_id: ID, url: `https://docs.google.com/document/d/${ID}/edit` };
    assert.equal(url.providerDocOf(source)?.externalId, ID);
    assert.equal(url.providerDocOf({ ...source, external_id: "1OtherOtherOtherOtherOtherOther" }), null);
    assert.equal(url.providerDocOf({ ...source, provider: "notion" }), null);
    assert.equal(url.providerDocOf({ ...source, url: "javascript:alert(1)" }), null);
    assert.equal(url.providerDocOf({ kind: "artifact", attachment: "att_1" }), null);
  });

  test("the mode, the sync word and the panel's words", () => {
    assert.equal(url.initialProviderMode({ snapshot: "kept" }, true), "synced");
    assert.equal(url.initialProviderMode({ snapshot: "none" }, false), "live");
    assert.equal(url.initialProviderMode({ snapshot: "purged" }, true), "live");
    assert.equal(url.initialProviderMode(null, true), "synced");
    const status = (over = {}) => ({ snapshot: "kept", local_changes: false, last_sync: null, ...over });
    assert.equal(url.syncWord(status(), null), "Synced");
    assert.equal(url.syncWord(status({ local_changes: true }), null), "Edited in Pill");
    assert.equal(url.syncWord(status({ snapshot: "none" }), null), "Not pulled");
    assert.equal(url.syncWord(status({ snapshot: "purged" }), null), "Removed");
    assert.equal(url.syncWord(status(), "pull"), "Pulling");
    assert.equal(url.syncWord(status({ local_changes: true }), "push"), "Pushing");
    const conflict = { direction: "push", outcome: "error", at: 1, code: "conflict" };
    assert.equal(url.syncWord(status({ local_changes: true, last_sync: conflict }), null), "Conflict");
    assert.equal(url.syncWord(status({ last_sync: { ...conflict, direction: "pull" } }), null), "Conflict");
    // A copy removed is Removed, whatever the last sync found.
    assert.equal(url.syncWord(status({ snapshot: "purged", last_sync: conflict }), null), "Removed");
    assert.equal(url.isConflict(status({ last_sync: conflict })), true);
    assert.equal(url.isConflict(status({ last_sync: { ...conflict, code: "rate_limited" } })), false);
    assert.equal(url.canPull({ connection: "read_only" }), true);
    assert.equal(url.canPull({ connection: "connected" }), true);
    assert.equal(url.canPull({ connection: "not_connected" }), false);
    assert.equal(url.canPull({ connection: "connected", can_pull: false }), false);
    assert.equal(url.canPull(null), false);
    // Push: the hub's word alone, and why not in a few words (never a sentence).
    const pushable = { connection: "connected", snapshot: "kept", local_changes: true, can_push: true, last_sync: null };
    assert.equal(url.canPush(pushable), true);
    assert.equal(url.canPush({ ...pushable, can_push: false }), false);
    assert.equal(url.canPush({ ...pushable, can_push: undefined }), false);
    assert.equal(url.canPush(null), false);
    assert.equal(url.pushBlockedReason(pushable), null);
    assert.equal(url.pushBlockedReason({ ...pushable, can_push: false, push_blocked_reason: "Whole-file save" }), "Whole-file save");
    assert.equal(url.pushBlockedReason({ ...pushable, can_push: false, connection: "read_only" }), "Read-only grant");
    assert.equal(url.pushBlockedReason({ ...pushable, can_push: false, connection: "not_connected" }), "Not connected");
    assert.equal(url.pushBlockedReason({ ...pushable, can_push: false, local_changes: false }), "No edits in Pill");
    assert.equal(url.pushBlockedReason({ ...pushable, can_push: false, snapshot: "purged" }), "Copy removed");
    assert.equal(url.pushBlockedReason({ ...pushable, can_push: false, last_sync: { direction: "push", outcome: "error", at: 1, code: "conflict" } }), "Changed in Google");
    // The hub may still say can_push in a conflict: Push stays off, and says why.
    const conflicted = { ...pushable, last_sync: { direction: "push", outcome: "error", at: 1, code: "conflict" } };
    assert.equal(url.canPush(conflicted), false);
    assert.equal(url.pushBlockedReason(conflicted), "Changed in Google");
    assert.equal(url.canPush({ can_push: true }), true);
    for (const [code, words] of [
      ["conflict", null],
      ["read_only_scope", "Read-only grant"],
      ["not_connected", "Not connected"],
      ["unsupported", "Can't push these edits"],
      ["push_unverified", "Push unconfirmed: Pull latest"],
      ["provider_unavailable", "Google unavailable"],
      ["not_found", "Not found in Google"],
      ["archived", "Archived"],
    ]) {
      assert.equal(url.pushRefusalWords({ code, message: "a long sentence from the hub." }), words, code);
    }
    for (const reason of [url.pushBlockedReason({ ...pushable, can_push: false, connection: "read_only" }), url.pushBlockedReason({ ...pushable, can_push: false, local_changes: false })]) {
      assert.ok(!/\.$/.test(reason) && reason.split(" ").length <= 4, `a few words, no sentence: ${reason}`);
    }
    const doc = url.parseProviderUrl(`https://docs.google.com/document/d/${ID}/edit`);
    assert.match(url.fallbackWords(doc, null, "blocked").title, /Google Docs can't show here/);
    assert.deepEqual(url.providerRefusal(new Error('{"code":"member_only","message":"only a person"}')), { code: "member_only", message: "only a person" });
    assert.equal(url.providerRefusal(new Error("lost the line")).code, "error");
    assert.match(url.fallbackWords(doc, null, "not_connected").title, /isn't connected/);
    assert.equal(url.fallbackWords(url.parseProviderUrl(`https://www.notion.so/${NOTION}`), null, "link_only").title, "Opens in Notion");
    // A thread's card: two short labels, never a sentence (its head carries Open).
    assert.deepEqual(url.fallbackWords(doc, null, "card"), { title: "Google Docs", body: "Synced copy not pulled" });
    assert.deepEqual(url.fallbackWords(url.parseProviderUrl(`https://www.notion.so/${NOTION}`), null, "card"), { title: "Notion", body: "External link" });
    // The product a card's head says: its link's, else its provider's by the file's media type; nothing for other files.
    assert.equal(url.providerNameOf({ source: { kind: "provider", provider: "google_workspace", external_id: ID, url: `https://docs.google.com/spreadsheets/d/${ID}/edit` } }), "Google Sheets");
    assert.equal(url.providerNameOf({ source: { kind: "provider", provider: "google_workspace", external_id: "x" }, media_type: "application/vnd.openxmlformats-officedocument.presentationml.presentation" }), "Google Slides");
    assert.equal(url.providerNameOf({ source: { kind: "provider", provider: "google_workspace", external_id: "x" } }), "Google Docs");
    assert.equal(url.providerNameOf({ source: { kind: "node", node: "n", path: "/a.xlsx" } }), null);
  });
});

// ----------------------------------------------------------------------------------------------- the sources

describe("provider sources keep the surface's rules", () => {
  const files = ["providerUrl.ts", "adapters/ProviderAdapter.tsx"].map((f) => [f, asEnglish(readFileSync(resolve(SRC, f), "utf8"), { tr: "" })]);
  test("no mid-dots and the locked words", () => {
    for (const [f, text] of files) assert.ok(!text.includes("·"), `${f} holds a mid-dot`);
    const adapter = files[1][1];
    for (const word of ["Synced copy", "Live view", "Pull latest", "Edited in Pill"]) assert.ok(adapter.includes(word) || files[0][1].includes(word), word);
    // Push says Push (and Pushing), never a sentence; Conflict is a word too.
    assert.ok(!adapter.includes("Push to Google"), "no Push to Google");
    for (const word of ["Push", "Pushing", "Conflict"]) assert.ok(adapter.includes(`"${word}"`) || adapter.includes(`>${word}<`) || adapter.includes(word), word);
    // The glossary: never Node, Sidebar page or Needs You in what a person reads.
    for (const banned of [/\bNode\b/, /Sidebar page/, /Needs You/]) assert.ok(!banned.test(adapter.replace(/\/\/.*$/gm, "")), String(banned));
  });
  test("the frame is sandboxed and only ever at a rebuilt address", () => {
    const adapter = files[1][1];
    assert.match(adapter, /sandbox=\{FRAME_SANDBOX\}/);
    assert.match(adapter, /referrerpolicy="no-referrer"/);
    assert.match(adapter, /isFramableProviderUrl\(url\) \? url : null/);
    assert.ok(!/allow-top-navigation/.test(adapter), "the frame never navigates the app away");
  });
  test("the view hands the live frame to the surface and the row to its tool row", () => {
    const view = asEnglish(readFileSync(resolve(SRC, "DeliverableView.tsx"), "utf8"), { tr: "" });
    assert.match(view, /adapter=\{live\(\) \? providerAdapter : undefined\}/);
    assert.match(view, /providerBar=\{/);
    assert.match(view, /deliverables\.provider_status|providerStatus\(/);
    const surface = asEnglish(readFileSync(resolve(SRC, "DeliverableSurface.tsx"), "utf8"), { tr: "" });
    // The row is drawn once (a function, called once), never read three times over.
    assert.match(surface, /<Show when=\{props\.providerBar\}>\{\(bar\) => bar\(\)\(\)\}<\/Show>/);
  });
  test("no focus outlines in the provider's chrome, and 44px on a finger", () => {
    const css = readFileSync(resolve(SRC, "deliverables.css"), "utf8");
    assert.match(css, /:is\(\.dlv-prov-row,\.dlv-prov-panel\) :focus-visible\{outline:0;background-color:var\(--dlv-over,var\(--u-hover\)\);color:var\(--u-text\)\}/);
    // A focused primary is drawn as pointed at: its fill a shade toward the ground, its own ink, no ring.
    assert.match(css, /\.dlv-prov-panel \.dlv-btn\.is-primary:focus-visible\{background-color:color-mix\(in srgb,var\(--u-button\) 88%,var\(--u-ground\)\);color:var\(--u-on-button\)\}/);
    // No ring drawn as a shadow anywhere in the provider's chrome; the loop reads every focus rule there, never none.
    const focusRules = css.match(/\.dlv-prov[^{]*:focus-visible[^{]*\{[^}]*\}/g) ?? [];
    assert.ok(focusRules.length >= 6, `the provider's focus rules read: ${focusRules.length}`);
    for (const rule of focusRules) assert.doesNotMatch(rule, /box-shadow/, rule);
    // The row's leading and blocked buttons (0,3,0, transparent) outweigh the shared step: the row's own focus rules
    // follow them, so Push or Pull leading and the blocked Push still change when the keys reach them.
    const rowFocus = css.indexOf(".dlv-prov-row .dlv-btn:focus-visible{background-color:var(--dlv-over)}");
    const blockedFocus = css.indexOf(".dlv-prov-row .dlv-btn.is-blocked:focus-visible{background-color:var(--dlv-over);color:var(--u-text)}");
    assert.ok(rowFocus > css.indexOf(".dlv-prov-row .dlv-btn.is-primary{"), "the row's focus step follows its leading rule");
    assert.ok(rowFocus > css.indexOf(".dlv-prov-row .dlv-btn.is-blocked{"), "the row's focus step follows its blocked rule");
    assert.ok(blockedFocus > css.indexOf(".dlv-prov-row .dlv-btn.is-blocked:hover{"), "the blocked Push's focus follows its hover");
    assert.match(css, /\.dlv-prov-row \.dlv-prov-conflict:focus-visible\{color:var\(--u-fault\)\}/);
    // Pointed at, the panel's primary keeps its fill and ink (the generic hover's grey step would leave it at ~1.2:1).
    assert.match(css, /\.dlv-prov-panel \.dlv-btn\.is-primary:hover:not\(:disabled\)\{background-color:color-mix\(in srgb,var\(--u-button\) 88%,var\(--u-ground\)\);color:var\(--u-on-button\)\}/);
    // Narrow Conflict hides the blocked Push alone, never the hairline between Pull latest and Open; Pulling is no fault.
    assert.match(css, /\.dlv-prov-row\[data-conflict\] \.dlv-prov-push\{display:none\}/);
    assert.doesNotMatch(css, /\.dlv-prov-push~\.dlv-prov-sep/);
    assert.match(css, /\.dlv-prov-row \.dlv-prov-word\.is-conflict:not\(\.is-busy\)\{color:var\(--u-fault\)/);
    // The panel's Open in … is never underlined either.
    assert.match(css, /\.dlv-prov-panel-actions \.dlv-btn\{text-decoration:none\}/);
    assert.match(css, /\.dlv-prov-panel-actions \.dlv-btn,\.dlv-prov-row \.dlv-btn,\.dlv-prov-row \.dlv-prov-conflict\{min-height:44px\}/);
    for (const rule of css.match(/\.dlv-prov[^{]*\{[^}]*\}/g) ?? []) assert.ok(!/#[0-9a-f]{3,8}\b|rgb\(/i.test(rule), `a colour outside the tokens: ${rule}`);
  });
  test("one quiet row that never wraps: ghost actions, never underlined, one primary, faces 32px inside 44px", () => {
    const css = readFileSync(resolve(SRC, "deliverables.css"), "utf8");
    const rule = (sel) => new RegExp(`(?:^|[}\\s])${sel.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\{([^}]*)\\}`, "m").exec(css)?.[1] ?? "";
    // The row and its cluster hold one line; only the error line (a :has rule of its own) wraps below.
    assert.match(rule(".dlv-row>.dlv-prov-row"), /flex-wrap:nowrap/);
    assert.match(rule(".dlv-prov-actions"), /flex-wrap:nowrap/);
    assert.match(css, /\.dlv-row>\.dlv-prov-row:has\(>\.dlv-prov-error\)\{flex-wrap:wrap/);
    // Every action, Open in … included, is never underlined; at rest a ghost, the primary the kit's button.
    const btn = rule(".dlv-prov-row .dlv-btn");
    assert.match(btn, /text-decoration:none/);
    assert.match(btn, /background-color:transparent/);
    assert.match(btn, /height:28px/);
    // Direction B: the action the state leads with is crisp text in the ink, never the kit's filled slab, in the row.
    const lead = rule(".dlv-prov-row .dlv-btn.is-primary");
    assert.match(lead, /background-color:transparent;color:var\(--u-text\);font-weight:600/);
    assert.doesNotMatch(lead, /--u-button|--u-on-button/);
    // The mode is one inline switcher with no box at rest; open, the pressed pill, a fill alone.
    const mode = rule(".dlv-prov-row .dlv-prov-mode");
    assert.match(mode, /background-color:transparent;box-shadow:none;color:var\(--u-text\)/);
    assert.match(css, /\.dlv-prov-row \.dlv-prov-mode\[aria-expanded=true\]\{background-color:var\(--dlv-on\)\}/);
    // Conflict is the fault's word and glyph, never a box: no ring, no fill.
    // Named under the row (two classes): a screen's `.scr button{color:inherit}` outranks one, and took the fault's ink.
    const conflict = rule(".dlv-prov-row .dlv-prov-conflict");
    assert.doesNotMatch(css, /(^|[},])\s*\.dlv-prov-(conflict|mode)\{/m, "Conflict and the switcher are named under the row, never alone");
    assert.match(conflict, /background-color:transparent;color:var\(--u-fault\);box-shadow:none/);
    assert.doesNotMatch(conflict, /inset 0 0 0 1px/);
    // The row's first and last letters stand on the bar's gutter.
    assert.match(rule(".dlv-row>.dlv-prov-row"), /min-height:32px;padding-block:0;padding-inline:var\(--u-gutter\)/);
    assert.match(rule(".dlv-prov-sep"), /width:1px;height:12px;margin-inline:2px;background-color:var\(--u-rule\)/);
    // The product in the row is a label, never a pill; under 680px of a syncing provider's surface it is not drawn.
    assert.match(rule(".dlv-prov-row>.dlv-prov-badge"), /padding:0;border-radius:0;background-color:transparent/);
    assert.match(css, /@container dlv \(max-width:679px\)\{\s*\.dlv-prov-row\[data-syncs\]>\.dlv-prov-badge\{display:none\}/);
    // Under a finger: a transparent 6px border holds a 32px face inside each 44px target.
    assert.match(css, /\.dlv-prov-row \.dlv-btn\{height:44px;min-height:44px;border:6px solid transparent;[^}]*background-clip:padding-box\}/);
    assert.match(css, /\.dlv-prov-row \.dlv-prov-mode\{height:44px;min-height:44px;[^}]*border:6px solid transparent;[^}]*background-clip:padding-box\}/);
    assert.match(css, /\.dlv-prov-row \.dlv-prov-conflict\{height:44px;min-height:44px;border:6px solid transparent;[^}]*background-clip:padding-box\}/);
    // No rule of the row's sets the background shorthand: it resets background-clip and paints a fill over the
    // transparent border around a finger's face (the chosen segment once bled 6px above and below its track).
    const rowRules = [...css.matchAll(/([^{}]*)\{([^{}]*)\}/g)].filter(([, sel]) => /\.dlv-prov-(row|conflict|mode|actions|word|push|pull|open|lbl|more)\b/.test(sel));
    assert.ok(rowRules.length > 20, `the row's rules were found: ${rowRules.length}`);
    for (const [, sel, body] of rowRules) assert.doesNotMatch(body, /(^|;)\s*background\s*:/, `background shorthand in ${sel.trim()}`);
    // The conflict and a sync under way are never hidden for room; past every step the row scrolls, never clips.
    assert.match(css, /\.dlv-prov-word:not\(\.dlv-prov-conflict,\.is-busy,\.is-conflict\)\{position:absolute/);
    assert.match(css, /\.dlv-row>\.dlv-prov-row:not\(:has\(>\.dlv-prov-error\)\)\{overflow-x:auto;scrollbar-width:none\}/);
  });
  test("the app's CSP frames Google's Docs, Sheets and Slides paths, Browser Use's live view and Run Cloud's viewers, and no other page", () => {
    const front = readFileSync(resolve(APP, "../../crates/hub/src/front.rs"), "utf8");
    const csp = /pub const APP_CSP: &str = "([^"]+)";/.exec(front)[1];
    const frame = /frame-src ([^;]+);/.exec(csp)[1].split(" ");
    assert.equal(/pub const APP_FRAME_SRC: &str = "([^"]+)";/.exec(front)[1], `frame-src ${frame.join(" ")};`);
    assert.deepEqual(frame, ["'self'", "blob:", "https://docs.google.com/document/", "https://docs.google.com/spreadsheets/", "https://docs.google.com/presentation/", "https://live.browser-use.com", "https://*.run.cloud", "https://dashboard.instabox.sh"]);
    // The page says the same list itself, first of all: it is the only policy it has in the iOS and Android apps, which
    // load it from files with no header.
    const index = readFileSync(resolve(APP, "index.html"), "utf8");
    const said = [...index.matchAll(/<meta http-equiv="Content-Security-Policy" content="([^"]*)"/g)];
    assert.deepEqual(said.map((m) => m[1]), [`frame-src ${frame.join(" ")}`]);
    assert.ok(said[0].index < index.search(/<(?:script|link|style|body)\b/), "above everything that loads or runs");
    // The static host keeps its own, stricter one: the live view opens on its panel there.
    const policies = asEnglish(readFileSync(resolve(APP, "public/_headers"), "utf8"), { tr: "" })
      .split("\n")
      .filter((line) => !line.trimStart().startsWith("#") && /content-security-policy:/i.test(line));
    assert.ok(policies.length > 0, "the static host says a policy");
    for (const policy of policies) assert.ok(!policy.includes("docs.google.com"), policy);
    // A live view is framed on every surface: Browser Use's exact origin and Run Cloud's viewer hosts (one label under
    // run.cloud, never the bare domain) on the app's own pages, no other wildcard, and never in the sandbox host page
    // (frame-src 'none'), nor in the page a sign-in comes back to (default-src 'none', and no frame-src over it).
    const [app, ...sandboxed] = policies;
    assert.match(app, /frame-src 'self' blob: https:\/\/live\.browser-use\.com https:\/\/\*\.run\.cloud https:\/\/dashboard\.instabox\.sh;/);
    for (const policy of sandboxed) assert.match(policy, /frame-src 'none';|^\s*Content-Security-Policy: default-src 'none';(?!.*frame-src)/, policy);
    for (const policy of policies) assert.doesNotMatch(policy, /\*\.browser-use\.com|https:\/\/\*(?!\.run\.cloud[ ;])|https:\/\/run\.cloud[ ;]/, policy);
    for (const policy of sandboxed) assert.doesNotMatch(policy, /run\.cloud|instabox/, policy);
  });
  test("a frame this page's policy refuses is told apart from any other violation", async () => {
    const [adapter] = await Promise.resolve([asEnglish(readFileSync(resolve(SRC, "adapters/ProviderAdapter.tsx"), "utf8"), { tr: "" })]);
    assert.match(adapter, /addEventListener\("securitypolicyviolation", onViolation\)/);
    assert.match(adapter, /removeEventListener\("securitypolicyviolation", onViolation\)/);
    // The view says what it frames, and a card, which frames nothing, says so.
    assert.match(adapter, /refusesGoogleFrame\(e as SecurityPolicyViolationEvent, props\.placement === "inline" \? null : src\(\)\)/);
  });
});

// ------------------------------------------------------------------------------------------- rendered on the server

const deliverable = (over = {}) => ({
  id: "del_1",
  scope: "owner",
  name: "Q4 forecast.xlsx",
  media_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
  source: { kind: "provider", provider: "google_workspace", external_id: ID, url: `https://docs.google.com/spreadsheets/d/${ID}/edit` },
  revision_count: 0,
  archived: false,
  created_at: 1,
  updated_at: 1,
  created_by: { kind: "hub" },
  rev: 1,
  created_rev: 1,
  ...over,
});
const status = (over = {}) => ({
  deliverable: "del_1",
  provider: "google_workspace",
  provider_name: "Google Sheets",
  syncs: true,
  connection: "connected",
  connected: true,
  local_changes: false,
  snapshot: "kept",
  last_sync: null,
  hint: "Synced with Google Sheets",
  ...over,
});

describe("the provider's row, frame and panel, rendered", () => {
  let out;
  let src;
  let mod;

  before(async () => {
    const { build } = await import("vite");
    const solid = (await import("@solidjs/vite-plugin")).default;
    src = mkdtempSync(join(here, ".dlv-prov-ssr-src-"));
    out = mkdtempSync(join(APP, "node_modules", ".dlv-prov-ssr-"));
    writeFileSync(join(src, "sync-stub.ts"), "export function read() { return Promise.reject(new Error('no hub in a server render')); }\n");
    const adapterPath = resolve(SRC, "adapters/ProviderAdapter.tsx");
    const surfacePath = resolve(SRC, "DeliverableSurface.tsx");
    writeFileSync(
      join(src, "entry.tsx"),
      `import { renderToString } from "@solidjs/web";
import { DeliverableSurface } from ${JSON.stringify(surfacePath)};
import { ProviderBar, ProviderHostContext, providerAdapter, refusesGoogleFrame } from ${JSON.stringify(adapterPath)};
export { refusesGoogleFrame };
import { parseProviderUrl } from ${JSON.stringify(resolve(SRC, "providerUrl.ts"))};
export function bar(props: any) {
  return renderToString(() => <ProviderBar doc={parseProviderUrl(props.url)} onMode={() => {}} onPull={() => {}} busy={null} canSync={true} mode="synced" {...props} />, { manifest: {} as any });
}
export function barWithPush(props: any) {
  return bar({ onPush: () => {}, ...props });
}
export function surface(props: any, status: any) {
  return renderToString(() => (
    <ProviderHostContext value={{ status: () => status, pull: () => {}, busy: () => null }}>
      <DeliverableSurface adapter={providerAdapter} fileUrl="" theme="dark" me={null} notes={[]} revision={null} {...props} />
    </ProviderHostContext>
  ), { manifest: {} as any });
}
`,
    );
    await build({
      configFile: false,
      root: src,
      logLevel: "warn",
      plugins: [solid()],
      define: { __PILL_APP_VERSION__: JSON.stringify("") },
      resolve: { alias: [{ find: /^\.\.\/\.\.\/sync$/, replacement: join(src, "sync-stub.ts") }, ...SYNC_ALIAS] },
      ssr: { noExternal: [/^@ui-sdk\//] },
      build: { ssr: join(src, "entry.tsx"), outDir: out, emptyOutDir: true, target: "node22", sourcemap: false },
    });
    writeFileSync(join(out, "package.json"), '{"type":"module"}\n');
    const entry = ["entry.mjs", "entry.js"].map((f) => join(out, f)).find((f) => existsSync(f));
    assert.ok(entry, "the server bundle was written");
    mod = await import(pathToFileURL(entry).href);
  });

  after(() => {
    for (const dir of [out, src]) if (dir && existsSync(dir)) rmSync(dir, { recursive: true, force: true });
  });

  const sheetUrl = `https://docs.google.com/spreadsheets/d/${ID}/edit`;
  const text = (html) => html.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ");
  /** The opening tag of the first button whose words begin with `word` (its glyph before them), or null. */
  const button = (html, word) => {
    for (const m of html.matchAll(/(<button\b[^>]*>)([\s\S]*?)<\/button>/g)) if (new RegExp(`^${word}\\b`).test(text(m[2]).trim())) return m[1];
    return null;
  };
  /** The Open link's opening tag and its words. */
  const open = (html) => {
    const m = /(<a\b[^>]*class="dlv-btn dlv-prov-open"[^>]*>)([\s\S]*?)<\/a>/.exec(html);
    return m ? { tag: m[1], words: text(m[2]).trim() } : null;
  };

  test("synced: the product said once, both modes, a ghost Pull latest and Open; no Push with no edits to send", () => {
    const html = mod.barWithPush({ url: sheetUrl, status: status() });
    const t = text(html);
    for (const word of ["Google Sheets", "Synced copy", "Synced", "Pull latest", "Open"]) assert.ok(t.includes(word), `${word}: ${t}`);
    // The mode: one inline switcher saying the mode shown, a menu (as Rev's is), never a segmented track.
    const trigger = button(html, "Synced copy");
    assert.ok(trigger, html);
    assert.match(trigger, /class="dlv-prov-mode"/);
    assert.match(trigger, /aria-label="Show, Synced copy"/);
    assert.match(html, /<use href="#i-down"/);
    assert.doesNotMatch(html, /segmented-control|class="seg /);
    // Synced at rest leads with nothing, so no hairline dangles before the ghost glyphs.
    assert.doesNotMatch(html, /dlv-prov-sep/);
    // Synced at rest is whisper-quiet: no Push at all, no primary, the product named once.
    assert.equal(button(html, "Push"), null);
    assert.doesNotMatch(html, /is-primary/);
    assert.equal(t.split("Google Sheets").length - 1, 1, t);
    assert.match(html, /<div class="dlv-prov-row"[^>]*data-syncs=""/);
    assert.match(html, /<span class="dlv-prov-badge">Google Sheets<\/span>/);
    // Pull latest: a ghost with its glyph, named by its words for when it is the glyph alone.
    const pullTag = button(html, "Pull latest");
    assert.ok(pullTag && !/\sdisabled[\s=>]/.test(pullTag), pullTag);
    assert.match(pullTag, /class="dlv-btn dlv-prov-pull"/);
    assert.match(pullTag, /aria-label="Pull latest"/);
    assert.match(pullTag, /title="Pull latest"/);
    assert.match(html, /<use href="#i-loop"/);
    // Open: says Open (the product is already said), named in full for a screen reader and a tip, never underlined.
    const o = open(html);
    assert.ok(o, html);
    assert.equal(o.words, "Open");
    assert.match(o.tag, /aria-label="Open in Google Sheets"/);
    assert.match(o.tag, /title="Open in Google Sheets"/);
    assert.match(html, /<use href="#i-open"/);
    assert.match(html, new RegExp(`href="https://docs\\.google\\.com/spreadsheets/d/${ID}/edit"[^>]*target="_blank"[^>]*rel="noopener noreferrer"|rel="noopener noreferrer"[^>]*href="https://docs\\.google\\.com/spreadsheets/d/${ID}/edit"`));
    assert.ok(!t.includes("·") && !t.includes("Conflict") && !t.includes("Pushing") && !t.includes("Open in"), t);
    // Glyphs come from the sprite, hidden from assistive tech.
    for (const svg of html.match(/<svg\b[^>]*>/g) ?? []) assert.match(svg, /aria-hidden="true"/);
    // A host that offers no push (a card, a reading host) shows none, edits or not.
    assert.ok(!text(mod.bar({ url: sheetUrl, status: status({ local_changes: true }) })).includes("Push"));
  });

  test("the six states of the row: Synced, Edited (Push on), Whole-file save, Read-only, Conflict, Removed", () => {
    const pushBtn = (html) => button(html, "Push(?:ing)?");
    // Edited in Pill, pushable: Push on, no reason.
    const on = mod.barWithPush({ url: sheetUrl, status: status({ local_changes: true, can_push: true }) });
    assert.ok(text(on).includes("Edited in Pill"));
    assert.ok(pushBtn(on) && !/disabled/.test(pushBtn(on)) && !/title=/.test(pushBtn(on)), pushBtn(on));
    // Push is the one primary; Pull latest and Open stay ghosts.
    assert.match(pushBtn(on), /class="dlv-btn dlv-prov-push is-primary"/);
    assert.match(on, /<use href="#i-upl"/);
    assert.equal((on.match(/is-primary/g) ?? []).length, 1, on);
    // The actions sit together in one cluster at the row's end (#27452 V1): Push, Pull latest, Open.
    const actions = /<div class="dlv-prov-actions">([\s\S]*?)<\/div>/.exec(on)?.[1] ?? "";
    assert.ok(/Push/.test(text(actions)) && /Pull latest/.test(text(actions)) && /aria-label="Open in Google Sheets"/.test(actions), actions);
    assert.doesNotMatch(on, /dlv-prov-gap/);
    // A hairline parts the leading Push from the ghost glyphs after it, and only it.
    assert.equal((on.match(/class="dlv-prov-sep"/g) ?? []).length, 1, on);
    assert.match(actions, /Push<\/span><\/button>(?:<!--[^>]*-->)*<span class="dlv-prov-sep" aria-hidden="true"><\/span>/);
    // Busy pushing: says Pushing, every control waits.
    const busy = mod.barWithPush({ url: sheetUrl, status: status({ local_changes: true, can_push: true }), busy: "push" });
    assert.match(pushBtn(busy), /aria-disabled="true"/);
    assert.ok(text(busy).includes("Pushing"));
    assert.match(button(busy, "Pull latest"), /\sdisabled[\s=>]/);
    // A whole-file save: Push off, the hub's few words its tooltip and its description, never a line of prose.
    const whole = mod.barWithPush({ url: sheetUrl, status: status({ local_changes: true, can_push: false, push_blocked_reason: "Whole-file save" }) });
    assert.match(pushBtn(whole), /aria-disabled="true"/);
    assert.match(pushBtn(whole), /class="dlv-btn dlv-prov-push is-blocked"/);
    assert.doesNotMatch(pushBtn(whole), /\sdisabled[\s=>]/);
    assert.doesNotMatch(whole, /is-primary/);
    assert.match(pushBtn(whole), /title="Whole-file save"/);
    const why = /aria-describedby="(dlv-prov-push-why-\d+)"/.exec(pushBtn(whole))?.[1];
    assert.ok(why, pushBtn(whole));
    assert.match(whole, new RegExp(`<span[^>]*id="${why}"[^>]*hidden[^>]*>Whole-file save</span>|<span[^>]*hidden[^>]*id="${why}"[^>]*>Whole-file save</span>`));
    // Each row its own id: two rows of one deliverable never share one.
    const again = mod.barWithPush({ url: sheetUrl, status: status({ local_changes: true, can_push: false, push_blocked_reason: "Whole-file save" }) });
    assert.notEqual(/aria-describedby="(dlv-prov-push-why-\d+)"/.exec(again)?.[1], why);
    assert.doesNotMatch(whole, /role="alert"/);
    // Read-only: pulls, never pushes.
    const ro = mod.barWithPush({ url: sheetUrl, status: status({ connection: "read_only", connected: false, can_pull: true, local_changes: true, can_push: false, push_blocked_reason: "Read-only grant" }) });
    assert.match(pushBtn(ro), /title="Read-only grant"/);
    assert.doesNotMatch(button(ro, "Pull latest"), /\sdisabled[\s=>]/);
    // Conflict: the word is a button that pulls the latest, and Pull latest leads.
    const conflict = mod.barWithPush({ url: sheetUrl, status: status({ local_changes: true, can_push: false, last_sync: { direction: "push", outcome: "error", at: 1, code: "conflict" } }) });
    assert.match(button(conflict, "Conflict"), /class="dlv-prov-word dlv-prov-conflict"/);
    assert.match(conflict, /<use href="#i-warn"/);
    assert.match(conflict, /aria-label="Conflict: Pull latest"/);
    assert.match(button(conflict, "Pull latest"), /class="dlv-btn dlv-prov-pull is-primary"/);
    // The row says it is in Conflict, so a narrow one lets the blocked Push give way.
    assert.match(conflict, /<div class="dlv-prov-row"[^>]*data-conflict=""/);
    // Pull leads, so the hairline follows Pull (before Open), never the blocked Push.
    assert.equal((conflict.match(/class="dlv-prov-sep"/g) ?? []).length, 1, conflict);
    assert.match(conflict, /<\/span><\/button>(?:<!--[^>]*-->)*<span class="dlv-prov-sep" aria-hidden="true"><\/span>(?:<!--[^>]*-->)*<a class="dlv-btn dlv-prov-open"/);
    assert.match(pushBtn(conflict), /dlv-prov-push is-blocked/);
    assert.match(pushBtn(conflict), /title="Changed in Google"/);
    assert.ok(!text(conflict).includes("Edited in Pill"));
    // As the hub really says it: can_push still true beside the conflict. Pull latest leads alone; Push is off.
    const real = mod.barWithPush({ url: sheetUrl, status: status({ local_changes: true, can_push: true, last_sync: { direction: "push", outcome: "error", at: 1, code: "conflict" } }) });
    assert.equal((real.match(/is-primary/g) ?? []).length, 1, real);
    assert.match(button(real, "Pull latest"), /is-primary/);
    assert.match(pushBtn(real), /dlv-prov-push is-blocked/);
    assert.match(pushBtn(real), /title="Changed in Google"/);
    // The pull that settles it keeps the conflict's layout: Pull still leads, Conflict's place said, nothing pops in.
    const settling = mod.barWithPush({ url: sheetUrl, status: status({ local_changes: true, can_push: true, last_sync: { direction: "push", outcome: "error", at: 1, code: "conflict" } }), busy: "pull" });
    assert.match(settling, /<div class="dlv-prov-row"[^>]*data-conflict=""/);
    assert.match(button(settling, "Pulling"), /is-primary/);
    assert.match(settling, /class="dlv-prov-word is-busy is-conflict"[^>]*>\s*Pulling/);
    // Nothing to pull with (not connected): Conflict is a word, never hidden for room, and the row still lays out for it.
    const stuck = mod.barWithPush({ url: sheetUrl, status: status({ connection: "not_connected", connected: false, can_pull: false, local_changes: true, last_sync: { direction: "push", outcome: "error", at: 1, code: "conflict" } }) });
    assert.match(stuck, /class="dlv-prov-word is-conflict"[^>]*>\s*Conflict/);
    assert.match(stuck, /data-conflict=""/);
    // Removed: no copy, no Push; Pull a copy brings one back.
    const removed = mod.barWithPush({ url: sheetUrl, status: status({ snapshot: "purged", local_changes: true }), mode: "live" });
    assert.equal(pushBtn(removed), null);
    assert.ok(text(removed).includes("Removed") && text(removed).includes("Pull a copy"), text(removed));
    assert.match(button(removed, "Pull a copy"), /class="dlv-btn dlv-prov-pull is-primary"/);
    // Removed shows the live frame: the switcher says Live view.
    assert.match(button(removed, "Live view"), /aria-label="Show, Live view"/);
    for (const html of [on, whole, ro, conflict, removed]) assert.ok(!text(html).includes("·"), text(html));
  });

  test("before the hub's status is read nothing leads; a sync under way is said at any width", () => {
    const unread = mod.barWithPush({ url: sheetUrl, status: null });
    assert.doesNotMatch(unread, /is-primary/);
    assert.doesNotMatch(unread, /data-conflict/);
    const pushing = mod.barWithPush({ url: sheetUrl, status: status({ local_changes: true, can_push: true }), busy: "push" });
    assert.match(pushing, /class="dlv-prov-word is-busy"[^>]*>\s*Pushing/);
    const resting = mod.barWithPush({ url: sheetUrl, status: status() });
    assert.match(resting, /class="dlv-prov-word"[^>]*>\s*Synced/);
  });

  test("edits made in Pill are said; Read-only pulls; nothing connected pulls nothing, said where it is pressed", () => {
    assert.ok(text(mod.bar({ url: sheetUrl, status: status({ local_changes: true }) })).includes("Edited in Pill"));
    const ro = mod.bar({ url: sheetUrl, status: status({ connection: "read_only", connected: false, can_pull: true }) });
    assert.doesNotMatch(button(ro, "Pull latest"), /\sdisabled[\s=>]/);
    const html = mod.bar({ url: sheetUrl, status: status({ connection: "not_connected", connected: false, can_pull: false, snapshot: "none", connection_message: "Google Workspace isn't connected to Pill yet" }), mode: "live" });
    assert.match(button(html, "Pull a copy"), /\sdisabled[\s=>]/);
    assert.match(button(html, "Pull a copy"), /title="Google Workspace isn't connected to Pill yet"/);
    assert.ok(text(html).includes("Not pulled"));
  });

  test("a link-only provider shows its product and Open alone", () => {
    const html = mod.bar({ url: `https://www.notion.so/${NOTION}`, status: status({ provider: "notion", provider_name: "Notion", syncs: false, connection: "link_only", connected: false, snapshot: "none" }) });
    const t = text(html);
    assert.ok(t.includes("Notion") && t.includes("Open in Notion"), t);
    assert.ok(!t.includes("Pull") && !t.includes("Synced copy"), t);
    // No sync: the product and Open in … stay at any width (no data-syncs), and nothing leads.
    assert.equal(open(html)?.words, "Open in Notion");
    assert.doesNotMatch(html, /data-syncs/);
    assert.doesNotMatch(html, /is-primary/);
  });

  test("live view: the sandboxed frame at its rebuilt address, and the way out beneath it", () => {
    const html = mod.surface({ deliverable: deliverable(), placement: "fullpage", providerBadge: "Google Sheets" }, status());
    const frame = /<iframe[^>]*>/.exec(html)?.[0];
    assert.ok(frame, html.slice(0, 2000));
    assert.match(frame, new RegExp(`src="https://docs\\.google\\.com/spreadsheets/d/${ID}/edit\\?rm=minimal"`));
    assert.match(frame, /sandbox="allow-scripts allow-same-origin allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads"/);
    assert.match(frame, /referrerpolicy="no-referrer"/);
    assert.ok(!/allow-top-navigation/.test(frame));
    assert.match(html, /class="dlv-prov-hint"/);
    assert.ok(text(html).includes("Open in Google Sheets"));
    assert.match(html, /<span class="dlv-prov-badge">Google Sheets<\/span>/);
  });

  test("a refused frame is known by its document, or by the Google sign-in page the document sent it to", () => {
    const refuses = (blockedURI, framed, directive = "frame-src") => mod.refusesGoogleFrame({ effectiveDirective: directive, blockedURI }, framed);
    const framed = [
      `https://docs.google.com/spreadsheets/d/${ID}/edit?rm=minimal`,
      `https://docs.google.com/document/d/${ID}/edit?rm=minimal`,
      `https://docs.google.com/presentation/d/${ID}/preview`,
    ];
    // The document itself, whatever this view frames.
    for (const at of [...framed, null, undefined]) assert.equal(refuses("https://docs.google.com", at), true, String(at));
    // A browser names a refused redirect by where it was going: its origin, or the whole address.
    for (const at of framed)
      for (const to of ["https://accounts.google.com", "https://www.google.com", "https://accounts.google.com/v3/signin/identifier?continue=x", "https://www.google.com/accounts/"]) {
        assert.equal(refuses(to, at), true, `${to} from ${at}`);
        assert.equal(refuses(to, at, "child-src"), true, `${to} from ${at}`);
        assert.equal(mod.refusesGoogleFrame({ violatedDirective: "frame-src", blockedURI: to }, at), true, `${to} from ${at}`);
      }
    // With no Google document in the frame, a refused sign-in page is some other frame's.
    for (const at of [null, undefined, "", "https://www.notion.so/x", "https://live.browser-use.com/x", "https://docs.google.com/forms/d/x/edit"])
      for (const to of ["https://accounts.google.com", "https://www.google.com"]) assert.equal(refuses(to, at), false, `${to} from ${at}`);
    // Another host, a lookalike, plain http, or another directive is never it.
    for (const to of ["https://accounts.google.com.evil.example/", "https://www.google.com.evil.example", "https://accounts-google.com", "https://evil.example/https://accounts.google.com", "https://mail.google.com", "https://google.com", "http://accounts.google.com", "inline", "", undefined])
      assert.equal(refuses(to, framed[0]), false, String(to));
    for (const directive of ["img-src", "script-src-elem", "connect-src", "frame-ancestors", ""]) assert.equal(refuses("https://accounts.google.com", framed[0], directive), false, directive);
  });

  test("read-only live view frames the preview; a card frames nothing, floats no badge and draws no button", () => {
    const ro = mod.surface({ deliverable: deliverable(), placement: "panel", readOnly: true }, status());
    assert.match(ro, new RegExp(`src="https://docs\\.google\\.com/spreadsheets/d/${ID}/preview"`));
    const card = mod.surface({ deliverable: deliverable(), placement: "inline", providerBadge: "Google Sheets" }, status());
    assert.doesNotMatch(card, /<iframe/);
    // The product is said in the card's own head (DeliverableCard), never floated over the crop.
    assert.doesNotMatch(card, /dlv-prov-badge-card/);
    // The crop is inert: no Open in … and no Pull drawn in it, only two short labels.
    assert.doesNotMatch(card, /dlv-prov-panel-actions/);
    assert.ok(!text(card).includes("Open in") && !text(card).includes("Pull a copy"), text(card));
    assert.ok(text(card).includes("Google Sheets") && text(card).includes("Synced copy not pulled"), text(card));
    // A link-only provider (Notion) in a card, as a notice's card draws it: the card's two labels, never the link-only
    // panel's Open in Notion and sentence inside the inert crop.
    const notionCard = mod.surface({ deliverable: deliverable({ name: "Launch plan", media_type: "application/vnd.notion.page", source: { kind: "provider", provider: "notion", external_id: NOTION, url: `https://www.notion.so/${NOTION}` } }), placement: "inline" }, status({ provider: "notion", provider_name: "Notion", syncs: false, connection: "link_only", connected: false, snapshot: "none" }));
    assert.match(notionCard, /data-reason="card"/);
    assert.doesNotMatch(notionCard, /<iframe/);
    assert.doesNotMatch(notionCard, /dlv-prov-panel-actions/);
    assert.ok(text(notionCard).includes("Notion") && text(notionCard).includes("External link"), text(notionCard));
    assert.ok(!text(notionCard).includes("Open in Notion") && !text(notionCard).includes("Opens in Notion"), text(notionCard));
    // A card whose link cannot be read, with no status read yet (a notice's card), names the file's own product by its
    // provider and media type, never "its provider".
    const unread = mod.surface({ deliverable: deliverable({ source: { kind: "provider", provider: "google_workspace", external_id: ID, url: "https://example.com/not-a-google-link" } }), placement: "inline" }, null);
    assert.match(unread, /data-reason="card"/);
    assert.ok(text(unread).includes("Google Sheets") && !text(unread).includes("its provider"), text(unread));
    assert.doesNotMatch(unread, /dlv-prov-panel-actions|<iframe/);
  });

  test("a source whose link names another document, or a link-only provider, is never framed", () => {
    const forged = mod.surface({ deliverable: deliverable({ source: { kind: "provider", provider: "google_workspace", external_id: "1SomethingElseSomethingElse12", url: `https://docs.google.com/spreadsheets/d/${ID}/edit` } }), placement: "fullpage" }, status());
    assert.doesNotMatch(forged, /<iframe/);
    const notion = mod.surface({ deliverable: deliverable({ name: "Launch plan", media_type: "application/vnd.notion.page", source: { kind: "provider", provider: "notion", external_id: NOTION, url: `https://www.notion.so/${NOTION}` } }), placement: "fullpage" }, status({ syncs: false }));
    assert.doesNotMatch(notion, /<iframe/);
    assert.ok(text(notion).includes("Opens in Notion"));
  });
});

// ----------------------------------------------------------------------------------------- a thread's provider cards

describe("a provider's file in a thread's card and a notice's", () => {
  const card = asEnglish(readFileSync(resolve(APP, "src/thread/DeliverableCard.tsx"), "utf8"), { tr: "" });
  const notice = asEnglish(readFileSync(resolve(APP, "src/asks/NoticeView.tsx"), "utf8"), { tr: "" });
  const lineage = readFileSync(resolve(APP, "src/thread/thread-lineage.css"), "utf8");
  const css = readFileSync(resolve(SRC, "deliverables.css"), "utf8");
  const surface = asEnglish(readFileSync(resolve(SRC, "DeliverableSurface.tsx"), "utf8"), { tr: "" });
  test("the product is said in the head as quiet metadata, never a pill floated over the crop", () => {
    assert.doesNotMatch(surface + css, /dlv-prov-badge-card/);
    for (const src of [card, notice]) {
      assert.match(src, /providerNameOf\(/);
      assert.match(src, /<span class="dlc-prov dlv-prov-badge">/);
    }
    // Right after the name, in the head.
    assert.match(card, /<span class="dlc-name">\{props\.deliverable\.name\}<\/span>\s*<Show when=\{providerName\(\)\}>/);
    assert.match(notice, /<span class="dlc-name">\{release\(\) \? releaseCardWord\(loaded\(\)\?\.deliverable \?\? \{\}\) : p\(\)\.name\}<\/span>\s*<Show when=\{providerName\(\)\}>/);
    assert.match(lineage, /\.dlc-head>\.dlc-prov\{[^}]*padding:0;border-radius:0;background-color:transparent;box-shadow:none;color:var\(--u-text-2\)/);
    // A block (the badge's inline-flex would keep a long product from its ellipsis).
    assert.match(lineage, /\.dlc-head>\.dlc-prov\{display:block;/);
    assert.match(lineage, /\.phn \.dlc:not\(\[data-compact\]\):has\(\.dlc-rev\) \.dlc-prov\{display:none\}/);
    // What changed takes only the room left (a basis of 0), so the product is never cut first; a phone draws none.
    assert.match(lineage, /\.dlc-sum\{flex:1 1 0;min-width:0;/);
    assert.match(lineage, /\.phn \.dlc-sum\{display:none\}/);
  });
  test("a provider's file never pulled is one compact row: no crop, opened by a press anywhere, Open pressed once", () => {
    assert.match(card, /const hasCrop = \(\) => release\(\) \|\| \(!spared\(\) && \(props\.deliverable\.source\.kind === "provider" \? Boolean\(props\.deliverable\.head_revision \|\| shownRev\(\)\) : drawn\(\)\)\);/);
    assert.match(card, /data-compact=\{hasCrop\(\) \? undefined : "true"\}/);
    // A press anywhere opens it here; a pop-out click (`takePopoutClick`) is taken first, into a window of its own.
    assert.match(card, /onClick=\{\(e: MouseEvent\) => !hasCrop\(\) && !takePopoutClick\(e, popout\) && open\(false\)\}/);
    assert.match(card, /<Show when=\{hasCrop\(\)\}>\s*\{\/\*[\s\S]*?\*\/\}\s*<div class=\{\["dlc-crop"/);
    assert.match(card, /<Show when=\{!hasCrop\(\)\}>\s*<Ic i=\{glyphFor\(props\.deliverable\.name, props\.deliverable\.media_type, props\.deliverable\.source\)\} class="ic s dlc-ic" \/>/);
    assert.match(card, /e\.stopPropagation\(\);\s*if \(!takePopoutClick\(e, popout\)\) open\(action\(\) === "Compare" \|\| action\(\) === "Review"\)/);
    assert.match(lineage, /\.dlc\[data-compact\]\{background-color:var\(--u-panel\);border-radius:var\(--u-r-panel\);cursor:pointer\}/);
    // The compact row's height is the head's own (40px, 52px under a finger): no rule of its own repeats it.
    assert.match(lineage, /\.dlc-head\{[^}]*min-height:calc\(var\(--u-row\) \+ 8px\)/);
    assert.doesNotMatch(lineage, /\.dlc\[data-compact\] \.dlc-head\{/);
  });
  test("in a card's crop the provider's panel fits it, never past it", () => {
    assert.match(css, /\.dlv\[data-placement=inline\] \.dlv-prov\{min-height:0;height:100%;background-color:var\(--u-panel\)\}/);
    assert.match(css, /\.dlv\[data-placement=inline\] \.dlv-prov-panel\{gap:4px;padding:12px 16px\}/);
    assert.doesNotMatch(css, /\.dlv\[data-placement=inline\] \.dlv-prov\{min-height:220px/);
  });
});

// ------------------------------------------------------------------------------------- bytes held on this device

describe("a provider's copy held on this device goes with it", () => {
  test("held addresses are tagged with their deliverable and provider, and swept by either", () => {
    const a = held.holdLocalFile(new Blob(["a"], { type: "application/zip" }), { name: "a.xlsx", deliverableId: "del_A", provider: "google_workspace" });
    const b = held.holdLocalFile(new Blob(["b"], { type: "application/zip" }), { name: "b.docx" });
    held.tagLocalFile(b, { deliverableId: "del_B", provider: "google_workspace" });
    const svg = held.holdLocalFile(new Blob(["<svg/>"]), { name: "c.svg", deliverableId: "del_A" });
    const plain = held.holdLocalFile(new Blob(["d"], { type: "text/plain" }), { name: "d.txt" });
    assert.deepEqual(held.localFileTag(a), { deliverableId: "del_A", provider: "google_workspace" });
    assert.deepEqual(held.localFileTag(b), { deliverableId: "del_B", provider: "google_workspace" });
    assert.equal(held.localFileTag(plain), null);
    // A tag is never set on an address not held here.
    held.tagLocalFile("blob:nowhere", { deliverableId: "del_A" });
    assert.equal(held.localFileTag("blob:nowhere"), null);

    assert.equal(held.sweepLocalFilesByDeliverable("del_A"), 2);
    assert.equal(held.localFileOf(a), null);
    assert.equal(held.localFileOf(svg), null);
    assert.ok(held.localFileOf(b) && held.localFileOf(plain));
    assert.equal(held.sweepLocalFilesByDeliverable("del_A"), 0);
    assert.equal(held.sweepLocalFilesByDeliverable(null), 0);

    assert.equal(held.sweepLocalFilesByProvider("notion"), 0);
    assert.equal(held.sweepLocalFilesByProvider("google_workspace"), 1);
    assert.equal(held.localFileOf(b), null);
    // An untagged file is no provider's: never swept.
    assert.ok(held.localFileOf(plain));
    held.dropLocalFile(plain);
    assert.equal(held.localFileTag(plain), null);
  });

  test("two views of one deliverable: one going lets go of its own addresses alone, never the other's", () => {
    // Each view drops what it holds (its `held` list) on unmount; a sweep by deliverable is for a purge alone.
    const tag = { deliverableId: "del_TWO", provider: "google_workspace" };
    const panel = [held.holdLocalFile(new Blob(["p"], { type: "application/zip" }), { name: "q.xlsx", ...tag })];
    const card = [held.holdLocalFile(new Blob(["c"], { type: "application/zip" }), { name: "q.xlsx", ...tag }), held.holdLocalFile(new Blob(["before"], { type: "application/zip" }), { name: "q.xlsx", ...tag })];
    for (const u of card.splice(0)) held.dropLocalFile(u); // the inline card scrolls away
    assert.ok(held.localFileOf(panel[0]), "the side panel's copy stays");
    assert.deepEqual(held.localFileTag(panel[0]), tag);
    // Purged: every view's copy of it goes.
    assert.equal(held.sweepLocalFilesByDeliverable("del_TWO"), 1);
    assert.equal(held.localFileOf(panel[0]), null);
  });

  test("the view tags what it holds of a provider's copy, lets go of its own alone, and sweeps it once purged", () => {
    const view = asEnglish(readFileSync(resolve(SRC, "DeliverableView.tsx"), "utf8"), { tr: "" });
    assert.match(view, /tagLocalFile\(a\.url, \{ deliverableId: r\.id, provider: r\.source\.provider \}\)/);
    // Unmount: this view's own addresses alone, never a sweep of every view's.
    // Read from the view itself: the bar standing in, above it in the file, has a cleanup of its own.
    const own = view.slice(view.indexOf("export function DeliverableView("));
    const cleanup = /onCleanup\(\(\) => \{([\s\S]*?)\}\);/.exec(own)?.[1] ?? "";
    assert.match(cleanup, /for \(const u of held\.splice\(0\)\) dropLocalFile\(u\);/);
    assert.doesNotMatch(cleanup, /sweepLocalFiles/);
    // Purged: swept by deliverable; a sign-in that ran out sweeps nothing, the whole provider never on `not_connected`.
    assert.match(view, /s && s\.snapshot === "purged" \? s\.deliverable : ""/);
    assert.match(view, /if \(id\) sweepLocalFilesByDeliverable\(id\);/);
    assert.doesNotMatch(view, /sweepLocalFilesByProvider|not_connected"\) sweep/);
    // Compare's side is held by this view; a download's own local copy is dropped once handed on.
    assert.match(view, /setOther\(\{ revision: base, fileUrl: hold\(a\)\.url \}\)/);
    assert.match(view, /if \(a\.url !== v\?\.address\.url\) dropLocalFile\(a\.url\);/);
    // Push names the version this screen read: the hub refuses one changed since as a conflict.
    assert.match(view, /direction: "push", \.\.\.\(expected \? \{ expected_external_version: expected \} : \{\}\)/);
    assert.match(view, /onPush=\{\(\) => void push\(\)\}/);
  });
});
