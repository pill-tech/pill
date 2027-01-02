// The gated parts of the app (`src/features.ts`): drawn only where the hub said `feat:<id>` in its welcome. The ids are
// the hub's own (`pill/crates/proto/src/features.rs`), held 1:1 here; whether a hub's word is read right, on a Stable
// hub, a Redpill one, one told to by name and one from before features; and each gated place, read as source. The same
// places on a real hub in Chrome: features-live.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { FEATURES_RS, hubTable, saidAt } from "./product-features.mjs";
import { MODEL_STUBS, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const source = (path) => asEnglish(readFileSync(resolve(HERE, "../src", path), "utf8"));

globalThis.__features = { status: null };
const SYNC = "const status = () => globalThis.__features.status;";
const [F, H, OD] = await loadMany(["features", "asks/historyOffered", "asks/outwardDraftOffered"], { "./sync": SYNC });
// Solid's client build: the server's, which node is given, runs no effect.
const { createEffect, createRoot, createSignal, flush } = await import(resolve(dirname(fileURLToPath(import.meta.resolve("solid-js"))), "solid.js"));

/** What a hub that shares every feature of the frames says beside its product features. */
const WIRE = ["catch_up_parts", "app_version", "working_set", "terminal_pty_v1"];

test("a View is named in a message only where the hub both takes a reference to one and offers the part", async () => {
  const [, V] = await loadMany(["features", "attach/viewRef"], { "./sync": SYNC });
  const said = (features) => ((globalThis.__features.status = features && { features }), V.viewRefOffered());
  try {
    assert.equal(said(null), false, "before the first welcome");
    assert.equal(said([...WIRE, ...saidAt("Stable", "Redpill"), "view_ref"]), true, "a Redpill hub");
    assert.equal(said([...WIRE, ...saidAt("Stable"), "view_ref"]), true, "a Stable hub");
    assert.equal(said([...WIRE, ...saidAt("Stable").filter((f) => f !== "feat:view_references"), "view_ref"]), false, "told to leave it out: it takes one and offers none");
    assert.equal(said([...WIRE, ...saidAt("Stable", "Redpill")]), false, "a hub from before a View could be named");
    assert.equal(said([...WIRE, "feat:view_references"]), false, "offered by name, on a hub that takes none");
    assert.equal(said([...WIRE, "view_ref", "feat:view_references"]), true, "told to offer it alone");
  } finally {
    globalThis.__features.status = null;
  }
});

test("an agent is told of a View's sections only by the word a hub that has them says, the hello's and the hub's own", () => {
  const said = (features) => ((globalThis.__features.status = features && { features }), F.viewSectionsOffered());
  try {
    assert.equal(said(null), false, "before the first welcome");
    assert.equal(said([...WIRE, ...saidAt("Stable", "Redpill")]), false, "a hub from before them");
    assert.equal(said([...WIRE, "feat:view_sections"]), false, "no part of the app, with a stage");
    assert.equal(said([...WIRE, "view_sections"]), true);
  } finally {
    globalThis.__features.status = null;
  }
  const frames = readFileSync(resolve(HERE, "../../sync/src/frames.ts"), "utf8");
  assert.ok(frames.includes(`export const VIEW_SECTIONS = "${F.VIEW_SECTIONS_FEATURE}";`));
  assert.match(frames, /export const FEATURES[^\n]*\bVIEW_SECTIONS\b/, "said in the hello: a hub welcomes with what both sides say");
  assert.ok(readFileSync(resolve(HERE, "../../../crates/proto/src/client.rs"), "utf8").includes(`VIEW_SECTIONS_FEATURE: &str = "${F.VIEW_SECTIONS_FEATURE}"`));
  assert.ok(!hubTable().some((f) => f.id === F.VIEW_SECTIONS_FEATURE));
});

test("a hub keeps a Not now on a Connect card only where its welcome says the word, the hello's and the hub's own", () => {
  const said = (features) => ((globalThis.__features.status = features && { features }), F.suggestDismissOffered());
  try {
    assert.equal(said(null), false, "before the first welcome");
    assert.equal(said([...WIRE, "view_sections"]), false, "a hub from before it");
    assert.equal(said([...WIRE, "feat:integration_suggest_dismiss"]), false, "no part of the app, with a stage");
    assert.equal(said([...WIRE, "integration_suggest_dismiss"]), true);
  } finally {
    globalThis.__features.status = null;
  }
  const frames = readFileSync(resolve(HERE, "../../sync/src/frames.ts"), "utf8");
  assert.ok(frames.includes(`export const INTEGRATION_SUGGEST_DISMISS = "${F.INTEGRATION_SUGGEST_DISMISS_FEATURE}";`));
  assert.match(frames, /export const FEATURES[^\n]*\bINTEGRATION_SUGGEST_DISMISS\b/, "said in the hello: a hub welcomes with what both sides say");
  assert.ok(readFileSync(resolve(HERE, "../../../crates/proto/src/client.rs"), "utf8").includes(`INTEGRATION_SUGGEST_DISMISS_FEATURE: &str = "${F.INTEGRATION_SUGGEST_DISMISS_FEATURE}"`));
  assert.ok(!hubTable().some((f) => f.id === F.INTEGRATION_SUGGEST_DISMISS_FEATURE));
});

test("the ids are the hub's own, one for one and in its order", () => {
  const ids = hubTable().map((f) => f.id);
  assert.ok(ids.length > 0);
  assert.deepEqual([...F.PRODUCT_FEATURE_IDS], ids);
  assert.equal(new Set(ids).size, ids.length, "each once");
  assert.equal(F.FEATURE_PREFIX, /pub const FEATURE_PREFIX: &str = "([^"]+)";/.exec(FEATURES_RS)?.[1]);
});

