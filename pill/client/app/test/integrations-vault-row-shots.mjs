// Pictures of a vault's setup sheet and of a self-hosted server's, for the UI quality gate's Layer 3
// (engineering/ui-quality-gate), in the real app against a real hub, at desktop (1440x900, a mouse), tablet (834x1194,
// a finger) and phone (390x844, a finger), in Ink (dark) and Paper (light):
//
//   openbao, bitwarden                         the sheet's top, and (`-row`) its foot: Unlocks over Runs on
//   forgejo, nextcloud-files, nextcloud-talk   the server's address, asked for once under the guide
//   profile-openbao                            the same words on a signed-in vault's Vault row
//   openbao-again                              a signed-out vault's sheet: Account over the form, whose field has the address
//   openbao-locked                             a locked one's: no form, so a Server row says the address, here a long one
//
// Each is measured too: Unlocks on one line, its name and its value on Runs on's own edges and in its type, as Server's
// and Account's are; no line under the address field; nothing scrolling sideways. A miss is a failure (exit 1).
//
//   CHROME=… node test/integrations-vault-row-shots.mjs [folder]   (default $SHOTS_DIR or /tmp/vault-row-shots)
//   SHOTS_VIEWS=desktop,tablet,phone  SHOTS_BEFORE=1 (the old words and row: pictures alone, nothing asked of them)

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? process.env.SHOTS_DIR ?? "/tmp/vault-row-shots");
mkdirSync(out, { recursive: true });
const before = process.env.SHOTS_BEFORE === "1";
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const missed = [];
const notes = [];
let taken = 0;

const run = (args) => JSON.parse(execFileSync(HUB, args, { stdio: ["ignore", "pipe", "pipe"] }).toString());
const cmd = (hub, name, args, more = []) => run(["cmd", name, J(args), ...more, "--data", hub]);
const rows = (hub, kind) => run(["get", "rows", J({ kind }), "--data", hub]).result.map((r) => r.row);

/** What the sheet draws of the two rows and of the address field. */
const MEASURED = `(() => {
  const sheet = document.querySelector('.u-sheet');
  if (!sheet) return null;
  const words = (e) => { const r = document.createRange(); r.selectNodeContents(e); const b = [...r.getClientRects()]; return { left: Math.round(b[0].left), right: Math.round(Math.max(...b.map((x) => x.right))), lines: new Set(b.map((x) => Math.round(x.top))).size, font: ((s) => [s.fontFamily, s.fontSize, s.fontWeight, s.fontStyle, s.lineHeight, s.letterSpacing].join(" | "))(getComputedStyle(e)), ink: getComputedStyle(e).color, mono: /mono/i.test(getComputedStyle(e).fontFamily) }; };
  const row = (k) => { const r = sheet.querySelector('.um-int-f[data-k="' + k + '"]'); const [n, v] = [r?.querySelector('.um-int-k'), r?.querySelector('.um-int-v')]; const end = r?.lastElementChild; return r ? { says: r.innerText.replace(/\\s+/g, ' ').trim(), name: words(n), value: v ? words(v) : null, code: v?.querySelector('code') ? words(v.querySelector('code')) : null, end: Math.round(end.getBoundingClientRect().right) } : null; };
  const address = [...sheet.querySelectorAll('input')].find((i) => /^https:/.test(i.placeholder));
  const field = address?.closest('.u-field, .um-int-f');
  return { server: row('server'), account: row('account'), unlocks: row('unlocks'), on: row('on'), address: address ? { placeholder: address.placeholder, value: address.value, hint: field?.querySelector('.u-field-h')?.textContent ?? '' } : null, words: sheet.innerText, sideways: document.documentElement.scrollWidth - innerWidth };
})()`;

async function shot(app, name, tag, check) {
  const file = `${name}-${tag}.png`;
  await app.until(`!/Update ready/.test(document.body.innerText)`, 15_000).catch(() => {});
  await wait(450);
  await app.shot(join(out, file));
  taken++;
  if (before) return;
  const m = await app.run(MEASURED);
  const bad = check(m);
  if (m?.sideways > 0) bad.push(`sideways ${m.sideways}px`);
  notes.push(`${file}: ${bad.length ? `FAIL ${bad.join("; ")}` : "ok"}  ${J({ ...m, words: undefined })}`);
  if (bad.length) missed.push(`${file}: ${bad.join("; ")}`);
}

