#!/usr/bin/env node
// A vault its manager opens no more (`share_not_found`), on the real app and a real hub: the hub's own Proton Pass adapter,
// with `pass-cli` itself stood in by a script that lists made-up vaults, less those a file beside it says are lost, each by the
// name that file gives it. What the source's page lists and asks: found by a pull of every vault (`every`, and `one` of a
// single login), named by its filter with another (`filter`) and alone (`only`; `only-change` with Change vaults pressed,
// `only-added` once another name is there), only renamed (`renamed`), and of a long name (`long`), at Desktop (1440x900, mouse), Tablet (834x1194, finger) and Phone (390x844, finger), Dark
// (ink) and Light (paper), each held to layout-lint's floors (its own walk never meets a source in this state). Then each
// is settled by a press, and what the hub keeps is checked; anything wrong fails the run.
//
//   CHROME=… node test/vault-lost-shots.mjs --out /tmp/vault-lost
//   (needs target/release/pill-hub, stand_in_node and a vite build)

import { chmodSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { HOVER_FLAGS } from "./browser.mjs";
import { AUDIT_EXPR, COPY_FLOOR, FLOORS_EXPR, GLOSSARY_FLOOR, UUX_EXPR } from "./layout-lint.mjs";
import { J, cmd, goTo, rows, sleep, vaultApp, vaultAt } from "./vault-password-world.mjs";

const argv = process.argv.slice(2);
const OUT = argv.includes("--out") ? argv[argv.indexOf("--out") + 1] : "/tmp/vault-lost";
const FRAMES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
mkdirSync(OUT, { recursive: true });

const bin = mkdtempSync(join(tmpdir(), "pill-pass-"));
const LOST = join(bin, "lost.json");
const LONG = "Shared household subscriptions and streaming accounts";
let now = { lost: [LONG], renamed: {} };
const say = (change) => writeFileSync(LOST, J((now = { ...now, ...change })));
/** Lost from now on; the long one is there in its own pictures alone. */
const lose = (...names) => say({ lost: [...names, LONG], renamed: {} });
const VAULTS = {
  Work: ["Statuspage", "Typeform", "Zendesk", "PagerDuty"],
  Family: ["Netflix", "Spotify"],
  "Old side project": ["Heroku"],
  [LONG]: ["Disney", "Audible"],
};
writeFileSync(
  join(bin, "pass-cli"),
  `#!${process.execPath}
const VAULTS = ${J(VAULTS)}, { lost, renamed } = JSON.parse(require("fs").readFileSync(${J(LOST)}, "utf8"));
const there = Object.keys(VAULTS).filter((n) => !lost.includes(n));
const id = (n) => n.replace(/\\W/g, "");
const at = process.argv.slice(2);
if (at[0] === "vault" && at[1] === "list") console.log(JSON.stringify({ vaults: there.map((n) => ({ name: renamed[n] ?? n, vault_id: "v" + id(n), share_id: "s" + id(n) })) }));
else if (at[0] === "item" && at[1] === "list") {
  const n = there.find((n) => at.includes("--share-id=s" + id(n)));
  if (!n) (console.error("Error: Error listing items\\n\\nCaused by:\\n    Could not perform operation. Reason: NotExists"), process.exit(1));
  const day = "2026-12-20T09:00:00";
  console.log(JSON.stringify({ folders: [], items: VAULTS[n].map((title) => ({ id: "i" + title, share_id: "s" + id(n), vault_id: "v" + id(n), state: "Active", flags: [], create_time: day, modify_time: day, content: { title, note: "", item_uuid: "u", extra_fields: [], content: { Login: { email: "", username: "alex@example.com", password: "made-up", urls: [], totp_uri: "", passkeys: [], autofill_urls: [{ url: "https://" + title.toLowerCase() + ".com/login", mode: "Default" }] } } } })) }));
} else console.log("ok");
`,
);
chmodSync(join(bin, "pass-cli"), 0o755);
process.env.PATH = `${bin}${delimiter}${process.env.PATH ?? ""}`;

const failed = [];
let taken = 0;
const check = (what, ok, told) => ok || failed.push(`${what}: ${J(told)}`);

async function on(frames) {
  const finger = frames[0].finger;
  lose();
  const app = await vaultApp({ width: frames[0].width, height: frames[0].height, webgl: true, threads: 1, chrome: finger ? FINGER : HOVER_FLAGS });
  try {
    await app.listen();
    // Drawn as the window a person is in: a field pressed is lit, its caret there.
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    cmd(app.hub, "vault.source_add", { provider: "proton_pass", label: "Proton Pass", locality: "hub", direction: "two_way", schedule: { every: "6h" }, credential: `pst_${"made0up0".repeat(4)}` });
    const kept = () => rows(app.hub, "workspace")[0].vault_sources[0];
    const id = kept().id;
    const sync = () => cmd(app.hub, "vault.source_sync", { id, mode: "both" });
    const scope = (...vaults) => cmd(app.hub, "vault.source_update", { id, scope: { vaults } });
    sync();
    check("every vault synced", kept().status.item_count === 7 && !kept().status.halted, kept().status);

    const drawn = async (f, mode) => {
      await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
      if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: mode === "paper" ? "light" : "dark" }] });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
      await goTo(app, vaultAt("sources", id));
      await app.until("!!document.querySelector('[data-vault=source-lost]')", 20_000);
    };
    const snap = async (name, f, mode) => {
      await app.run("document.fonts.ready.then(() => true)");
      await sleep(450);
      await app.run("Promise.race([Promise.allSettled(document.getAnimations().map((a) => a.finished)), new Promise((r) => setTimeout(r, 1500))]).then(() => true)");
      const at = `${name}-${f.name}-${mode === "ink" ? "dark" : "light"}`;
      check(`${at} scrolls sideways or cuts a word`, await app.run(`document.documentElement.scrollWidth <= innerWidth + 1 && [...document.querySelectorAll('[data-vault=source-lost] :is(.us-row-n, .u-btn), .u-confirm .u-btn')].every((e) => e.scrollWidth <= e.clientWidth + 1)`), "yes");
      // A closed fold's field is not drawn, and yet has a box: out of the layout while the floors are read. Only what the
      // browser itself says is not seen, so what is laid over a row is still found.
      const folded = "[...document.querySelectorAll('details:not([open]) > :not(summary)')]";
      check(`${at} its closed fold is seen`, await app.run(`${folded}.every((e) => !e.checkVisibility())`), "drawn");
      await app.run(`(${folded}.filter((e) => !e.checkVisibility()).forEach((e) => (e.style.display = "none")), true)`);
      for (const [rule, expr] of [["layout", AUDIT_EXPR], ["floors", FLOORS_EXPR(f.finger)], ["uux", UUX_EXPR], ["copy", COPY_FLOOR], ["glossary", GLOSSARY_FLOOR]]) {
        const told = await app.run(expr);
        const found = Array.isArray(told) ? told : [...(told?.issues ?? []), ...(told?.taps?.cut ?? []).map((x) => ({ rule: "touch-target-cut", detail: x.detail }))];
        check(`${at} ${rule}`, !found.length, found.slice(0, 8));
      }
      await app.run(`(${folded}.forEach((e) => e.style.removeProperty("display")), true)`);
      const { data } = await app.send("Page.captureScreenshot", { format: "png" });
      writeFileSync(join(OUT, `${at}.png`), Buffer.from(data, "base64"));
      taken++;
      return data;
    };
    const typed = async (text) => {
      await app.send("Input.insertText", { text });
      for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, ...(type === "keyDown" ? { text: "\r" } : {}) });
    };
    const press = (name) => app.run(`(document.querySelector('[data-lost=${J(name)}] button').click(), true)`);
    const answer = (words) => app.run(`([...document.querySelectorAll('.u-confirm button')].find((b) => b.textContent.trim() === ${J(words)}).click(), true)`);
    const settle = async (name, words, then) => {
      await press(name);
      await app.until("!!document.querySelector('.u-confirm')", 5_000);
      await answer(words);
      for (let n = 0; n < 60 && !then(kept()); n++) await sleep(250);
      check(`${name} settled by ${words}`, then(kept()), kept());
    };
    const last = frames.at(-1);
    const told = () => (kept().status.lost_vaults ?? []).map((v) => [v.name, v.items, !!v.in_scope, v.renamed_to ?? ""]);
    const asked = async (name, of, safe, f, mode) => {
      await press(of);
      await app.until("!!document.querySelector('.u-confirm')", 5_000);
      await snap(name, f, mode);
      await answer(safe);
      await app.until("!document.querySelector('.u-confirm')", 5_000);
    };
    const buttonOf = (name) => app.run(`document.querySelector('[data-lost=${J(name)}] button')?.textContent.trim()`);
    // Each state as the hub's own sync leaves it: with every vault there first, then these lost.
    const state = (name, filter, change, tells) => {
      lose();
      scope(...filter);
      sync();
      change();
      sync();
      check(`${name}: what the hub tells`, kept().status.halted && kept().status.last_error_code === "share_not_found" && J(told()) === J(tells), kept().status);
    };
    const each = async (shoot) => {
      for (const f of frames) for (const mode of ["ink", "paper"]) {
        await drawn(f, mode);
        await shoot(f, mode);
      }
    };
    const both = () => lose("Family", "Old side project");

    state("every", [], both, [["Family", 2, false, ""], ["Old side project", 1, false, ""]]);
    await each(async (f, mode) => {
      await snap("every", f, mode);
      await asked("every-asks", "Family", "Keep them", f, mode);
      await asked("one-asks", "Old side project", "Keep it", f, mode);
    });
    state("filter", ["Work", "Family"], both, [["Family", 2, true, ""]]);
    await each(async (f, mode) => {
      await snap("filter", f, mode);
      await asked("filter-asks", "Family", "Keep them", f, mode);
    });
    state("renamed", ["Work", "Family"], () => say({ renamed: { Family: "Household" } }), [["Family", 2, true, "Household"]]);
    await each((f, mode) => snap("renamed", f, mode));
    check("renamed: only the filter changes it", (await buttonOf("Family")) === "Change vaults", await buttonOf("Family"));
    state("only", ["Family"], both, [["Family", 2, true, ""]]);
    await each(async (f, mode) => {
      const before = await snap("only", f, mode);
      await press("Family");
      check("only: the filter's own field is where it is changed", (await app.run("document.activeElement?.id")) === "vt-sc-v-in", "elsewhere");
      check(`only-change ${f.name} ${mode}: the press shows`, (await snap("only-change", f, mode)) !== before, "the same picture as before it");
      // A caret alone would tell the two apart: the field and its chips are lit, half as much on a phone's panel.
      const lit = await app.run(`(() => {
        const field = document.activeElement.closest(".vt-tf-f"), probe = field.appendChild(document.createElement("i"));
        const mixed = (part) => ((probe.style.background = "color-mix(in srgb, var(--u-text) " + part + "%, var(--u-step))"), getComputedStyle(probe).backgroundColor);
        const told = [[field, ${f.name === "phone" ? 4 : 8}], [field.querySelector(".vt-tk"), ${f.name === "phone" ? 16 : 20}]].map(([e, part]) => [getComputedStyle(e).backgroundColor, mixed(part)]);
        return (probe.remove(), told);
      })()`);
      check(`only-change ${f.name} ${mode}: lit as the design says`, lit.every(([is, due]) => is === due), lit);
      check(`only-change ${f.name}: the field is in view`, await app.run("(() => { const r = document.activeElement.getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight; })()"), "out of view");
      // Another name beside it, before any sync: lost still, never Synced, and now it can be taken out.
      await typed("Work");
      await app.until("document.querySelector('[data-lost=Family] button')?.textContent.trim() === 'Stop syncing'", 10_000).catch(() => failed.push(`only-added ${f.name}: its row does not say Stop syncing`));
      for (let n = 0; n < 40 && kept().scope.vaults.length < 2; n++) await sleep(250);
      check(`only-added ${f.name}: the hub has both names`, J(kept().scope.vaults) === J(["Family", "Work"]), kept().scope);
      await app.run("(document.activeElement?.blur(), scrollTo(0, 0), document.querySelector('[data-vault=source-head]')?.scrollIntoView({ block: 'center' }), true)");
      check(`only-added ${f.name}: the head`, await app.run("document.querySelector('.vt-health.fault')?.textContent.trim() === 'Vault access changed'"), await app.run("document.querySelector('.vt-health')?.textContent"));
      await snap("only-added", f, mode);
      scope("Family");
      sync();
    });

    // Settled by a press. Two the filter names, one after the other: each one's name goes, and its logins at once, though
    // the other still refuses the pull.
    lose();
    scope("Work", "Family", "Old side project");
    sync();
    both();
    sync();
    await drawn(last, "ink");
    await settle("Family", "Stop syncing", (s) => J(s.scope.vaults) === J(["Work", "Old side project"]) && s.status.halted && s.status.item_count === 5 && J(s.status.lost_vaults?.map((v) => v.name)) === J(["Old side project"]));
    await app.until("document.querySelectorAll('[data-vault=source-lost] [data-lost]').length === 1 && document.querySelector('.vt-sync-b')?.getAttribute('aria-disabled') !== 'true'", 10_000);
    await settle("Old side project", "Stop syncing", (s) => J(s.scope.vaults) === J(["Work"]) && !s.status.halted && s.status.item_count === 4 && !s.status.lost_vaults);
    // Found by a pull of every vault: one, and then the other, which leaves it well.
    lose();
    scope();
    sync();
    check("all back within the grace", kept().status.item_count === 7, kept().status);
    lose("Family", "Old side project");
    sync();
    await drawn(last, "ink");
    await settle("Family", "Remove logins", (s) => s.status.halted && s.status.item_count === 5 && J(s.status.lost_vaults.map((v) => v.name)) === J(["Old side project"]));
    await app.until("document.querySelectorAll('[data-vault=source-lost] [data-lost]').length === 1 && document.querySelector('.vt-sync-b')?.getAttribute('aria-disabled') !== 'true'", 10_000);
    await settle("Old side project", "Remove login", (s) => !s.status.halted && !s.status.last_error_code && s.status.item_count === 4 && !s.status.lost_vaults && s.status.next_pull_at > 0);
    await app.until("!document.querySelector('[data-vault=source-lost]') && document.querySelector('.vt-health')?.textContent.trim() === 'Synced'", 10_000).catch(() => failed.push("its page does not say Synced once both are settled"));
    // A name as long as a person may give one, in its row and in the question.
    say({ lost: [] });
    scope("Work", LONG);
    sync();
    lose();
    sync();
    check("long: what the hub tells", J(told()) === J([[LONG, 2, true, ""]]), kept().status);
    await each(async (f, mode) => {
      await snap("long", f, mode);
      await asked("long-asks", LONG, "Keep them", f, mode);
    });
  } finally {
    await app.close();
  }
}
for (const finger of [false, true]) await on(FRAMES.filter((f) => f.finger === finger));
console.log(`${taken} shots in ${OUT}, ${failed.length} faults`);
for (const f of failed) console.log(`FAULT ${f}`);
if (failed.length) process.exitCode = 1;