test("the parts said to be on every hub, and those lived with on Redpill, are these; every other part is unfinished", () => {
  const table = hubTable();
  assert.deepEqual(table.filter((f) => f.stage !== "Hidden"), [
    { id: "inbox_history", stage: "Stable" },
    { id: "inbox_row_chooser", stage: "Stable" },
    { id: "background_compaction", stage: "Stable" },
    { id: "view_data_contracts", stage: "Stable" },
    { id: "capsules", stage: "Stable" },
    { id: "sent_folder_machines", stage: "Stable" },
    { id: "macos_native_permissions", stage: "Stable" },
    { id: "sandbox_capacity_limits", stage: "Stable" },
    { id: "owner_sms_policy", stage: "Stable" },
    { id: "preapproval_new_place", stage: "Stable" },
    { id: "folder_access_policy", stage: "Stable" },
    { id: "deliverables_full_list", stage: "Stable" },
    { id: "pill_link_cards", stage: "Redpill" },
    { id: "views_ux_v2", stage: "Stable" },
    { id: "terminal", stage: "Stable" },
    { id: "vault_sync_ui", stage: "Stable" },
    { id: "vault_lease", stage: "Stable" },
    { id: "vault_password", stage: "Stable" },
    { id: "vault_ask_replace_unlock", stage: "Stable" },
    { id: "agent_vault_writes", stage: "Stable" },
    { id: "vault_login_anywhere", stage: "Stable" },
    { id: "disk_retention_ui", stage: "Stable" },
    { id: "spotlight_exclusions_ui", stage: "Stable" },
    { id: "token_efficiency_settings_ui", stage: "Stable" },
    { id: "multimodal_input_controls", stage: "Stable" },
    { id: "provider_model_picker", stage: "Stable" },
    { id: "git_forges_pr_card", stage: "Stable" },
    { id: "integration_code_sign_in", stage: "Stable" },
    { id: "integration_dev_clis_native_login", stage: "Stable" },
    { id: "telegram_in_app_login", stage: "Stable" },
    { id: "integration_profile_import", stage: "Stable" },
    { id: "integration_vdirsyncer", stage: "Stable" },
    { id: "media_renders", stage: "Stable" },
    { id: "outward_email_cal_drafts", stage: "Stable" },
    { id: "integration_subscriptions", stage: "Stable" },
    { id: "integration_mcp_triggers", stage: "Stable" },
    { id: "integration_trigger_routines", stage: "Redpill" },
    { id: "synced_snippets", stage: "Stable" },
    { id: "synced_drafts", stage: "Stable" },
    { id: "composer_superpowers", stage: "Stable" },
    { id: "sent_paste_chips", stage: "Stable" },
    { id: "routines_ux_v2", stage: "Stable" },
    { id: "composer_ux_v2", stage: "Stable" },
    { id: "onboarding_flow", stage: "Stable" },
    { id: "local_signin_adopt", stage: "Stable" },
    { id: "oauth_loopback_capture", stage: "Stable" },
    { id: "settings_search_ask_agent", stage: "Stable" },
    { id: "deliverable_image_compare_slider", stage: "Redpill" },
    { id: "deliverable_thread_stepper", stage: "Stable" },
    { id: "deliverable_archive_browser", stage: "Stable" },
    { id: "appearance_customization", stage: "Stable" },
    { id: "ask_dismiss_attachments", stage: "Stable" },
    { id: "update_controls_v2", stage: "Stable" },
    { id: "notification_channels", stage: "Redpill" },
    { id: "roles_ux_v2", stage: "Stable" },
    { id: "linux_appimage_integration", stage: "Stable" },
    { id: "deliverables_library_v2", stage: "Stable" },
    { id: "discussions_answers_only", stage: "Stable" },
    { id: "docx_track_changes_ui", stage: "Stable" },
    { id: "sidebar_view_badges", stage: "Stable" },
    { id: "integration_remote_browser_calls", stage: "Stable" },
    { id: "device_last_active", stage: "Stable" },
    { id: "cross_project_settings_propose", stage: "Stable" },
    { id: "i18n_chinese", stage: "Stable" },
    { id: "view_references", stage: "Stable" },
    { id: "antigravity_verification", stage: "Stable" },
    { id: "views_kit_3", stage: "Stable" },
    { id: "asks_notices_ux_v2", stage: "Stable" },
    { id: "vault_card_save", stage: "Stable" },
    { id: "sandbox_screens", stage: "Redpill" },
    { id: "desktop_update_control", stage: "Stable" },
    { id: "sandbox_provider_pinned_only", stage: "Stable" },
    { id: "project_overview_v2", stage: "Redpill" },
    { id: "cua_takeover", stage: "Redpill" },
    { id: "machine_resource_usage", stage: "Redpill" },
  ]);
  // What a hub of each track says of cards, and how the app reads it.
  assert.equal(F.hasFeatureIn({ features: [...WIRE, ...saidAt("Stable", "Redpill")] }, "pill_link_cards"), true, "a Redpill hub");
  assert.equal(F.hasFeatureIn({ features: [...WIRE, ...saidAt("Stable")] }, "pill_link_cards"), false, "a Stable hub");
  for (const id of ["terminal", "web_deploy_release", "answered_ask_parts", "integration_mcp_triggers"]) assert.ok(table.some((f) => f.id === id), id);
});

test("a part is on only where the hub said it: never before a welcome, on an older hub, or for another's name", () => {
  for (const status of [null, undefined, {}, { features: null }, { features: [] }, { features: WIRE }]) {
    for (const id of F.PRODUCT_FEATURE_IDS) assert.equal(F.hasFeatureIn(status, id), false, `${id} on ${JSON.stringify(status)}`);
  }
  const said = { features: [...WIRE, "feat:inbox_history", "terminal", "feat:view_data_contracts_v2"] };
  assert.equal(F.hasFeatureIn(said, "inbox_history"), true);
  assert.equal(F.hasFeatureIn(said, "feat:inbox_history"), true, "with its prefix or without");
  assert.equal(F.hasFeatureIn(said, "terminal"), false, "a word with no prefix is a feature of the frames");
  assert.equal(F.hasFeatureIn(said, "view_data_contracts"), false, "the whole id, never the start of one");
  assert.equal(F.hasFeatureIn(said, "background_compaction"), false);
});

test("the second layout of asks and notices is drawn, and asked for, only where it is offered", () => {
  const ON = 'hasFeature("asks_notices_ux_v2")';
  const has = (path, ...parts) => {
    const src = source(path);
    for (const p of parts) assert.ok(src.includes(p), `${path}: ${p}`);
  };
  has("asks/AskView.tsx", `const sideBySide = createMemo(() => pinned() && !page() && ${ON});`, 'data-stage={sideBySide() ? "" : undefined}');
  has("asks/AskPin.tsx", `const tabbed = createMemo(() => pins().length > 1 && ${ON});`, "<Show when={tabbed()}>");
  has("asks/AskCard.tsx", `const shortCard = createMemo(() => !!props.inThread && ${ON});`, "const summed = createMemo(() => shortCard() &&", "<Show when={shortCard() && live() === null}><AskReceipt", '<Show when={shortCard() && a().state !== "withdrawn"}>\n            <AskFiles');
  has("asks/NoticeView.tsx", `const v2 = createMemo(() => ${ON});`, "<Show when={v2()}", 'data-stage={v2() && ');
  has("asks/NoticeDetailSheet.tsx", `const replies = createMemo(() => ${ON} && `);
  // A spend's amount never waits on it.
  assert.match(source("asks/AskCard.tsx"), /<Match when=\{s\(\)\.kind === "spend"\}>\s*<Money amount=/);
});

test("hasFeature reads the line's status as it is now", () => {
  assert.equal(F.hasFeature("inbox_history"), false, "no line yet");
  globalThis.__features.status = { features: [...WIRE, "feat:inbox_history"] };
  assert.equal(F.hasFeature("inbox_history"), true);
  globalThis.__features.status = { features: WIRE };
  assert.equal(F.hasFeature("inbox_history"), false, "moved to a hub that does not say it");
  globalThis.__features.status = null;
});

