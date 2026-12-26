// Pictures, and the live check, of a password manager source kept where its manager does not run (`locality_mismatch`):
// the real app on a real hub (demo/run.mjs), at a computer's 1440x900 with a mouse, a tablet's 834x1194 and a phone's
// 390x844 with a finger, in Ink (dark) and Paper (light). An older version could keep one there; the hub refuses it now,
// so it is written in the workspace's row, then the hub is asked to sync it and says so itself.
//
//   list           Vault: its strip says where KeePassXC syncs, and Move.
//   file           The strip's Move: the machine picked already, and its database there.
//   machine        KeePassXC's own page: Move to a machine.
//   machine-moved  The same page once moved.
//   sources        The Sources tab with Bitwarden kept on a machine.
//   cloud          Bitwarden's page: Move to cloud.
//   cloud-sheet    Its sheet.
//   cloud-moved    The same page once moved.
//
// After each Move the hub's own row is read: it must stand where its manager runs, its hold lifted. Anything found is in
// notes-<device>.json and the script exits 1. Needs the release `pill-hub` and stand-in node, and the built app.
//
//   CHROME=… node test/vault-misplaced-shots.mjs <folder> [desktop|tablet|phone]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";

process.env.PILL_DEMO_HUB_ENV ??= JSON.stringify({ PILL_HUB_FEATURES: "vault_sync_ui" });
const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "vault-misplaced-shots");
const only = process.argv[3] ?? "";
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
].filter((d) => !only || d.name === only);
const MODES = [
  { name: "dark", mode: "ink" },
  { name: "light", mode: "paper" },
];
const LOGINS = [
  ["GITHUB_LOGIN", "GitHub", "sam@northfield.example", "https://github.com"],
  ["FIGMA_LOGIN", "Figma", "sam@northfield.example", "https://www.figma.com"],
  ["HETZNER_LOGIN", "Hetzner", "ops@northfield.example", "https://accounts.hetzner.com"],
];

const SCENES = 8;

const inRecord = (hub, change) => {
  const db = new DatabaseSync(join(hub, "record.db"));
  try {
    db.exec("PRAGMA busy_timeout = 5000");
    change(db);
  } finally {
    db.close();
  }
};
const sourceIn = (hub, id) => rows(hub, "workspace")[0].vault_sources.find((s) => s.id === id);
/** A source added where it may be, then put where an older version could have kept it; the hub, asked to sync it, says why it cannot. */
function misplaced(hub, add, at) {
  const id = J(cmd(hub, "vault.source_add", add)).match(/"(vs_[a-z0-9]+)"/)?.[1];
  if (!id) throw new Error(`${add.provider} was not added`);
  inRecord(hub, (db) => {
    const row = db.prepare("SELECT id, body FROM r_workspace WHERE gone = 0").get();
    const body = JSON.parse(row.body);
    Object.assign(body.vault_sources.find((s) => s.id === id), at);
    db.prepare("UPDATE r_workspace SET body = ? WHERE id = ?").run(J(body), row.id);
  });
  cmd(hub, "vault.source_sync", { id, mode: "both" });
  const { status, locality } = sourceIn(hub, id);
  if (status.last_error_code !== "locality_mismatch" || !status.halted) throw new Error(`the hub says ${J({ status, locality })} of ${add.provider}`);
  return id;
}