/** What is not as Runs on's row is, of one row over it: its edges, its type and its ink. */
const asRunsOn = (m, k) => {
  const [r, on] = [m?.[k], m?.on];
  if (!r || !on) return [`no ${r ? "Runs on" : k} row`];
  return [
    ...(r.name.left === on.name.left ? [] : [`${k}: its name starts at ${r.name.left}, Runs on's at ${on.name.left}`]),
    ...(Math.abs(r.value.right - on.end) <= 1 ? [] : [`${k}: its value ends at ${r.value.right}, Runs on's at ${on.end}`]),
    ...(r.value.left > r.name.right ? [] : [`${k}: its value runs under its name`]),
    ...(r.name.font === on.name.font && r.name.ink === on.name.ink ? [] : [`${k}: its name is in other type than Runs on's`]),
    ...(on.value && (r.value.font !== on.value.font || r.value.ink !== on.value.ink) ? [`${k}: its value is in other type than Runs on's`] : []),
  ];
};
const vaultRow = (m) => [
  ...asRunsOn(m, "unlocks"),
  ...(m?.unlocks?.says === "Unlocks Each time in Inbox" ? [] : [`it says ${J(m?.unlocks?.says)}`]),
  ...(m?.unlocks?.value.lines === 1 ? [] : [`${m?.unlocks?.value.lines} lines`]),
  ...(/\blease\b/i.test(m?.words ?? "") ? ["it says lease"] : []),
];
/** A vault signed in to before: its account in the same row, and its address said once. */
const known = (account) => (m) => [
  ...vaultRow(m),
  ...asRunsOn(m, "account"),
  ...(m?.account?.says === `Account ${account}` ? [] : [`its account says ${J(m?.account?.says)}`]),
];
/** Signed out: the form's own field has the address, and no row repeats it. */
const again = (server, account) => (m) => [
  ...known(account)(m),
  ...once(m),
  ...(m?.address?.value === server ? [] : [`its address field has ${J(m?.address?.value)}`]),
  ...(m?.server ? [`a Server row repeats it: ${J(m.server.says)}`] : []),
];
/** Locked: no field, so a row has it, in code type and in the ink of the other rows' values. */
const locked = (server, account) => (m) => [
  ...known(account)(m),
  ...asRunsOn(m, "server"),
  ...(m?.server?.says === `Server ${server}` ? [] : [`its server says ${J(m?.server?.says)}`]),
  ...(m?.server?.code?.mono && m.server.code.ink === m.on?.value?.ink ? [] : [`its server's type is ${J(m?.server?.code)}`]),
  ...(m?.address ? ["an address field too"] : []),
];
const once = (m) => [...(m?.address ? [] : ["no address field"]), ...(m?.address?.hint ? [`under the address: ${J(m.address.hint)}`] : [])];