test("the Terminal is the workspace's owner's alone, as the hub holds it: gone for anyone else, and while who they are is not read yet", async () => {
  const [me, setMe] = createSignal(undefined);
  const [line, setLine] = createSignal(null);
  globalThis.__me = { me, line, asked: [] };
  const [model, , { terminalAway, terminalOffered }, dock] = await loadMany(["model", "features", "terminal/offered", "shell/dock"], {
    ...MODEL_STUBS,
    "./sync": "const status = () => globalThis.__me.line(), useRow = (kind, key) => (globalThis.__me.asked.push([kind, key]), globalThis.__me.me), useRows = () => () => [], useRowsIn = () => ({ rows: () => [], loaded: () => true }), useRowsOf = () => () => [];",
  });
  const at = { kind: "terminal" };
  const now = () => [terminalOffered(), !terminalAway(at), dock.morePlaces().some((p) => p.label === "Terminal")];
  const ALL = [true, true, true];
  const NONE = [false, false, false];
  const set = (fn) => (fn(), flush());
  // The app's own model says who they are (Solid as node is given it: what it reads is read as asked).
  const solid = await import("solid-js");
  solid.createRoot(() => model.makeModel());
  const [kind, key] = globalThis.__me.asked.find(([k]) => k === "member");
  assert.equal(kind, "member");
  assert.equal(key(), null, "no line yet");
  set(() => setLine({ member: "mem_1", features: ["feat:terminal"] }));
  assert.equal(key(), "mem_1", "the member signed in");

  for (const [name, row, want] of [
    ["not read yet", undefined, NONE],
    ["none there", null, NONE],
    ["a member", { role: "member", revoked: false }, NONE],
    ["an owner revoked", { role: "owner", revoked: true }, NONE],
    ["the owner", { role: "owner", revoked: false }, ALL],
    ["the owner, as a row that leaves out what is false", { role: "owner" }, ALL],
  ]) {
    set(() => setMe(row));
    assert.deepEqual(now(), want, name);
    assert.equal(terminalAway({ kind: "files" }), false, name);
  }
  // Theirs only where the hub offers it.
  set(() => setLine({ member: "mem_1", features: [] }));
  assert.deepEqual(now(), NONE, "the owner, on a hub that does not offer it");

  // Followed as it changes, with no reload: read, then taken away, then given back.
  set(() => (setLine({ member: "mem_1", features: ["feat:terminal"] }), setMe(undefined)));
  const seen = [];
  const stop = createRoot((dispose) => {
    createEffect(terminalOffered, (on) => void seen.push(on));
    return dispose;
  });
  flush();
  for (const row of [{ role: "owner" }, { role: "member" }, { role: "owner" }, { role: "owner", revoked: true }]) set(() => setMe(row));
  assert.deepEqual(seen, [false, true, false, true, false]);
  stop();
  delete globalThis.__me;
});

// The desktop app's main window has two models while its Menu Bar is on: `App`'s, and `CompanionSync`'s `Pulse`, which goes
// with the Menu Bar. Each has its own rows, and a model that is gone hears no more of them.
const twoModels = async () => {
  // Solid's client build in the modules too: what they keep in signals is followed, and their effects run.
  const solid = pathToFileURL(resolve(dirname(fileURLToPath(import.meta.resolve("solid-js"))), "solid.js")).href;
  const { "./settings/vaultLock": _real, ...stubs } = MODEL_STUBS;
  const line = { member: "mem_1", features: ["feat:terminal", "feat:vault_password"] };
  globalThis.__two = { line, rows: null };
  const status = "const status = () => globalThis.__two.line;";
  const [model, , { terminalOffered }, { vaultLockOn }] = await loadMany(["model", "features", "terminal/offered", "asks/vaultLocked"], {
    ...stubs,
    "solid-js": `import { createContext, createEffect, createMemo, createSignal, onCleanup, untrack, useContext } from ${JSON.stringify(solid)};`,
    "./sync": `${status} const useRow = () => globalThis.__two.rows.me, useRows = () => () => [], useRowsIn = (kind) => ({ rows: kind === "workspace" ? globalThis.__two.rows.ws : () => [], loaded: () => true }), useRowsOf = () => () => [];`,
    "../sync": `${status} const send = () => ({ answer: Promise.resolve({ ok: true }) }), read = () => Promise.resolve({});`,
  });
  const workspace = (enabled) => (enabled === undefined ? [] : [{ vault_lock: { enabled } }]);
  /** A model mounted on rows of its own: whether the member is the owner, and whether the lock is on (`undefined`: not in yet). */
  const mount = (owner, locked) => {
    const [me, setMe] = createSignal({ role: owner ? "owner" : "member" });
    const [ws, setWs] = createSignal(workspace(locked));
    globalThis.__two.rows = { me, ws };
    const dispose = createRoot((end) => (model.makeModel(), end));
    flush();
    return {
      dispose: () => (dispose(), flush()),
      owner: (is) => (setMe({ role: is ? "owner" : "member" }), flush()),
      locked: (is) => (setWs(workspace(is)), flush()),
    };
  };
  const seen = { terminal: [], vault: [] };
  const watch = () =>
    createRoot((end) => {
      createEffect(terminalOffered, (on, was) => void (on !== was && seen.terminal.push(on)));
      createEffect(vaultLockOn, (on, was) => void (on !== was && seen.vault.push(on)));
      return end;
    });
  const now = () => [terminalOffered(), vaultLockOn()];
  /** What changed for the watchers since last asked (an effect runs again for the same word too). */
  const told = () => [seen.terminal.splice(0), seen.vault.splice(0)];
  return { mount, watch, now, told };
};

test("the Menu Bar turned off: the Terminal and the Vault password follow the app's own model again, read or watched", async () => {
  const { mount, watch, now, told } = await twoModels();
  assert.deepEqual(now(), [true, false], "no model: the hub's word alone, and no lock");
  const app = mount(true, false);
  const pulse = mount(false, true);
  // Watched first while the second model is asked, so it is that one's rows these follow.
  const stop = watch();
  flush();
  assert.deepEqual(now(), [false, true], "the latest model is asked");
  assert.deepEqual(told(), [[false], [true]]);
  pulse.owner(true);
  pulse.locked(false);
  assert.deepEqual(told(), [[true], [false]]);
  pulse.owner(false);
  pulse.locked(true);
  told();

  pulse.dispose();
  assert.deepEqual(now(), [true, false], "the app's own, at once");
  assert.deepEqual(told(), [[true], [false]]);
  for (const is of [false, true, false]) {
    app.owner(is);
    app.locked(!is);
    assert.deepEqual(now(), [is, !is]);
    assert.deepEqual(told(), [[is], [!is]]);
  }
  // The rows of the one that is gone say nothing more, and going twice takes nothing else with it.
  pulse.owner(true);
  pulse.locked(false);
  pulse.dispose();
  assert.deepEqual(now(), [false, true]);
  assert.deepEqual(told(), [[], []]);

  // Turned on and off again.
  const again = mount(true, false);
  assert.deepEqual(told(), [[true], [false]]);
  again.dispose();
  assert.deepEqual(told(), [[false], [true]]);
  stop();
  app.dispose();
  assert.deepEqual(now(), [true, false]);
  delete globalThis.__two;
});

test("two models let go in the other order: the one left is asked, then none", async () => {
  const { mount, watch, now, told } = await twoModels();
  const first = mount(true, false);
  const second = mount(false, true);
  const stop = watch();
  flush();
  told();
  first.dispose();
  assert.deepEqual(now(), [false, true], "the second still says it");
  assert.deepEqual(told(), [[], []], "and nothing that follows it was told otherwise");
  second.owner(true);
  second.locked(false);
  assert.deepEqual(told(), [[true], [false]]);
  second.owner(false);
  second.locked(true);
  told();
  second.dispose();
  second.dispose();
  assert.deepEqual(now(), [true, false], "as before any model");
  assert.deepEqual(told(), [[true], [false]]);
  stop();
  delete globalThis.__two;
});