let failed = false;
for (const d of DEVICES) {
  const notes = [];
  const screens = [];
  const app = await openApp({ width: d.width, height: d.height, hover: !d.finger, quiet: true });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.width <= 600 });
    if (d.finger) {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    }
    const hub = app.hub;
    const shot = async (scene, sel, says) => {
      if (!(await app.until(`(document.querySelector(${J(sel)})?.textContent ?? "").includes(${J(says)})`, 15_000).then(() => true, () => false))) notes.push(`${scene}: ${sel} does not say ${J(says)}: ${J(await app.run(`document.querySelector(${J(sel)})?.textContent ?? null`))}`);
      for (const m of MODES) {
        await app.run(`(() => { document.documentElement.dataset.mode = ${J(m.mode)}; document.querySelectorAll('.scr').forEach((s) => (s.dataset.mode = ${J(m.mode)})); return true; })()`);
        await app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => r(true))))`);
        await wait(500);
        const file = `${scene}-${d.name}-${m.name}.png`;
        if (await app.run(`document.documentElement.scrollWidth > innerWidth + 1`)) notes.push(`${file}: the page scrolls sideways`);
        if (await app.run(`/locality|mismatch|machine_pool/i.test(document.body.innerText)`)) notes.push(`${file}: a raw code is on the page`);
        if (d.finger && (await app.run(`[...document.querySelectorAll('.vt-move button, .vt-move-b, .vt-strip-b')].some((b) => b.offsetHeight && b.offsetHeight < 44)`))) notes.push(`${file}: a control under 44px`);
        await app.shot(join(out, file));
        screens.push(file);
      }
    };
    const go = (...at) => app.run(`(__pill.go(${J({ project: null, screen: { kind: "settings-page", area: "vault", ...(at.length ? { path: at } : {}) } })}), true)`);
    const press = async (sel) => {
      if (!(await app.until(`!!document.querySelector(${J(sel)})`, 15_000).then(() => true, () => false))) throw new Error(`nothing to press at ${sel}`);
      await app.run(`(document.querySelector(${J(sel)}).click(), true)`);
      await wait(600);
    };
    // Move pressed: the sheet goes once the hub has answered, and says why where it does not.
    const move = async (what) => {
      await press(".vt-move .u-btn.pri");
      const left = await app.until(`!document.querySelector(".vt-move [data-to]")`, 10_000).then(() => true, () => false);
      if (!left) notes.push(`${what}: the sheet is still up 10 s after Move: ${J(await app.run(`document.querySelector(".vt-move")?.innerText ?? null`))}`);
    };
    const stands = async (id, locality) => {
      let s;
      for (const end = Date.now() + 10_000; Date.now() < end; await wait(200)) if ((s = sourceIn(hub, id)).locality === locality) break;
      if (s.locality !== locality || s.status.halted) notes.push(`${id}: the hub keeps ${J({ locality: s.locality, pool: s.machine_pool, status: s.status })}`);
      return s;
    };

    const studio = rows(hub, "node").find((n) => !n.revoked && /studio/i.test(n.name));
    for (const [name, label, username, url] of LOGINS) cmd(hub, "secret.save", { name, kind: "password", label, value: J({ v: 2, kind: "password", username, password: "not-a-real-one", urls: [url] }) });

    const keepass = misplaced(
      hub,
      { provider: "keepassxc", label: "Archive.kdbx", locality: "machine_pool", machine_pool: [studio.id], direction: "pull_only", schedule: { every: "daily" }, credential: "not-a-real-one" },
      { locality: "hub", machine_pool: [], node_settings: {} },
    );
    await go();
    await shot("list", '[data-vault="attention"]', "Only syncs on a machine");
    await press('[data-vault="attention"] .vt-strip-b');
    await shot("file", ".vt-move", "Database on");
    await press(".vt-move .u-sheet-f .u-btn:not(.pri)");
    await go("sources", keepass);
    await shot("machine", ".vt-head", "Move to a machine");
    await press(".vt-move-b");
    const path = "~/Documents/Archive.kdbx";
    await app.run(`(() => { for (const f of document.querySelectorAll(".vt-move .vf-in")) { f.value = ${J(path)}; f.dispatchEvent(new InputEvent("input", { bubbles: true })); } return true; })()`);
    await move("KeePassXC");
    const filed = await stands(keepass, "machine_pool");
    if (!filed.machine_pool.length || filed.machine_pool.some((n) => filed.node_settings?.[n]?.database_path !== path)) notes.push(`KeePassXC moved to ${J({ pool: filed.machine_pool, settings: filed.node_settings })}`);
    await wait(4500);
    await shot("machine-moved", ".vt-head", "Sync now");

    const bitwarden = misplaced(
      hub,
      { provider: "bitwarden", label: "Family Bitwarden", locality: "hub", direction: "pull_only", schedule: { every: "daily" }, settings: { auth: "api_key", server_url: "https://vault.bitwarden.com" }, credential: J({ client_id: "user.demo", client_secret: "demo", master_password: "demo" }) },
      { locality: "machine_pool", machine_pool: [studio.id] },
    );
    await go();
    await press('.vt-tab[data-tab="sources"]');
    await shot("sources", "#vt-results", "Only syncs in the cloud");
    await go("sources", bitwarden);
    await shot("cloud", ".vt-head", "Move to cloud");
    await press(".vt-move-b");
    await shot("cloud-sheet", ".vt-move", "Your hub");
    await move("Bitwarden");
    await stands(bitwarden, "hub");
    await wait(4500);
    await shot("cloud-moved", ".vt-head", "Cloud 24/7");
  } catch (e) {
    notes.push(String(e?.stack ?? e).slice(0, 1500));
    await app.shot(join(out, `error-${d.name}.png`)).catch(() => {});
  } finally {
    await app.close();
  }
  if (screens.length !== SCENES * MODES.length) notes.push(`${screens.length} pictures, not ${SCENES * MODES.length}`);
  writeFileSync(join(out, `notes-${d.name}.json`), J({ notes, screens }, null, 2));
  console.log(notes.length ? `NOTES ${d.name} ${J(notes, null, 2)}` : `${d.name}: ${screens.length} pictures, nothing found`);
  failed ||= notes.length > 0;
}
process.exit(failed ? 1 : 0);