const settings = (app, ...path) => app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path })} }), true)`);

async function sheet(app, integration, again) {
  await app.run(`(() => { for (const b of document.querySelectorAll('.u-sheet .u-sheet-x')) b.click(); return true; })()`);
  await app.until(`!document.querySelector('.u-sheet')`, 5000).catch(() => {});
  await settings(app, integration);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000);
  await wait(300);
  await app.run(`(__pill.integrations.openSetup(${J({ integration, again })}), true)`);
  await app.until(`!!document.querySelector('.u-sheet [data-k="on"]')`, 15_000);
  // What the sheet opened with has the focus: let go, so an empty field shows its example as it is first read.
  await wait(500);
  await app.run(`(document.activeElement?.blur(), true)`);
}

const VIEWS = [["desktop", 1440, 900, false], ["tablet", 834, 1194, true], ["phone", 390, 844, true]].filter(([v]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(v));

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, plugins: true, hover: !finger });
  const at = async (name, does) => {
    try {
      await does();
    } catch (e) {
      // What stood there instead, in words and as a picture.
      const there = await app.run(`document.querySelector('.u-sheet')?.innerText.replace(/\\s+/g, ' ').slice(0, 900) ?? null`).catch(() => null);
      await app.shot(join(out, `missed-${name}.png`)).catch(() => {});
      missed.push(`${name}: ${String(e.message ?? e).slice(0, 300)}; the sheet: ${J(there)}`);
    }
  };
  const open = async (mode) => {
    await app.send("Page.navigate", { url: "about:blank" });
    await wait(300);
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/` });
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
    await wait(400);
  };
  try {
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const [mode, theme] of [["ink", "dark"], ["paper", "light"]]) {
      const tag = `${view}-${theme}`;
      await open(mode);
      for (const id of ["openbao", "bitwarden"])
        await at(`${id}-${tag}`, async () => {
          await sheet(app, id);
          await shot(app, id, tag, id === "openbao" ? once : () => []);
          await app.run(`(document.querySelector('.u-sheet [data-k="on"]').scrollIntoView({ block: 'end' }), true)`);
          await shot(app, `${id}-row`, tag, vaultRow);
        });
      for (const id of ["forgejo", "nextcloud-files", "nextcloud-talk"])
        await at(`${id}-${tag}`, async () => {
          await sheet(app, id);
          await shot(app, id, tag, once);
        });
    }
    await at(`profile-openbao-${view}`, async () => {
      const nodes = rows(app.hub, "node").filter((n) => !n.revoked && !n.sandbox);
      const node = (nodes.find((n) => /studio/i.test(String(n.name))) ?? nodes[0]).id;
      cmd(app.hub, "integration.connect", { integration_id: "openbao", default_node: node });
      cmd(app.hub, "integration.profile_add", { integration_id: "openbao", name: "Work", capability_tier: "standard", node, fields: { address: "https://bao.example.com:8200" } });
      signInSeeded(HUB, app.hub, (p) => p.integration_id === "openbao");
      const p = rows(app.hub, "integration_profile").find((r) => r.integration_id === "openbao");
      cmd(app.hub, "hub.integration_profile_checked", { profile: p.id, auth_state: "locked" }, ["--as-hub"]);
      for (const [mode, theme] of [["ink", "dark"], ["paper", "light"]]) {
        await open(mode);
        await settings(app, "openbao", p.slug);
        await app.until(`!!document.querySelector('.um-int-vault')`, 20_000);
        await app.run(`(document.querySelector('.um-int-vault').scrollIntoView({ block: 'center' }), true)`);
        const says = await app.run(`document.querySelector('.um-int-vault').innerText.replace(/\\s+/g, ' ')`);
        await shot(app, "profile-openbao", `${view}-${theme}`, () => (says.includes("Unlocks each time in Inbox") ? [] : [`the Vault row says ${J(says)}`]));
      }
    });
    // After the profile's page is pictured: these two would be on it.
    await at(`openbao-again-${view}`, async () => {
      const node = rows(app.hub, "integration_connection").find((r) => r.integration_id === "openbao").default_node_id;
      const add = (name, address, account_label, auth_state) => {
        cmd(app.hub, "integration.profile_add", { integration_id: "openbao", name, account_label, capability_tier: "standard", node, fields: { address } });
        const p = rows(app.hub, "integration_profile").find((r) => r.integration_id === "openbao" && r.name === name);
        cmd(app.hub, "hub.integration_profile_checked", { profile: p.id, auth_state }, ["--as-hub"]);
        return { id: p.id, ...(auth_state === "locked" ? { file: "openbao-locked", check: locked(address, account_label) } : { file: "openbao-again", check: again(address, account_label) }) };
      };
      const vaults = [
        add("Platform", "https://bao.example.com:8200", "platform@example.com", "expired"),
        add("Infra", "https://vault.platform.internal.northfield.example.com:8200", "infra@example.com", "locked"),
      ];
      for (const [mode, theme] of [["ink", "dark"], ["paper", "light"]]) {
        await open(mode);
        for (const v of vaults) {
          await sheet(app, "openbao", v.id);
          await shot(app, v.file, `${view}-${theme}`, v.check);
        }
      }
    });
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "notes.txt"), `${notes.join("\n")}\n${missed.join("\n")}\n`);
console.log(notes.join("\n"));
console.log(`shots: ${taken} taken in ${out}`);
if (missed.length) {
  console.log(`shots: not as asked:\n  ${missed.join("\n  ")}`);
  process.exitCode = 1;
}