test("the Menu Bar turned on: a locked vault is not said open while the second model waits for the workspace's row", async () => {
  const { mount, watch, now, told } = await twoModels();
  const app = mount(true, true);
  const stop = watch();
  flush();
  assert.deepEqual(told(), [[true], [true]]);
  const pulse = mount(true, undefined);
  assert.deepEqual(now(), [true, true]);
  assert.deepEqual(told(), [[], []], "no moment with the lock off");
  pulse.locked(true);
  assert.deepEqual(told(), [[], []]);
  // Its own row is in: it is what counts from then on, gone or not.
  pulse.locked(false);
  assert.deepEqual(told(), [[], [false]]);
  pulse.locked(true);
  pulse.locked(undefined);
  assert.deepEqual(told(), [[], [true, false]]);
  pulse.dispose();
  assert.deepEqual(now(), [true, true]);
  stop();
  app.dispose();
  delete globalThis.__two;
});

test("The composer's citations, a finger's button for them and its expanded draft each wait for the hub's word; the rest of it does not", () => {
  const src = source("thread/Composer.tsx");
  assert.match(src, /const uxV2 = createMemo\(\(\) => hasFeature\("composer_ux_v2"\)\);/);
  assert.equal((src.match(/composer_ux_v2"/g) ?? []).length, 1, "asked in one place");
  // Threads, outcomes and tasks: nothing is read, listed or taken without it.
  // And only for the @ list: a `/` list reads none of it.
  assert.match(src, /const citing = createMemo\(\(\) => \(text\(\), uxV2\(\) && listing\(\) && menu\.getMatch\(\)\?\.trigger === "@" && !editing\(\)\)\);/);
  assert.match(src, /usePicksLoaded\(\(\) => \(citing\(\) \? \{ kind: "item"[^\n]* : null\), \["title", "project", "state"\]\);/);
  for (const kind of ["thread", "outcome"]) assert.match(src, new RegExp(`useRowsLoaded\\("${kind}", \\(\\) => \\(citing\\(\\) \\? \\{ kind: "${kind}"[^\n]* : null\\)\\);`), kind);
  assert.match(src, /usePage\("items", \(\) => \(citing\(\) \? \{\} : null\)\);/);
  assert.equal((src.match(/citeGroupsOf\(/g) ?? []).length, 1);
  assert.match(src, /if \(!citeReady\(\)\) return \(citeShown = \[\]\);\s*const groups = citeGroupsOf\([\s\S]{0,700}?const held = heldOrder\(was \?\? \[\], groups\);/);
  assert.match(src, /<Show when=\{uxV2\(\) && touchOnly\(\) && !editing\(\)\}>\s*<button type="button" class="ib comp-at"/);
  // The expanded draft: its two states are read through the word, so a welcome that takes it back closes the box.
  assert.match(src, /const tall = \(\) => uxV2\(\) && longDraft\(\);\s*const expanded = \(\) => uxV2\(\) && opened\(\);/);
  // Measured only with it, and never while the box is opened.
  assert.match(src, /if \(!el \|\| !uxV2\(\) \|\| opened\(\) \|\| !text\(\)\) return;/);
  assert.equal((src.match(/\b(?:longDraft|opened)\(\)/g) ?? []).length, 3, "never read past it");
  assert.equal((src.match(/(?<!-)\buxV2\b/g) ?? []).length, 10, "its own line and eight readers, the @ list's name asking once for each of its two pairs");
});

test("Inbox History's address is the Inbox until a welcome says otherwise, and what reads it follows each welcome", () => {
  const history = { kind: "needs", history: true };
  const [status, setStatus] = createSignal(null);
  Object.defineProperty(globalThis.__features, "status", { configurable: true, get: status });
  try {
    const seen = [];
    const stop = createRoot((dispose) => {
      createEffect(() => H.inboxHistoryActive(history), (on) => void seen.push(on));
      return dispose;
    });
    flush();
    // Mounted before the welcome; then a hub that offers it, one that does not, and the first again.
    for (const features of [[...WIRE, "feat:inbox_history"], WIRE, [...WIRE, "feat:inbox_history"]]) {
      setStatus({ features });
      flush();
    }
    assert.deepEqual(seen, [false, true, false, true]);
    // Any other screen is never History, whatever the hub offers.
    for (const screen of [{ kind: "needs" }, { kind: "needs", ask: "ask_1" }, { kind: "queue" }]) assert.equal(H.inboxHistoryActive(screen), false);
    stop();
  } finally {
    Object.defineProperty(globalThis.__features, "status", { configurable: true, writable: true, value: null });
  }
});

test("Inbox History: its link, its page and search's entry each wait for the hub's word", () => {
  assert.match(source("asks/HistoryLink.tsx"), /return \(\s*<Show when=\{hasFeature\("inbox_history"\)\}>/);
  // The page is mounted in one place, behind the word: without it the address falls to the Inbox's own Match below.
  const app = source("App.tsx");
  assert.equal((app.match(/<InboxHistory\b/g) ?? []).length, 1);
  assert.match(app, /<Match when=\{inboxHistoryActive\(shown\(\)\)\}>\s*<Show[^>]*>\s*\{\(where\) => <InboxHistory project=[^>]*\/>\}\s*<\/Show>\s*<\/Match>\s*<Match when=\{shown\(\)\.kind === "needs"\}>/);
  // Everything else that tells the page from the Inbox asks the same question, never the address alone.
  for (const file of ["App.tsx", "shell/backLabel.ts", "shell/dock.ts", "asks/openAsk.ts"]) {
    const code = source(file).replace(/\/\*[\s\S]*?\*\/|\/\/.*$/gm, "");
    assert.match(code, /inboxHistoryActive\(/, file);
    assert.doesNotMatch(code.replace(/^const drawnAs = .*$/m, ""), /\b(?:s|screen)\.history\b|\)\.history\b/, `${file} reads the address alone`);
  }
  const search = source("search/Search.tsx");
  assert.match(search, /const screenOffered = \(screen: Screen\): boolean => !terminalAway\(screen\) && \(screen\.kind !== "overview" \|\| overviewOffered\(\)\) && \(!\(screen\.kind === "needs" && screen\.history\) \|\| hasFeature\("inbox_history"\)\);/);
  assert.match(search, /screens: SCREENS\.filter\(\(\[, screen\]\) => screenOffered\(screen\)\)\.map\(/, "Go to");
  assert.match(search, /if \(!baseName \|\| !screen \|\| !screenOffered\(screen\)\) return null;/, "Recent");
});

test("an outward draft's card, and Answer in words with it, follow the hub's word: the new one only where the hub sends it", () => {
  for (const [status, on] of [[null, false], [{ features: WIRE }, false], [{ features: [...WIRE, "feat:outward_email_cal_drafts"] }, true], [{ features: ["outward_email_cal_drafts"] }, false]]) {
    globalThis.__features.status = status;
    assert.equal(OD.outwardDraftsOffered(), on, JSON.stringify(status));
  }
  globalThis.__features.status = null;
  const part = source("asks/OutwardDraftPart.tsx");
  assert.match(part, /export function OutwardDraftPart\(props: OutwardDraftPartProps\): JSX\.Element \{\s*return \(\s*<Show when=\{outwardDraftsOffered\(\)\} fallback=\{<OutwardDraftPartLegacy \{\.\.\.props\} \/>\}>\s*<OutwardDraftCard \{\.\.\.props\} \/>\s*<\/Show>/);
  assert.equal((part.match(/<OutwardDraftCard /g) ?? []).length, 1, "drawn in that one place");
  const view = source("asks/AskView.tsx");
  assert.match(view, /trail=\{outwardDraftsOffered\(\) \? inWords\(p\) : undefined\}/);
  assert.match(view, /<Show\s*when=\{outwardDraftsOffered\(\)\}\s*fallback=\{\s*<div class="ask akv-ctl">\s*<div class="pt">\s*<PartControls [^\n]* always=\{false\} words beforeSend=\{\(e, value\) => ownSend\(p\(\), e, value\)\} ensureActive=\{\(value\) => ensureActive\(str\(p\(\)\.id\), value\)\} onSent=\{\(value, going\) => ownSent\(p\(\), value, going\)\} \/>/);
  assert.equal((view.match(/outwardDraftsOffered\(\)/g) ?? []).length, 2, "asked in those two places");
});

test("an answer changed from an Inbox row, by its menu or a digit, waits for the hub's word in the one place both ask", () => {
  const bare = (file) => source(file).replace(/\/\*[\s\S]*?\*\/|\/\/.*$/gm, "");
  assert.match(bare("asks/RowChooser.tsx"), /export const choicesNow = \(ask: Row\): RowChoices \| null => \(hasFeature\("inbox_row_chooser"\) \? rowChoices\(ask, answerOf\(ask\)\) : null\);/);
  for (const file of ["asks/NeedsYou.tsx", "asks/MobileInbox.tsx"]) {
    const code = bare(file);
    assert.match(code, /const choices = createMemo\(\(\) => \(settled\(\) \? null : choicesNow\(a\(\)\)\)\);/, file);
    assert.equal((code.match(/<RowChooser /g) ?? []).length, 1, `${file}: drawn in one place`);
    assert.match(code, /<Show when=\{choices\(\)\}>\s*\{\(c\) => \(\s*<span class="(?:akr|mbi)-chw"[ >]/, `${file}: behind those choices`);
    assert.doesNotMatch(code, /\browChoices\(/, `${file} never reads the answers past the gate`);
  }
  assert.match(bare("asks/NeedsYou.tsx"), /const c = a \? choicesNow\(a\) : null;\s*const o = c\?\.options\[Number\(k\) - 1\];\s*if \(!a \|\| !c \|\| !o \|\| answering\(\)\.has\(picked\)\) return;/, "1 to 9");
});

test("Background auto-compact waits for the hub's word; Code mode does not", () => {
  const page = source("settings/Harnesses.tsx");
  assert.match(page, /const offersBackgroundCompaction = \(known: KnownVersions \| undefined\): boolean =>\s*hasFeature\("background_compaction"\) && known\?\.background_compaction\?\.supported === true;/);
  assert.equal((page.match(/background_compaction\?\.supported/g) ?? []).length, 1, "asked in that one place");
  assert.equal((page.match(/hasFeature\(/g) ?? []).length, 1, "nothing else on the page is gated");
  assert.match(page, /<Show when=\{props\.known\?\.code_mode\?\.supported === true\}>/);
});

test("A vault's unlock per lease: the lease's credential, the Vault row and OpenBao's verify token each wait for the hub's word", () => {
  const bare = (file) => source(file).replace(/\/\*[\s\S]*?\*\/|\/\/.*$/gm, "");
  assert.match(bare("asks/SecretLeasePart.tsx"), /const asking = [^\n]*&& offered\(\);/);
  const detail = bare("settings/integrations/Detail.tsx");
  assert.match(detail, /const vault = \(\) => hasFeature\("vault_lease"\) && isLeaseVault\(props\.entry\)/);
  assert.equal((detail.match(/<VaultRow /g) ?? []).length, 1);
  assert.match(detail, /<Show when=\{vault\(\) && !open\(\)\}>\s*<VaultRow /);
  const profile = bare("settings/integrations/Profile.tsx");
  assert.equal((profile.match(/<VaultRow /g) ?? []).length, 1);
  assert.match(profile, /<Show when=\{hasFeature\("vault_lease"\) && isLeaseVault\(props\.entry\)\}>\s*<VaultRow /);
  const setup = bare("settings/integrations/SetupKinds.tsx");
  assert.match(setup, /const offered = \(\) => hasFeature\("vault_lease"\);/);
  assert.match(setup, /<Show when=\{tokenVault && offered\(\) &&/);
  // Every call that may say a vault rests asks it too, and the wire's own names hold no second word for it.
  assert.match(bare("settings/integrations/Area.tsx"), /perLease = hasFeature\("vault_lease"\)/);
  assert.match(bare("settings/integrations/ThreadSuggestCard.tsx"), /health\(x, k, [^\n]*, hasFeature\("vault_lease"\), machines\.loaded\(\)\)/);
  for (const file of ["asks/SecretLeasePart.tsx", "asks/secretLease.ts", "settings/integrations/Detail.tsx", "settings/integrations/SetupKinds.tsx"]) assert.doesNotMatch(bare(file), /\bVAULT_LEASE\b|vaultLeaseHub/, file);
});

test("A machine's Storage and Disk cleanup wait for the hub's word: mounted in one place, and their commands sent from nowhere else", () => {
  const places = source("settings/Places.tsx");
  assert.match(places, /<Show when=\{hasFeature\("disk_retention_ui"\)\}>\s*<NodeStorage node=\{n\(\)\} online=\{online\(n\(\)\)\} away=\{awayWord\(n\(\)\)\} hubUp=\{hubUp\(\)\} hub=\{n\(\)\.id === localId\(\)\} \/>\s*<\/Show>\s*<Show when=\{hasFeature\("spotlight_exclusions_ui"\) &&/);
  assert.equal((places.match(/<NodeStorage\b/g) ?? []).length, 1, "mounted once");
  assert.doesNotMatch(places, /node\.(?:retention_configure|storage_refresh|gc_run)/, "Places itself sends none of them");
});

test("A Mac's Spotlight waits for the hub's word and is a Mac's alone: mounted in one place, right after Storage, and its commands sent from nowhere else", () => {
  const places = source("settings/Places.tsx");
  assert.match(places, /<\/Show>\s*<Show when=\{hasFeature\("spotlight_exclusions_ui"\) && \/\^mac\/i\.test\(osOf\(\)\)\}>\s*<NodeSpotlight node=\{n\(\)\} online=\{online\(n\(\)\)\} hubUp=\{hubUp\(\)\} \/>\s*<\/Show>\s*<LSection name="Screen and files">/);
  assert.equal((places.match(/<NodeSpotlight\b/g) ?? []).length, 1, "mounted once");
  assert.doesNotMatch(places, /node\.spotlight_(?:configure|refresh)/, "Places itself sends neither");
});

test("Data sources: a View's menu entry, its sheet and its lease each wait for the hub's word", () => {
  const screen = source("views/ViewScreen.tsx");
  assert.match(screen, /const dataSources = createMemo\(\(\) => hasFeature\("view_data_contracts"\)\);/);
  assert.match(screen, /\.\.\.\(dataSources\(\) && v\(\)\.contracts\.length \? \[\{ value: "sources"/);
  assert.match(screen, /<Show when=\{sheet\(\) === "sources" && dataSources\(\)\}>\s*<DataSourcesSheet /);
  assert.equal((screen.match(/contracts\?\.prime\(\)/g) ?? []).length, 1, "the lease is opened ahead in one place");
  assert.match(screen, /if \(untrack\(dataSources\) && untrack\(v\)\.contracts\.length\) contracts\?\.prime\(\);/);
  // The View's own calls (`pill.contract`) too, and the lease held is let go when a welcome takes the word back.
  assert.match(screen, /contractsEnabled: \(\) => untrack\(dataSources\),/);
  assert.match(screen, /createEffect\(dataSources, \(on\) => \{\s*if \(!on\) contracts\?\.drop\(\);\s*else if \(mount\) prime\(\);\s*\}\);/);
});

test("sign-in with a pasted code waits for both the hub's words, and Settings asks in that one place", () => {
  // `sync.ts` cannot read `features.ts` (which reads it): its own words, held to the table and to the frames' feature.
  assert.ok(F.PRODUCT_FEATURE_IDS.includes("integration_code_sign_in"));
  const body = /export function hubTakesSignInCodes\(\): boolean \{\n([\s\S]*?)\n\}/.exec(source("sync.ts"))?.[1];
  assert.ok(body, "hubTakesSignInCodes in sync.ts");
  const takes = (status) => new Function("status", body)(() => status);
  const [CODE, OFFERED] = ["integration_owner_step_input", "feat:integration_code_sign_in"];
  for (const status of [null, {}, { features: null }, { features: [] }, { features: WIRE }]) assert.equal(takes(status), false, JSON.stringify(status));
  assert.equal(takes({ features: [...WIRE, CODE] }), false, "a hub told not to offer the part: it knows the command alone");
  assert.equal(takes({ features: [...WIRE, OFFERED] }), false, "a hub that does not know the command");
  assert.equal(takes({ features: [...WIRE, CODE, "integration_code_sign_in"] }), false, "a word with no prefix is no part's");
  assert.equal(takes({ features: [...WIRE, CODE, OFFERED] }), true);

  const api = source("settings/integrations/api.ts");
  assert.match(api, /const takesCodes = createMemo\(\(\) => hubTakesSignInCodes\(\)\);/);
  assert.match(api, /entries: catalogOf\(BUNDLED_MANIFESTS, m, login, codes, \(feature\) => staged\.split\(" "\)\.includes\(feature\)\)/);
  assert.match(api, /const stagedOffered = createMemo\(\(\) => STAGED_FEATURES\.filter\(\(feature\) => hasFeature\(feature\)\)\.join\(" "\)\);/);
  assert.match(api, /return codes \? ways : ways\.flatMap\(\(m\) => withoutCodeWays\(m\) \?\? \[\]\);/, "the catalog leaves out what has no other way in");
  const kinds = source("settings/integrations/SetupKinds.tsx");
  assert.match(kinds, /if \(!hubTakesSignInCodes\(\) \|\| !f\.check\(\)\) return;/, "and the sheet still sends nothing");
  assert.match(kinds, /const behind = \(\) => !working\(x\) && hubSaidFeatures\(\) && !hubTakesSignInCodes\(\);/);
  for (const [file, code] of [["api.ts", api], ["SetupKinds.tsx", kinds]]) assert.doesNotMatch(code, /["'`](?:integration_owner_step_input|feat:integration_code_sign_in)["'`]\)/, `${file} reads no word of the hub's itself`);
});

test("The Deliverables Library's grid, its toggle and all that opens a file for it wait for the hub's word", () => {
  const page = source("deliverables/DeliverablesIndex.tsx").replace(/\/\*[\s\S]*?\*\/|^\s*\/\/.*$/gm, "");
  assert.equal((page.match(/hasFeature\("deliverables_library_v2"\)/g) ?? []).length, 1, "asked in one place");
  assert.match(page, /const offered = createMemo\(\(\) => hasFeature\("deliverables_library_v2"\)\);\s*const grid = createMemo\(\(\) => offered\(\) && view\(\) === "grid"\);/);
  assert.match(page, /<Show when=\{offered\(\)\}>\s*<SegmentedControl class="u-seg dlx-vw"/);
  assert.equal((page.match(/<Tile /g) ?? []).length, 1);
  assert.match(page, /<Show when=\{grid\(\)\} fallback=\{<Row [^\n]*>\s*<Tile /);
  assert.equal((page.match(/view\(\) === "grid"/g) ?? []).length, 1, "what this device chose is never read without the hub's word");
  // What opens files comes with the first tile, never with the page.
  assert.doesNotMatch(page, /from "\.\/library\/(?:sittings|darkroom)"/);
  assert.equal((page.match(/import\("\.\/library\/sittings"\)\.then/g) ?? []).length, 1);
});

test("A project's Folders section, where a folder is bound to a machine, waits for the hub's word", () => {
  const page = source("settings/ProjectParts.tsx");
  assert.equal((page.match(/<ProjectFolders\b/g) ?? []).length, 1, "drawn in one place");
  assert.match(page, /<Show when=\{hasFeature\("sent_folder_machines"\)\}>\s*<ProjectFolders project=\{props\.project\} \/>\s*<\/Show>/);
});

test("Deliverables: pages, search and Load more over the whole list wait for the hub's word, and for its reading the list so", () => {
  const screen = source("deliverables/DeliverablesIndex.tsx");
  assert.match(screen, /const paged = createMemo\(\(\) => hasFeature\("deliverables_full_list"\) && deliverablesPaged\(\)\);/);
  assert.equal((screen.match(/deliverablesPaged\(\)/g) ?? []).length, 1, "asked in that one place");
  assert.match(source("sync.ts"), /return status\(\)\?\.features\?\.includes\("deliverables_paged"\) === true;/);
});

const SIGNED = "deliverable_signature_status";

test("a Deliverable's signature is said by no hub of its own accord: no e-signature integration can be connected yet", () => {
  assert.equal(hubTable().find((f) => f.id === SIGNED)?.stage, "Hidden");
});

/** The signature hooks on a line of their own: `say` the welcome's features, `hub.asked` each read sent, `hub.answer` its reply. */
async function signatures() {
  const [status, setStatus] = createSignal(null);
  const hub = (globalThis.__signatures = { status, asked: [], answer: async (args) => ({ statuses: args.deliverables.map((deliverable) => ({ deliverable, status: "sent" })) }) });
  hub.read = (name, args) => (hub.asked.push({ name, ...args }), hub.answer(args));
  const solid = pathToFileURL(resolve(dirname(fileURLToPath(import.meta.resolve("solid-js"))), "solid.js")).href;
  const [M] = await loadMany(["deliverables/DeliverableSignatureBadge"], {
    "solid-js": `import { createEffect, createMemo, createSignal } from "${solid}"; const For = null, Show = null;`,
    "@ui-sdk/solid/popover": "const Popover = null, PopoverContent = null, PopoverTrigger = null;",
    "../sync": "const read = (name, args) => globalThis.__signatures.read(name, args);",
    "./sync": "const status = () => globalThis.__signatures.status();",
    "../ui": "const Ic = null, ago = () => '', now = () => Date.now();",
    "../route": "const go = () => {};",
  });
  /** What the hub says next, and everything that follows from it done. */
  const say = async (features) => {
    setStatus(features && { features });
    await settle();
  };
  return { M, hub, say };
}
/** The screen brought up to date, and the reads it sent answered. */
const settle = async () => {
  for (let i = 0; i < 3; i++) {
    flush();
    await new Promise((r) => setImmediate(r));
  }
};

test("a Deliverable's signature: nothing is read before a welcome or where the hub does not offer it, one read for every file where it does, and nothing kept or swept after it is taken back", async (t) => {
  t.mock.timers.enable({ apis: ["setInterval", "Date"], now: 1_800_000_000_000 });
  const { M, hub, say } = await signatures();
  const seen = {};
  const stop = createRoot((dispose) => {
    const many = M.useSignatures(() => ["dlv_a", "dlv_b"]);
    const one = M.useSignature(() => "dlv_c");
    createEffect(() => [...many().keys()], (ids) => void (seen.many = ids));
    createEffect(() => one()?.status ?? null, (word) => void (seen.one = word));
    return dispose;
  });
  const none = { many: [], one: null };
  const all = { many: ["dlv_a", "dlv_b"], one: "sent" };
  const ONE_READ = { name: "deliverables.signature_status", deliverables: ["dlv_a", "dlv_b", "dlv_c"] };
  const sweep = async () => {
    t.mock.timers.tick(30_000);
    await settle();
  };
  await settle();
  assert.deepEqual([seen, hub.asked], [none, []], "before the first welcome");
  await say(WIRE);
  await sweep();
  assert.deepEqual([seen, hub.asked], [none, []], "a hub that does not say it, swept or not");

  await say([...WIRE, `feat:${SIGNED}`]);
  assert.deepEqual([seen, hub.asked.splice(0)], [all, [ONE_READ]], "every file in one read");
  await sweep();
  assert.deepEqual(hub.asked.splice(0), [ONE_READ], "swept while shown");

  // Taken back with a read still out: what was kept goes at once, and that read's answer changes nothing.
  let late;
  hub.answer = () => new Promise((r) => (late = r));
  await sweep();
  assert.equal(hub.asked.splice(0).length, 1);
  await say(WIRE);
  assert.deepEqual(seen, none, "what the last hub said is not shown");
  late({ statuses: [{ deliverable: "dlv_a", status: "signed" }] });
  await sweep();
  await sweep();
  assert.deepEqual([seen, hub.asked, M.signatureStore().held(), M.signatureStore().get("dlv_a")], [none, [], [], undefined], "nothing asked, held or kept");

  // Offered again at once, within the time a read stands: read afresh all the same, and nothing of before shown meanwhile.
  hub.answer = () => new Promise((r) => (late = r));
  await say([...WIRE, `feat:${SIGNED}`]);
  assert.deepEqual([seen, hub.asked.splice(0)], [none, [ONE_READ]]);
  late({ statuses: [{ deliverable: "dlv_c", status: "signed" }] });
  await settle();
  assert.deepEqual(seen, { many: [], one: "signed" });
  hub.answer = async () => ({ statuses: [] });
  await sweep();
  assert.deepEqual(hub.asked.splice(0), [ONE_READ], "and swept again");

  stop();
  await settle();
  await sweep();
  assert.deepEqual(hub.asked, [], "nothing shown, nothing swept");
});

test("a Deliverable's signature: Refresh waits for the hub's word too, and nothing else in the app asks for one", () => {
  const badge = source("deliverables/DeliverableSignatureBadge.tsx");
  assert.match(badge, /const reachable = \(\) => !!props\.onRefresh \|\| hasFeature\("deliverable_signature_status"\);\s*const refreshable = \(\) => reachable\(\) && canRefresh\(/);
  assert.match(badge, /disabled=\{busy\(\) \|\| !refreshable\(\)\}/);
  assert.match(badge, /if \(busy\(\) \|\| !reachable\(\)\) return;\s*setBusy\(true\);/, "before anything is asked");
  assert.match(badge, /sweep = setInterval\(\(\) => \{\s*if \(!hasFeature\("deliverable_signature_status"\)\) \{\s*clearInterval\(sweep\);/);
  assert.equal((badge.match(/read\(SIGNATURE_READ/g) ?? []).length, 1, "the one store's");
  // The read's name is said once in code, and used by the badge's store alone.
  const files = readdirSync(resolve(HERE, "../src"), { recursive: true }).filter((f) => /\.tsx?$/.test(f));
  const asks = files.filter((f) => /SIGNATURE_READ\b|deliverables\.signature_status|createSignatureStore|signatureStore\(/.test(source(f).replace(/\/\*[\s\S]*?\*\/|\/\/.*$/gm, ""))).sort();
  assert.deepEqual(asks, ["deliverables/DeliverableSignatureBadge.tsx", "deliverables/deliverableSignature.ts"]);
});

test("A Settings search handed to an agent waits for the hub's word, on the sidebar's list and the phone's", () => {
  const page = source("settings/Settings.tsx");
  assert.equal((page.match(/onClick=\{askAgent\}|onOpen=\{askAgent\}/g) ?? []).length, 2, "drawn in two places");
  assert.match(page, /<Show when=\{hasFeature\("settings_search_ask_agent"\)\}>\s*<LRows class="us-find-ask">\s*<LRow name=\{askWords\(\)\}/);
  assert.match(page, /<Show when=\{hasFeature\("settings_search_ask_agent"\)\}>\s*<button type="button" class="us-side-row us-side-ask" onClick=\{askAgent\}>/);
});

test("Routines: All projects, Duplicate, the one-shot Test run, the next runs and a form's kept changes each wait for the hub's word; the rest of the redesign does not", () => {
  const bare = (file) => source(file).replace(/\/\*[\s\S]*?\*\/|^\s*\/\/.*$/gm, "");
  const runs = bare("runs/Runs.tsx");
  const acts = bare("runs/RoutineActs.tsx");
  // All projects: with no other project's routine to show, the list is given no choice and Home's alone.
  assert.match(runs, /const others = createMemo\(\(\) => \(hasFeature\("routines_ux_v2"\) && project\(\) == null \? /);
  assert.match(runs, /const listed = \(\) => \(others\(\)\.length && everywhere\(\) \? /);
  assert.match(runs, /everywhere=\{others\(\)\.length \? everywhere\(\) : null\}/);
  assert.match(bare("runs/RoutineList.tsx"), /const scopes = \(\) => props\.everywhere !== null;/);
  // Duplicate: its row and its press ask one rule, which leaves out what the form cannot hold.
  assert.match(acts, /export const copies = \(r: Row\): boolean => hasFeature\("routines_ux_v2"\) && changeable\(r\) && formHolds\(r\);/);
  assert.match(acts, /copies\(r\) \? \[\{ value: "duplicate"/);
  assert.match(acts, /v === "duplicate"\) copies\(r\) && host\.duplicate\(r\)/);
  assert.equal((acts.match(/host\.duplicate\(/g) ?? []).length, 1);
  // Test run: its row, its press and its sheet ask one rule, which leaves out one a running program sets off.
  assert.match(acts, /export const testsOnce = \(r: Row\): boolean => hasFeature\("routines_ux_v2"\) && changeable\(r\) && !watched\(r\);/);
  assert.match(acts, /return r\.state === "on" && \(k === "watch" \|\| k === "integration_trigger"\);/);
  assert.match(acts, /testsOnce\(r\) \? \[\{ value: "test", label: "Test run"/);
  assert.match(acts, /v === "test" && testsOnce\(r\)/);
  assert.match(acts, /const testing = createMemo\(\(\) => props\.asking\?\.what === "test" && testsOnce\(r\(\)\)\);/);
  assert.match(acts, /<TestSheet open=\{testing\(\)\}/);
  assert.equal((acts.match(/testRun\(/g) ?? []).length, 1);
  // The next runs and the daily limit, drawn and worked out in one place.
  assert.equal((runs.match(/<Preview /g) ?? []).length, 1);
  assert.match(runs, /<Show when=\{hasFeature\("routines_ux_v2"\)\}>\s*<Preview /);
  // A form's changes: read back, asked about and kept.
  assert.match(runs, /const keeps = \(\) => hasFeature\("routines_ux_v2"\);/);
  assert.equal((runs.match(/keptForms\.(?:get|set)\(/g) ?? []).length, 2);
  assert.match(runs, /untrack\(keeps\) \? keptForms\.get\(key\) : undefined/);
  assert.match(runs, /if \(untrack\(keeps\) && untrack\(dirty\)\) keptForms\.set\(/);
  assert.match(runs, /const leave = \(\) => \(keeps\(\) && dirty\(\) \? setLeaving\(true\) : finish\(\)\);/);
  // Another hub's forms and list are never this one's, a form still open as the app moves on included.
  assert.match(runs, /onHubSwitch\(\(\) => \{\s*keptFor\+\+;\s*keptForms\.clear\(\);\s*setEverywhere\(false\);\s*\}\);/);
  // Nor are they there again on the same hub, once it has stopped offering them.
  assert.match(runs, /\(\) => !!status\(\)\?\.features && !hasFeature\("routines_ux_v2"\),\s*\(gone\) => \{\s*if \(!gone\) return;\s*keptForms\.clear\(\);\s*setEverywhere\(false\);\s*\}/);
  assert.match(runs, /const hub = keptFor;/);
  assert.match(runs, /if \(hub !== keptFor\) return;\s*if \(untrack\(keeps\)/);
  // Nothing else on these screens asks: the list, a routine's page and its runs are every hub's.
  assert.equal((runs.match(/hasFeature\(/g) ?? []).length, 4);
  assert.equal((acts.match(/hasFeature\(/g) ?? []).length, 2);
  for (const file of ["RoutineList.tsx", "RunLedger.tsx", "RoutineParts.tsx", "SchedulePicker.tsx", "standing.ts", "schedule.ts", "target.ts", "testRun.ts"]) assert.doesNotMatch(source(`runs/${file}`), /hasFeature|routines_ux_v2/, file);
});

test("Answers only: its item in More, the member's choice and the folding each wait for the hub's word", () => {
  const thread = source("thread/Thread.tsx");
  assert.match(thread, /const offersAnswers = createMemo\(\(\) => hasFeature\("discussions_answers_only"\)\);/);
  // Unsaid, the member's row is not read for it, and what is wanted is everything: nothing folds.
  assert.match(thread, /const mine = useRow\("member", \(\) => \(offersAnswers\(\) \? str\(status\(\)\?\.member\) \|\| null : null\)\);/);
  assert.match(thread, /const wantsAnswers = createMemo\(\(\) => offersAnswers\(\) && resolveMemberUiPrefs\(mine\(\) \?\? null\)\.answersOnly\);/);
  assert.match(thread, /<Show when=\{offersAnswers\(\)\}>\s*<MenuCheckboxItem [^>]*value="answers"/);
  assert.equal(thread.match(/value="answers"/g)?.length, 1);
  // A choice closes the menu: a checkbox item stays open unless told, over the thread on a phone with no Escape to press.
  for (const [file, items] of [["thread/Thread.tsx", ["answers", "no-auto-settle"]], ["shell/settle.tsx", ["no-auto-settle"]]]) {
    const ticks = source(file).match(/<MenuCheckboxItem [^>]*/g) ?? [];
    assert.deepEqual(ticks.map((x) => x.match(/value="([^"]+)"/)?.[1]), items, file);
    for (const x of ticks) assert.match(x, / closeOnSelect /, `${file}: ${x}`);
  }
  // Kept for every device by the hub, never on this one alone.
  assert.match(thread, /send\("member\.set_ui_prefs", \{ answers_only: on \}\)/);
  assert.doesNotMatch(thread + source("thread/reading.ts"), /pill\.thread\.answers/);
  // The helpers' rows are read for the folding only while something may fold.
  assert.match(thread, /const helperRows = useRowsOf\("thread", \(\) => \(foldsWork\(\) \?/);
});

test("low-bandwidth mode is said by no hub of its own accord, and everything that draws it asks the one leaf", async () => {
  assert.equal(hubTable().find((f) => f.id === "low_bandwidth_mode").stage, "Hidden");
  const LINE = "const status = () => globalThis.__low.status, lowBandwidthMode = () => globalThis.__low.mode;";
  globalThis.__low = { status: null, mode: "auto" };
  const [, L] = await loadMany(["features", "lowBandwidth"], { "./sync": LINE });
  const held = (status) => ((globalThis.__low.status = status), L.lowBandwidth());
  const said = ["feat:low_bandwidth_mode"];
  assert.equal(held(null), false, "no line yet");
  assert.equal(held({ line: "open", slowLink: true, features: WIRE }), false, "a hub that does not offer it");
  assert.equal(held({ line: "open", slowLink: false, features: said }), false, "a line that is not slow");
  assert.equal(held({ line: "open", slowLink: true, features: said }), true);
  // What is drawn before the hub has said what it offers waits for it, then keeps what it decided.
  const decide = L.decideLowBandwidth();
  globalThis.__low.status = { line: "open", slowLink: true };
  assert.equal(decide(), null, "open, and no welcome yet");
  globalThis.__low.status = { line: "open", slowLink: true, features: said };
  assert.equal(decide(), true);
  globalThis.__low.status = { line: "open", slowLink: false, features: said };
  assert.equal(decide(), true, "never turned into something else as the line changes");
  decide.again();
  assert.equal(decide(), false, "asked anew");
  const away = L.decideLowBandwidth();
  globalThis.__low.status = { line: "offline", slowLink: true };
  assert.equal(away(), false, "no line: nothing waits on a welcome that is not coming");
  globalThis.__low.status = { line: "open", slowLink: true };
  assert.equal(away(), null, "and it is no answer yet: open, it waits for the welcome as any other");
  globalThis.__low.status = { line: "open", slowLink: true, features: said };
  assert.equal(away(), true);
  for (const path of ["settings/DeviceConnections.tsx", "shell/Sidebar.tsx", "shell/HealthPanel.tsx", "md/LocalImage.tsx", "chat/InAppChat.tsx", "asks/ReviewBlocks.tsx", "asks/AskAttached.tsx", "asks/NoticeView.tsx", "thread/DeliverableCard.tsx", "deliverables/DeliverablesIndex.tsx", "thread/LiveSessionPreview.tsx"]) {
    const src = source(path);
    assert.match(src, /from "\.\.\/lowBandwidth"/, path);
    assert.doesNotMatch(src, /slowLink|low_bandwidth_mode/, `${path} reads neither the line nor the hub's word itself`);
  }
});
