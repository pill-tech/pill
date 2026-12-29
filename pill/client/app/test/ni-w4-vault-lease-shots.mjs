#!/usr/bin/env node
// NI-W4's contact sheet (Bitwarden and OpenBao single-item secret leases; UI Quality Gate, layer 3), drawn by the real
// app shell (its sidebar, its chrome, its routes) against the demo hub, the way asks-interactive-real-shots.mjs and
// stripe-link-shots.mjs draw theirs. Never a lab, never a mockup: every surface is the app's own.
//
//   1. Inbox, an ask's page (`needs/<ask>`): Bitwarden locked (web), Bitwarden locked on the iOS app (Face ID: the
//      shell stood in by `window.Capacitor`, finger frames only), OpenBao locked, the credential typed, Unlocking, a
//      refused unlock, unlocked with its countdown, the lease active after approval (`Vault locked`, its countdown,
//      Revoke), and settled: Used, Expired, Revoked, Denied.
//   2. A thread's ask card with the part: Locked, Unlocked, Active, Settled.
//   3. Settings → Integrations, the sign-in sheet: Bitwarden's first (server, client_id, client_secret), Bitwarden's
//      sign-in again, and OpenBao's with its one-time verify token (`Not saved`).
//   4. Settings → Integrations → Bitwarden and OpenBao, a profile's page and the integration's: a Vault row, `Locked`,
//      `Unlocks per secret in Inbox`, Lock now; and Bitwarden's two while a lease's unlock runs: open, with its countdown.
//   5. The chrome check: before, during and after an unlock and an approval, the session chrome pill (`.scp`,
//      SessionChromePill) never shows a vault, even with a `vault_unlock` session row present (NI-P4's fixture, as a
//      hub reports one). Asserted in the page; any finding fails the sheet (exit 1).
//
// At Desktop (1440x900, mouse), Tablet (834x1194 and 1194x834, finger) and Phone (390x844 and 844x390, finger), in Dark
// (ink) and Light (paper). Each frame is measured: no sideways scroll, the part 8px inside the viewport, a finger's
// targets 44px, the credential's container flat (no border, ring or shadow, rounded as a panel; its field transparent),
// a countdown beside its state and never alone on a line, `Locked` once on a Settings page, on a phone held upright the
// question, its facts, the credential and the answers on one screen, no mid-dot, no status dot, no orange, no vault on the chrome pill, and the credential typed never left in storage,
// the address or the page's words. Findings go to `audit.json` beside the PNGs; any is a failure (exit 1).
//
// Every vault and lease state is the hub's own doing, never staged: Bitwarden and OpenBao are connected with a profile
// each (found signed in on the hub's demo seat), one thread per lease, and each lease ask is raised from its thread as
// an agent raises it. The Studio server keeps the vaults (`PILL_STAND_IN_VAULTS=1`: the stand-in node answers the hub's
// vault orders as a real machine does), so an unlock goes from the page through the hub to it, a yes has the one item
// read there and the vault locked again, and a lease ends as it ends for a member: used by a job its thread starts
// (`job_start`'s `secret_leases`), run out after its shortest time (60 s), revoked, or denied. No `error` picture: no
// path of the hub's writes a vault unreachable; an unlock that fails is said on the part (the refused picture).
//
// Needs what every real-hub picture needs (demo/run.mjs): the release hub and the stand-in node, and the built app:
//
//   cargo build --release -p pill-hub && cargo build --release -p pill-sync --example stand_in_node
//   npm -C pill/client/app run build
//   CHROME=/path/to/chrome node test/ni-w4-vault-lease-shots.mjs     (from pill/client/app)
//     [--out test/out/ni-w4-vault-lease] [--frames desk,tab-p,tab-l,phone-p,phone-l] [--modes ink,paper]
//     [--only bw-locked,card-active,chrome]

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { inflateSync } from "node:zlib";
import { HOVER_FLAGS, openApp } from "./browser.mjs";
import { HUB, askOf, cmd, madeId, rows } from "./asks-interactive-world.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

// Read by the stand-in node, which inherits this environment through the demo.
process.env.PILL_STAND_IN_VAULTS = "1";
// The part is `Hidden` in the hub's table until it has been lived with: this hub is told to offer it, by name.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ ...JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}"), PILL_HUB_FEATURES: "vault_lease" });
const HERE = dirname(fileURLToPath(import.meta.url));
const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = resolve(flag("out", join(HERE, "out/ni-w4-vault-lease")));
const ONLY_FRAMES = flag("frames", "desk,tab-p,tab-l,phone-p,phone-l").split(",");
const MODES = ["ink", "paper"].filter((m) => flag("modes", "ink,paper").split(",").includes(m));
const ONLY = flag("only", "").split(",").filter(Boolean);
mkdirSync(OUT, { recursive: true });
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const MIN = 60_000;

const FRAMES = [
  { name: "desk", width: 1440, height: 900, finger: false },
  { name: "tab-p", width: 834, height: 1194, finger: true },
  { name: "tab-l", width: 1194, height: 834, finger: true },
  { name: "phone-p", width: 390, height: 844, finger: true },
  { name: "phone-l", width: 844, height: 390, finger: true },
].filter((f) => ONLY_FRAMES.includes(f.name));
// A mouse for the desktop; a finger for the tablet and the phone: Chrome launched as a touch screen, so `(pointer:
// coarse)` holds (touch emulation alone leaves the media query on the mouse).
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];

/** What the member types as the vault's credential in these pictures: made up, and checked never to be left behind. */
const CREDENTIAL = "orbit-Lantern-42-quiet";
/** What the stand-in vault lends: never read back from a job. */
const LEASED = "stand-in-leased-value";
/** One the stand-in vault thinks about for 8 s (Unlocking), and one it refuses. */
const HELD = "hold-Lantern-42-quiet";
const WRONG = "wrong-Lantern-42-quiet";

// ------------------------------------------------------------------ the page's stand-ins

/** What each unlock the page sends carried, by name, and whether a credential was given: never it. Sent on as it is. */
const UNLOCK_WATCH = `(() => {
  const w = (globalThis.__nw4 = { sent: [] });
  const Real = globalThis.Worker;
  if (!Real) return;
  globalThis.Worker = class extends Real {
    postMessage(m, ...rest) {
      try {
        if (m && m.op === "cmd" && m.name === "integration.secret_lease_unlock") {
          const a = m.args || {};
          w.sent.push({ ask: a.ask, part: a.part, keys: Object.keys(a).sort(), credential: typeof a.credential === "string" && a.credential.length > 0, verified_via: a.verified_via ?? null });
        }
      } catch {}
      return super.postMessage(m, ...rest);
    }
  };
})();`;

/** The iOS app as the page sees it (notifications-shots.mjs): Capacitor's global and a `PillNative` with Face ID. */
const IOS = `(() => {
  const plugin = {
    biometricsAvailable: async () => ({ kind: "face", secure: true }),
    biometricsAuthenticate: async () => ({ ok: true }),
    pushPermission: async () => ({ state: "prompt" }),
    qrScan: async () => ({ text: null }),
    keyboardInset: async () => ({ height: 0 }),
    appUrlOpen: async () => ({ url: null }),
    quickAnswersTake: async () => ({ answers: [] }),
    getPendingShare: async () => ({ share: null }),
    addListener: () => ({ remove() {} }),
  };
  window.Capacitor = { isNativePlatform: () => true, getPlatform: () => "ios", registerPlugin: () => plugin };
})();`;

// ------------------------------------------------------------------ the record, seeded through the hub's commands

const seedLog = [];
/** A command on the hub's own demo seat: what a check of a profile found. */
function hubCmd(hub, name, args) {
  let out;
  try {
    out = execFileSync(HUB, ["cmd", name, J(args), "--as-hub", "--data", hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 20_000 }).toString();
  } catch (e) {
    throw new Error(`${name} refused: ${`${e.stdout ?? ""}${e.stderr ?? ""}`.slice(0, 1200)}`);
  }
  const v = JSON.parse(out);
  if (v?.ok === false || v?.result?.ok === false) throw new Error(`${name} refused: ${out.slice(0, 1200)}`);
  return v;
}
const tryCmd = async (what, fn) => {
  try {
    const v = await fn();
    seedLog.push(`${what}: ok`);
    return v;
  } catch (e) {
    seedLog.push(`${what}: ${String(e.message ?? e).slice(0, 400)}`);
    return null;
  }
};
const askRow = (hub, id) => rows(hub, "ask").find((a) => a.id === id);
const partOf = (hub, id) => askRow(hub, id)?.parts?.find((p) => p.id === "p1");

/** A command of the member's, or why it was refused. */
const must = (hub, name, args) => {
  const out = cmd(hub, name, args);
  if (out?.ok === false || out?.result?.ok === false) throw new Error(`${name} refused: ${J(out).slice(0, 600)}`);
  return out;
};
const answer = (hub, ask, kind) => must(hub, "ask.answer", { ask, part: "p1", value: { kind }, through: "web" });
/** The record read until `ok` says so of the lease's part. */
async function partWhen(hub, ask, what, ok, ms = 20_000) {
  const until = Date.now() + ms;
  for (;;) {
    const spec = partOf(hub, ask)?.spec;
    if (spec && ok(spec)) return spec;
    if (Date.now() > until) throw new Error(`not in time: ${what} (vault ${spec?.vault_state ?? "unsaid"}, lease ${spec?.lease_status ?? "none"})`);
    await sleep(150);
  }
}
/** The vault opened for one lease, with the member's credential, as the part sends it. */
const unlock = (hub, ask) => must(hub, "integration.secret_lease_unlock", { ask, part: "p1", credential: CREDENTIAL });
/** Unlocked, then the member's yes: the hub has the one item read and the vault locked again. The lease's part. */
async function approve(hub, ask) {
  unlock(hub, ask);
  answer(hub, ask, "yes");
  return partWhen(hub, ask, "the lease active, its vault locked again", (l) => l.lease_status === "active" && l.vault_state === "locked");
}
/**
 * A lease spent for real: a job its own thread starts, given it. Its thread is sent a message first, so it runs on the
 * Studio server, whose stand-in makes the call as the thread's harness would.
 */
async function spend(app, a) {
  const hub = app.hub;
  const lease = await partWhen(hub, a.id, "a lease to spend", (l) => l.lease_status === "active");
  must(hub, "thread.send", { thread: a.thread, text: "Go ahead with the approved token." });
  const tool = (name, args) => fetch(`http://127.0.0.1:${app.port}/__demo/tool`, { method: "POST", body: J({ thread: a.thread, tool: name, arguments: args }) }).then((r) => r.json());
  // Refused first, its command empty: the record takes no such job, and the lease is not spent on it.
  const args = { thread: a.thread, secret_leases: [{ ask: a.id, lease_id: lease.lease_id, target_host: lease.target_host }] };
  let got = { ok: false };
  let said = "";
  for (let n = 0; n < 40 && !got.ok; n++) {
    const bad = await tool("job_start", { ...args, command: "  " });
    if (bad.ok) throw new Error("a job with no command was taken");
    if (partOf(hub, a.id)?.spec?.lease_status !== "active") throw new Error(`a refused job spent the lease: ${String(bad.error).slice(0, 300)}`);
    got = await tool("job_start", { ...args, command: "true" });
    if (got.ok) break;
    said = String(got.error);
    if (!/does not live on this node|isn't on a machine/.test(said)) break;
    await sleep(500);
  }
  if (!got.ok) throw new Error(`the lease was not spent: ${said.slice(0, 400)}`);
  const used = await partWhen(hub, a.id, "the lease used", (l) => l.lease_status === "used");
  // The job was given it, and printed it: its name is read back, its value never.
  const job = /job_[0-9A-HJKMNP-TV-Z]{26}/.exec(J(got))?.[0];
  let out = "";
  for (let n = 0; n < 40 && !out.includes(`${lease.env}=`); n++) {
    out = J(await tool("job_output", { job }));
    if (!out.includes(`${lease.env}=`)) await sleep(250);
  }
  if (!out.includes(`${lease.env}=`)) throw new Error(`the job was not given ${lease.env}: ${out.slice(0, 400)}`);
  if (out.includes(LEASED)) throw new Error("the job's output shows the leased value");
  return used;
}

/**
 * Bitwarden and OpenBao, each connected with a signed-in profile (Bitwarden two: Work, and Personal for its sign-in
 * again), a thread per lease, and every lease ask, staged to its state. What could not be made is said in `seedLog`.
 */
async function seed(app) {
  const hub = app.hub;
  const nodes = rows(hub, "node").filter((n) => !n.revoked && !n.sandbox);
  const studio = nodes.find((n) => /studio/i.test(String(n.name))) ?? nodes[0];
  for (const id of ["bitwarden", "openbao"]) await tryCmd(`connect ${id}`, () => cmd(hub, "integration.connect", { integration_id: id, ...(studio ? { default_node: studio.id } : {}) }));
  await tryCmd("profile Bitwarden Work", () => cmd(hub, "integration.profile_add", { integration_id: "bitwarden", name: "Work", account_label: "sam@northfield.example", fields: { server: "https://vault.bitwarden.eu", client_id: "user.6f1c2a9e-4b7d-4e0a-9c3f-2d8b5e7a1f04" } }));
  await tryCmd("profile Bitwarden Personal", () => cmd(hub, "integration.profile_add", { integration_id: "bitwarden", name: "Personal", account_label: "sam.rivera@example.com" }));
  await tryCmd("profile OpenBao Infra", () => cmd(hub, "integration.profile_add", { integration_id: "openbao", name: "Infra", account_label: "infra-deployer", fields: { address: "https://bao.northfield.example:8200", namespace: "platform" } }));
  const signed = signInSeeded(HUB, hub, (p) => p.integration_id === "bitwarden" || p.integration_id === "openbao");
  seedLog.push(`signed in: ${signed.signed.length}${signed.refused.length ? `; refused: ${signed.refused.join(" | ")}` : ""}`);
  const profiles = rows(hub, "integration_profile");
  const bw = profiles.find((p) => p.integration_id === "bitwarden" && p.name === "Work");
  const bwPersonal = profiles.find((p) => p.integration_id === "bitwarden" && p.name === "Personal");
  const ob = profiles.find((p) => p.integration_id === "openbao" && p.name === "Infra");

  const BW = (over = {}) => ({
    id: "p1",
    kind: "secret_lease",
    vault_integration: "bitwarden",
    ...(bw ? { vault_profile_id: bw.id } : {}),
    vault_profile: "Work",
    item_name: "Cloudflare API token",
    item_ref: "Infra/Cloudflare/pill.dev DNS",
    target_host: "api.cloudflare.com",
    // Named, a lease is that integration's alone: a job is never given it (`SPENT` leaves it out), and it is never given
    // as the variable that integration signs in with (the hub refuses the ask).
    target_integration: "cloudflare",
    env: "LEASED_VALUE",
    ttl_secs: 900,
    why: "Rotate the pill.dev DNS records for the new release host",
    ...over,
  });
  /** Bitwarden's, for a lease a job spends: lent to a host, to no one integration. */
  const SPENT = (over = {}) => BW({ target_integration: undefined, env: "CLOUDFLARE_API_TOKEN", ...over });
  const OB = (over = {}) => ({
    id: "p1",
    kind: "secret_lease",
    vault_integration: "openbao",
    ...(ob ? { vault_profile_id: ob.id } : {}),
    vault_profile: "Infra",
    item_name: "Staging deploy key",
    item_ref: "kv/platform/staging/deploy",
    target_host: "deploy.staging.northfield.example",
    env: "DEPLOY_KEY",
    ttl_secs: 900,
    why: "Ship the release candidate to staging",
    ...over,
  });
  // Room for every thread here: the demo's own first turns hold This Mac's few places, and a job is started from a turn.
  for (const place of rows(hub, "place").filter((x) => x.name === "This Mac" && Number(x.at_once ?? 0) < 64)) await tryCmd(`room on ${place.name}`, () => must(hub, "place.update", { place: place.id, at_once: 64 }));
  const lend = (thread, title, context, parts) => {
    const t = madeId(cmd(hub, "thread.create", { title: thread, harness: "claude-code" }));
    if (!t) throw new Error(`thread ${thread} not made`);
    const ask = askOf(cmd(hub, "ask.raise", { title, context, parts }, t));
    if (!ask?.id) throw new Error("not asked");
    return { id: ask.id, thread: t, name: thread, title, context, part: parts[0] };
  };
  const raise = (key, thread, title, context, part) => tryCmd(`ask ${key}`, () => lend(thread, title, context, [part]));
  /**
   * A lease on a card in its thread, once lent: an ask answered whole leaves its thread, so the lease is one of two
   * parts and the other is still open, as an agent asks for a token and a time together. A new thread for each picture.
   */
  const lendOnCard = async () => {
    const a = lend("Switch the apex record", "Use the Cloudflare token for the apex record", "The apex record needs the Cloudflare token for one run, and a time to switch.", [
      SPENT(),
      { id: "p2", kind: "choice", question: "When should the record switch?", options: [{ id: "now", label: "Now", consequence: "Live within a minute." }, { id: "night", label: "Tonight", consequence: "After the last deploy." }], recommended: "now" },
    ]);
    await approve(hub, a.id);
    return a;
  };
  const asks = {
    bwLocked: await raise("bw-locked", "Rotate pill.dev DNS", "Use the Cloudflare token for DNS", "The DNS rotation needs the Cloudflare token for one run.", BW()),
    obLocked: await raise("ob-locked", "Ship staging", "Use the staging deploy key", "The staging deploy needs its key for one run.", OB()),
    bwUnlocked: await raise("bw-unlocked", "Purge the CDN cache", "Use the Cloudflare token to purge", "The cache purge needs the Cloudflare token for one run.", BW({ item_name: "Cloudflare cache token", item_ref: "Infra/Cloudflare/Cache" })),
    bwActive: await raise("bw-active", "Point the release host", "Use the Cloudflare token for the release host", "The release host's records need the Cloudflare token for one run.", BW()),
    bwUsed: await raise("bw-used", "Add the docs subdomain", "Use the Cloudflare token for docs", "The docs subdomain needs the Cloudflare token for one run.", SPENT()),
    bwExpired: await raise("bw-expired", "Move the status page", "Use the Cloudflare token for status", "The status page's record needs the Cloudflare token for one run.", BW({ ttl_secs: 60 })),
    bwRevoked: await raise("bw-revoked", "Rotate the mail records", "Use the Cloudflare token for mail", "The mail records need the Cloudflare token for one run.", BW()),
    bwDenied: await raise("bw-denied", "Clean up old records", "Use the Cloudflare token for cleanup", "The cleanup needs the Cloudflare token for one run.", BW()),
    flow: await raise("flow", "Publish the changelog", "Use the Cloudflare token for the changelog", "The changelog's page rule needs the Cloudflare token for one run.", SPENT()),
  };
  // Each settled as a member's lease settles. The one that runs out first, so its minute passes meanwhile.
  if (asks.bwExpired) await tryCmd("lend bw-expired", () => approve(hub, asks.bwExpired.id));
  if (asks.bwUsed) await tryCmd("spend bw-used", async () => (await approve(hub, asks.bwUsed.id), spend(app, asks.bwUsed)));
  if (asks.bwRevoked) await tryCmd("revoke bw-revoked", async () => {
    const lease = await approve(hub, asks.bwRevoked.id);
    must(hub, "integration.secret_lease_revoke", { ask: asks.bwRevoked.id, part: "p1", lease_id: lease.lease_id });
  });
  if (asks.bwDenied) await tryCmd("deny bw-denied", () => answer(hub, asks.bwDenied.id, "no"));
  if (asks.bwExpired) await tryCmd("bw-expired ran out", () => partWhen(hub, asks.bwExpired.id, "the hub's sweep to end the lease", (l) => l.lease_status === "expired", 180_000));
  return { studio, bw, bwPersonal, ob, asks, lendOnCard };
}

/**
 * Made ready just before its picture: the vault opened now (its clock at five minutes), or a lease active with most of
 * its time left, lent afresh (its ask raised again in its thread) where the last one ended or ran low. Locking the vault
 * after a picture ends the leases drawn from it, as the member's Lock does.
 */
async function fresh(app, w, key) {
  const hub = app.hub;
  const a = w.asks[key];
  if (!a) throw new Error(`${key} was not raised`);
  if (key === "bwUnlocked") unlock(hub, a.id);
  if (key === "bwActive") {
    const now = partOf(hub, a.id)?.spec;
    if (now?.lease_status === "active" && now.lease_expires_at > Date.now() + 10 * MIN) return;
    const untouched = !askRow(hub, a.id)?.parts?.[0]?.answer;
    const id = untouched ? a.id : askOf(cmd(hub, "ask.raise", { title: a.title, context: a.context, parts: [a.part] }, a.thread))?.id;
    if (!id) throw new Error("the active lease's ask was not raised again");
    w.asks.bwActive = { ...a, id };
    await approve(hub, id);
  }
}
/** The member's Lock, once an unlocked picture is taken: the next one finds the vault locked. */
const lockAgain = (app, w) => must(app.hub, "integration.secret_lease_lock", { ask: w.asks.bwUnlocked.id, part: "p1" });

// ------------------------------------------------------------------ the page

/** What every frame is measured for, in the page: its findings, none when it is clean. */
const AUDIT = `(() => {
  const out = [];
  const vw = innerWidth;
  const shown = (e) => !!e && e.getClientRects().length > 0 && getComputedStyle(e).visibility !== "hidden";
  const de = document.documentElement;
  if (de.scrollWidth > vw + 1) out.push("sideways scroll: " + de.scrollWidth + " > " + vw);
  // The chrome pill never says a vault (dec_01MABF7QFWH76ANC4TTM7CNTP8): before, during and after an unlock.
  for (const p of [...document.querySelectorAll(".scp, .scp-pop")].filter(shown)) {
    if (/vault|lock/i.test(p.textContent || "") || p.querySelector('[data-kind="vault_unlock"]')) out.push("CHROME: a vault on the session chrome pill: " + (p.textContent || "").trim().slice(0, 80));
  }
  const parts = [...document.querySelectorAll(".nip-sl")].filter(shown);
  for (const el of parts) {
    const r = el.getBoundingClientRect();
    if (r.width && (r.left < 8 || vw - r.right < 8)) out.push("edge: the part " + Math.round(r.left) + "/" + Math.round(vw - r.right));
    for (const c of el.querySelectorAll("*")) {
      const cr = c.getBoundingClientRect();
      if (cr.width && cr.right > r.right + 1 && getComputedStyle(c).position !== "absolute") { out.push("overflow: " + (c.className || c.tagName) + " " + Math.round(cr.right - r.right) + "px"); break; }
    }
    const text = el.textContent || "";
    if (text.includes("\\u00b7")) out.push("mid-dot in the part");
    if (/\\bNodes?\\b|Needs you/.test(text)) out.push("a retired word in the part");
    if (el.querySelector("[class*=dot]:not(.u-ic):not(svg)")) out.push("a status dot in the part");
    if ((el.innerText || "").match(/\\bslse_[0-9A-Z]{26}\\b/)) out.push("a raw lease id drawn");
  }
  // The credential's container: one tone step, flat, rounded as a panel; its field has no box of its own.
  for (const box of [...document.querySelectorAll(".nip-cred")].filter(shown)) {
    const cs = getComputedStyle(box);
    if (parseFloat(cs.borderTopWidth) > 0 || parseFloat(cs.borderBottomWidth) > 0) out.push("the credential's container has a border");
    if (cs.boxShadow !== "none") out.push("the credential's container has a ring or a shadow: " + cs.boxShadow);
    if (parseFloat(cs.borderTopLeftRadius) < 12) out.push("the credential's container is square: " + cs.borderTopLeftRadius);
    const i = box.querySelector(".nip-cred-in");
    const ic = i && getComputedStyle(i);
    if (!i) out.push("no credential field in its container");
    else {
      if (parseFloat(ic.borderTopWidth) > 0 || ic.boxShadow !== "none") out.push("the credential field has a box of its own");
      if (!/rgba\\(0, 0, 0, 0\\)|transparent/.test(ic.backgroundColor)) out.push("the credential field is not transparent: " + ic.backgroundColor);
      if (i.getAttribute("autocomplete") !== "off") out.push("the credential field may be saved");
      if (!box.querySelector(".nip-cred-go") || !box.querySelector(".nip-cred-eye")) out.push("Unlock or Show outside the container");
    }
    for (const b of box.querySelectorAll("button, .u-chip")) if (parseFloat(getComputedStyle(b).borderTopLeftRadius) < 100) out.push("a square control in the container: " + b.textContent.trim());
  }
  // A countdown stands beside the state it runs on, never alone on a line.
  for (const c of [...document.querySelectorAll(".nip-sl .nip-clock")].filter(shown)) {
    const state = c.parentElement.querySelector(":scope > .u-chip");
    if (Math.abs(state.getBoundingClientRect().top - c.getBoundingClientRect().top) > 2) out.push("the countdown is alone on a line");
  }
  // An ask's page on a phone held upright: its question, its facts, the credential and the answers on one screen.
  if (vw < 500) for (const el of parts) {
    const pt = el.closest(".main.akv .akv-pt");
    const h = pt?.querySelector(".akq-h");
    if (!h) continue;
    const end = [...el.querySelectorAll(".nip-cred, .nip-acts, .nip-kv")].filter(shown).at(-1);
    const top = Math.round(h.getBoundingClientRect().top), foot = Math.round(end.getBoundingClientRect().bottom);
    if (top < 0 || foot > innerHeight) out.push("not on one phone screen: " + top + " to " + foot + " of " + innerHeight);
  }
  // Settings says a vault's lock once: on its Vault row, never again on Status.
  const locks = [...document.querySelectorAll(".us-page .us-row")].filter((r) => shown(r) && /\\bLocked\\b/.test(r.querySelector(".us-row-e")?.textContent || ""));
  if (locks.length > 1) out.push("Locked said " + locks.length + " times: " + locks.map((r) => r.querySelector(".us-row-n")?.textContent).join(", "));
  // A chip is read whole: never cut off by the value's own box.
  for (const c of [...document.querySelectorAll(".um-int-vault .u-chip, .nip-sl .u-chip, .u-sheet .u-chip")].filter(shown)) {
    const box = c.closest(".us-row-v, .um-int-f, .nip-hd, .nip-sl");
    if (box && c.getBoundingClientRect().right > box.getBoundingClientRect().right + 1) out.push("a chip cut off: " + c.textContent.trim());
  }
  // A finger's targets in the part, and its Settings rows: 44px.
  if (matchMedia("(pointer: coarse)").matches) for (const c of document.querySelectorAll(".nip-sl :is(button, input), .um-int-vault button")) {
    if (!shown(c)) continue;
    const r = c.getBoundingClientRect();
    if (r.height + 0.5 < 44) out.push("target under 44px: " + (c.getAttribute("aria-label") || c.textContent.trim() || c.tagName) + " " + Math.round(r.width) + "x" + Math.round(r.height));
  }
  const orange = (v) => {
    const m = /rgba?\\(([\\d.]+),\\s*([\\d.]+),\\s*([\\d.]+)(?:,\\s*([\\d.]+))?/.exec(v);
    if (!m || (m[4] !== undefined && Number(m[4]) < 0.05)) return false;
    const [r, g, b] = [m[1], m[2], m[3]].map((n) => Number(n) / 255);
    const mx = Math.max(r, g, b), mn = Math.min(r, g, b), d = mx - mn;
    if (d < 0.2 || mx !== r) return false;
    const h = (60 * ((g - b) / d) + 360) % 360;
    return h >= 18 && h <= 48;
  };
  for (const c of document.querySelectorAll(".nip-sl, .nip-sl *, .um-int-vault, .um-int-vault *, .um-int-vt, .um-int-vt *")) {
    const cs = getComputedStyle(c);
    if (orange(cs.backgroundColor) || orange(cs.color)) out.push("orange: " + (c.className || c.tagName));
  }
  for (const row of [...document.querySelectorAll(".um-int-vault, .u-sheet")].filter(shown)) if ((row.textContent || "").includes("\\u00b7")) out.push("mid-dot in Settings");
  // The credential typed is never left behind: storage, the address, the page's words, a field.
  for (const t of ${J([CREDENTIAL, HELD, WRONG])}) {
  const all = (s) => { let o = ""; for (let k = 0; k < s.length; k++) o += s.key(k) + "=" + s.getItem(s.key(k)) + "\\n"; return o; };
  if (all(localStorage).includes(t)) out.push("CREDENTIAL in localStorage");
  if (all(sessionStorage).includes(t)) out.push("CREDENTIAL in sessionStorage");
  if (location.href.includes(t)) out.push("CREDENTIAL in the address");
  if ((document.body.innerText || "").includes(t)) out.push("CREDENTIAL drawn as words");
  }
  return out;
})()`;

const go = (app, screen, project = null) => app.run(`__pill.go({ project: ${J(project)}, screen: ${J(screen)} })`);
const settings = (app, ...path) => go(app, { kind: "settings-page", area: "integrations", ...(path.length ? { path } : {}) });
const PAGE = `!!document.querySelector('.us-page #us-t')?.textContent`;
const SHEET = `!!document.querySelector('.u-sheet')`;
const view = (ask) => `document.querySelector(${J(`.main.akv[data-ask="${ask}"]`)})`;
const partIn = (ask) => `${view(ask)}?.querySelector('.nip-sl')`;
/** A thread's card for an ask by its title: the latest, where it was raised again (an active lease, lent afresh). */
const cardOf = (title) => `[...document.querySelectorAll('article.ask')].filter((c) => c.querySelector('h3 span')?.textContent === ${J(title)}).at(-1)`;
const press = (app, scope, words) =>
  app.run(`(() => { const b = [...document.querySelectorAll(${J(`${scope} button`)})].filter((b) => b.getClientRects().length && !b.disabled).find((b) => b.textContent.trim() === ${J(words)} || b.getAttribute('aria-label') === ${J(words)}); if (!b) return false; b.scrollIntoView({ block: 'center' }); b.click(); return true; })()`);
const closeSheets = async (app) => {
  await app.run(`(() => { for (const b of document.querySelectorAll('.u-sheet .u-sheet-x')) b.click(); return true; })()`);
  await app.until(`!document.querySelector('.u-sheet')`, 5000).catch(() => {});
};
/** Types into the lease's credential field as a person types: the field focused, what it held chosen, the words put in. */
async function typeCredential(app, scope, text = CREDENTIAL) {
  await app.run(`(() => { const f = ${scope}?.querySelector('.nip-cred-in'); if (!f) return false; f.focus(); f.select(); return true; })()`);
  await app.send("Input.insertText", { text });
  await app.until(`(${scope}?.querySelector('.nip-cred-go')?.disabled === false)`, 5_000);
}
/**
 * The page loaded again, and drawn: the app up in its mode, its fonts in, and its first frames painted. The page before
 * it is told apart by a mark of its own, as the old one answers for a moment after the reload is asked.
 */
async function reload(app, when) {
  await app.run(`(globalThis.__before = true)`);
  await app.send("Page.reload", {});
  await app.until(`!globalThis.__before && document.readyState === 'complete' && typeof __pill !== 'undefined' && !!globalThis.__nw4 && (${when}) && !!document.querySelector('.col, .main')`, 30_000);
  await painted(app);
}
/** The fonts in and two frames drawn since: what is on the page is on the screen. */
const painted = (app) => app.run(`document.fonts.ready.then(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => done(true)))))`);
async function openAsk(app, w, key, phase) {
  const a = w.asks[key];
  if (!a) throw new Error(`${key} was not raised`);
  await go(app, { kind: "needs", ask: a.id });
  await app.until(`${partIn(a.id)}?.dataset.phase === ${J(phase)}`, 20_000);
  // As it opens where the part is in view so; else brought up from its question.
  await app.run(`(() => { const q = ${partIn(a.id)}?.closest('.akv-pt'); if (q) q.scrollIntoView({ block: q.getBoundingClientRect().height <= innerHeight ? 'nearest' : 'start' }); return true; })()`);
  return a;
}
async function openCard(app, w, key, phase) {
  const a = w.asks[key];
  if (!a) throw new Error(`${key} was not raised`);
  await go(app, { kind: "thread", id: a.thread });
  await app.until(`(() => { const c = ${cardOf(a.title)}; if (!c) return false; c.scrollIntoView({ block: 'start' }); return c.querySelector('.nip-sl')?.dataset.phase === ${J(phase)}; })()`, 20_000);
  // The thread keeps itself at its end as it opens and as a turn is told: the lease's own head is brought back into
  // view until it stays, so its state is in the picture.
  const seen = `(() => { const e = ${cardOf(a.title)}?.querySelector('.nip-sl .nip-who'); if (!e) return false; const r = e.getBoundingClientRect(); const top = document.elementFromPoint(r.left + 4, r.top + r.height / 2); return r.top >= 0 && r.bottom <= innerHeight && !!top && e.contains(top); })()`;
  let held = 0;
  for (let n = 0; n < 24 && held < 3; n++) {
    if (await app.run(seen)) held++;
    else {
      held = 0;
      await app.run(`(${cardOf(a.title)}?.querySelector('.nip-sl')?.scrollIntoView({ block: 'start' }), true)`);
    }
    await sleep(250);
  }
  if (held < 3) throw new Error("the lease's state is not in view on its card");
  return a;
}
/** The vault's sign-in sheet from its page: the Profiles section's New profile. */
async function newProfileSheet(app, id) {
  await settings(app, id);
  await app.until(PAGE, 15_000);
  if (!(await press(app, `section[data-sec-name="Profiles"]`, "New profile"))) throw new Error(`no New profile on ${id}'s page`);
  await app.until(SHEET, 10_000);
}

// ------------------------------------------------------------------ the shots

/** What each shot draws, and what is done before it. Run in this order, per frame and mode. */
function shotsFor(app, w, f) {
  return [
    // 1. Inbox, an ask's page.
    ["bw-locked", () => openAsk(app, w, "bwLocked", "locked")],
    [
      "bw-locked-ios-face-id",
      async () => {
        if (!f.finger) return "skip: the iOS app is a finger's (tablet and phone frames)";
        const { identifier } = await app.send("Page.addScriptToEvaluateOnNewDocument", { source: IOS });
        try {
          await reload(app, "!!window.Capacitor");
          const a = await openAsk(app, w, "bwLocked", "locked");
          await app.until(`${partIn(a.id)}?.dataset.verifier === "biometric"`, 10_000);
        } finally {
          app.__iosScript = identifier;
        }
      },
      // Taken, then the page loaded again as the web.
      async () => {
        if (!app.__iosScript) return;
        await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier: app.__iosScript });
        app.__iosScript = null;
        await reload(app, "!window.Capacitor");
      },
    ],
    ["ob-locked", () => openAsk(app, w, "obLocked", "locked")],
    [
      "bw-typed",
      async () => {
        const a = await openAsk(app, w, "bwLocked", "locked");
        await typeCredential(app, partIn(a.id));
      },
    ],
    [
      "bw-typed-shown",
      async () => {
        const a = await openAsk(app, w, "bwLocked", "locked");
        await typeCredential(app, partIn(a.id));
        await app.run(`${partIn(a.id)}.querySelector('.nip-cred-eye').click()`);
        await app.until(`${partIn(a.id)}.querySelector('.nip-cred-in').type === "text"`, 5_000);
      },
      // The credential shown is the one picture where it is drawn: hidden again, and the field emptied, before the audit.
      null,
      { shown: true },
    ],
    [
      "bw-unlocking",
      async () => {
        const a = await openAsk(app, w, "bwLocked", "locked");
        await typeCredential(app, partIn(a.id), HELD);
        await app.run(`${partIn(a.id)}.querySelector('.nip-cred-go').click()`);
        await app.until(`!!${partIn(a.id)}.querySelector('.nip-cred-go .u-spin')`, 5_000);
        if (!(await app.run(`${partIn(a.id)}.querySelector('.nip-cred-in').value === ""`))) throw new Error("the field kept the credential after the press");
        // The spinner is seen: the button at its full ink (once the kit's ease has run), its words and its lock out of the way.
        await sleep(200);
        const seen = await app.run(`(() => { const g = ${partIn(a.id)}.querySelector('.nip-cred-go'); return [getComputedStyle(g).opacity, getComputedStyle(g.querySelector(':scope > svg')).visibility, getComputedStyle(g.querySelector('.u-spin > i')).visibility].join(" "); })()`);
        if (seen !== "1 hidden visible") throw new Error(`the spinner is not seen: ${seen}`);
      },
    ],
    [
      "bw-unlock-refused",
      async () => {
        await reload(app, "true");
        const a = await openAsk(app, w, "bwLocked", "locked");
        await typeCredential(app, partIn(a.id), WRONG);
        await app.run(`${partIn(a.id)}.querySelector('.nip-cred-go').click()`);
        await app.until(`!!${partIn(a.id)}.querySelector('.nip-why[role=alert]')`, 15_000);
        if (!(await app.run(`${partIn(a.id)}.querySelector('.nip-cred-in').value === ""`))) throw new Error("a refusal left the credential in the field");
        const said = await app.run(`${partIn(a.id)}.querySelector('.nip-why[role=alert]').textContent.trim()`);
        if (said !== "Bitwarden did not unlock: check the master password") throw new Error(`the refusal reads: ${said}`);
        // On a landscape phone it is said below the fold: brought into the picture named for it, with its field.
        await app.run(`(${partIn(a.id)}.querySelector('.nip-why[role=alert]').scrollIntoView({ block: 'nearest' }), true)`);
        if (!(await app.run(`(() => { const r = ${partIn(a.id)}.querySelector('.nip-why[role=alert]').getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight; })()`))) throw new Error("the refusal is not in view");
      },
    ],
    [
      "bw-unlocked",
      async () => {
        await fresh(app, w, "bwUnlocked");
        await openAsk(app, w, "bwUnlocked", "unlocked");
      },
      () => lockAgain(app, w),
    ],
    [
      "bw-active",
      async () => {
        await fresh(app, w, "bwActive");
        await openAsk(app, w, "bwActive", "active");
      },
    ],
    ["bw-used", () => openAsk(app, w, "bwUsed", "used")],
    ["bw-expired", () => openAsk(app, w, "bwExpired", "expired")],
    ["bw-revoked", () => openAsk(app, w, "bwRevoked", "revoked")],
    ["bw-denied", () => openAsk(app, w, "bwDenied", "denied")],
    // 2. A thread's card.
    ["card-locked", () => openCard(app, w, "bwLocked", "locked")],
    [
      "card-unlocked",
      async () => {
        await fresh(app, w, "bwUnlocked");
        await openCard(app, w, "bwUnlocked", "unlocked");
      },
      () => lockAgain(app, w),
    ],
    [
      "card-active",
      async () => {
        w.asks.card = await w.lendOnCard();
        await openCard(app, w, "card", "active");
      },
    ],
    [
      "card-settled",
      async () => {
        w.asks.card ??= await w.lendOnCard();
        await spend(app, w.asks.card);
        await openCard(app, w, "card", "used");
      },
      // Its thread goes, its open question with it: the next picture starts from a thread of its own.
      () => {
        const { thread } = w.asks.card;
        w.asks.card = undefined;
        must(app.hub, "thread.archive", { thread });
      },
    ],
    // 3. Settings → Integrations, the sign-in sheet.
    ["setup-bw-initial", () => newProfileSheet(app, "bitwarden"), () => closeSheets(app)],
    [
      "setup-ob-verify-token",
      async () => {
        await newProfileSheet(app, "openbao");
        await app.until(`!!document.querySelector('.u-sheet .um-int-vt')`, 10_000);
        // A token typed in its sealed field: covered, `Not saved`.
        const at = await app.run(`(() => { const f = document.querySelector('.u-sheet .um-int-vt :is(textarea, input)'); if (!f) return false; f.scrollIntoView({ block: 'center' }); f.focus(); return true; })()`);
        if (at) await app.send("Input.insertText", { text: "s.9QpT2vLx" });
        await app.run(`(document.activeElement?.blur?.(), true)`);
      },
      () => closeSheets(app),
    ],
    [
      "setup-bw-sign-in-again",
      async () => {
        if (!w.bwPersonal) throw new Error("no Personal profile");
        // Signed out for this picture alone, then signed in again after it (the hub's check, on its demo seat).
        hubCmd(app.hub, "hub.integration_profile_checked", { profile: w.bwPersonal.id, auth_state: "expired" });
        const slug = rows(app.hub, "integration_profile").find((p) => p.id === w.bwPersonal.id)?.slug ?? "personal";
        await settings(app, "bitwarden", slug);
        await app.until(`${PAGE} && [...document.querySelectorAll('section[data-sec-name="Sign-in"] button')].some((b) => b.textContent.trim() === 'Sign in again')`, 15_000);
        if (!(await press(app, `section[data-sec-name="Sign-in"]`, "Sign in again"))) throw new Error("no Sign in again");
        await app.until(SHEET, 10_000);
      },
      async () => {
        await closeSheets(app);
        if (w.bwPersonal) hubCmd(app.hub, "hub.integration_profile_checked", { profile: w.bwPersonal.id, auth_state: "ok" });
      },
    ],
    // 4. A vault's profile page and its integration's page: Locked, Unlocks per secret in Inbox, Lock now.
    ...[
      ["profile-bitwarden", "bitwarden", () => w.bw],
      ["profile-openbao", "openbao", () => w.ob],
    ].map(([name, id, p]) => [
      name,
      async () => {
        const slug = p()?.slug ?? (id === "bitwarden" ? "work" : "infra");
        await settings(app, id, slug);
        await app.until(`${PAGE} && !!document.querySelector('.um-int-vault')`, 15_000);
        await app.run(`(document.querySelector('.um-int-vault')?.scrollIntoView({ block: 'center' }), true)`);
      },
    ]),
    ...["bitwarden", "openbao"].map((id) => [
      `detail-${id}`,
      async () => {
        await settings(app, id);
        await app.until(`${PAGE} && !!document.querySelector('section[data-sec-name="Health"] .um-int-vault')`, 15_000);
        await app.run(`(document.querySelector('section[data-sec-name="Health"]')?.scrollIntoView({ block: 'start' }), true)`);
      },
    ]),
    // The same rows while a lease's unlock runs in Inbox: open, and its countdown, on both pages; then locked again.
    ...[
      ["detail-bitwarden-open", () => []],
      ["profile-bitwarden-open", () => [w.bw?.slug ?? "work"]],
    ].map(([name, path]) => [
      name,
      async () => {
        await fresh(app, w, "bwUnlocked");
        await settings(app, "bitwarden", ...path());
        await app.until(`${PAGE} && /^Unlocked\\s*4:\\d\\d$/.test((document.querySelector('.um-int-vault-st')?.textContent ?? '').trim())`, 15_000);
        await app.run(`(document.querySelector('.um-int-vault')?.scrollIntoView({ block: 'center' }), true)`);
      },
      () => lockAgain(app, w),
    ]),
  ].filter(([n]) => !ONLY.length || ONLY.includes(n));
}

/** What is said when the vault shows on the chrome pill, at any step: the sheet fails. */
const chromeFailures = [];

/**
 * The chrome check (5): the flow ask taken through its life as the member takes it, the chrome pill read at each step,
 * on the ask's page and in its thread. Once a NI-P4 `vault_unlock` session row is put in while the vault is unlocked,
 * as a hub that still reports one would: the pill must stay silent about it.
 */
async function chromeCheck(app, w, tag, shoot) {
  const a = w.asks.flow;
  if (!a) {
    chromeFailures.push(`${tag}: the flow ask was not raised`);
    return;
  }
  const read = async (step) => {
    const found = await app.run(`(() => {
      const shown = (e) => !!e && e.getClientRects().length > 0 && getComputedStyle(e).visibility !== "hidden";
      const pills = [...document.querySelectorAll(".scp, .scp-pop")].filter(shown);
      return pills.filter((p) => /vault|lock/i.test(p.textContent || "") || !!p.querySelector('[data-kind="vault_unlock"]')).map((p) => (p.textContent || "").trim().slice(0, 80));
    })()`);
    for (const t of found ?? ["not read"]) chromeFailures.push(`${tag} ${step}: a vault on the session chrome pill: ${t}`);
  };
  const both = async (step) => {
    await go(app, { kind: "needs", ask: a.id });
    await app.until(`!!${partIn(a.id)}`, 20_000);
    await sleep(300);
    await read(`${step} (Inbox)`);
    await go(app, { kind: "thread", id: a.thread });
    // The thread itself, not its card: an ask answered whole leaves its thread.
    await app.until(`(document.querySelector('.th.pane')?.textContent ?? "").includes(${J(a.name)})`, 20_000);
    await sleep(300);
    await read(`${step} (thread)`);
  };
  await both("before");
  // During: the credential typed and Unlock pressed, the vault opened by the hub; and a vault session row put in the
  // page, as a hub from before would report one.
  await go(app, { kind: "needs", ask: a.id });
  await app.until(`${partIn(a.id)}?.dataset.phase === "locked"`, 20_000);
  await typeCredential(app, partIn(a.id));
  await app.run(`${partIn(a.id)}.querySelector('.nip-cred-go').click()`);
  await app.until(`${partIn(a.id)}?.dataset.phase === "unlocked"`, 20_000);
  const said = await app.run(`globalThis.__nw4.sent.at(-1)`);
  if (!said?.credential || !said.keys.includes("credential")) chromeFailures.push(`${tag}: the unlock carried no credential: ${J(said)}`);
  const fixed = await app.run(`__pill.sessions ? __pill.sessions.fixture("vault", ${J({ thread: a.thread })}).then(() => true) : false`).catch(() => false);
  if (!fixed) chromeFailures.push(`${tag}: the vault session fixture could not be put in (__pill.sessions)`);
  await both("during (unlocked, a vault session row present)");
  await go(app, { kind: "needs", ask: a.id });
  await app.until(`${partIn(a.id)}?.dataset.phase === "unlocked"`, 10_000);
  await shoot("chrome-during-unlocked");
  // Approved: the member's yes from the part itself; the hub has the item read and the vault locked again.
  await app.until(`(() => { const b = [...(${partIn(a.id)}?.querySelectorAll('.nip-acts button') ?? [])].find((b) => b.textContent.trim() === 'Approve lease'); return !!b && !b.disabled; })()`, 10_000).catch(() => {});
  if (!(await press(app, `.main.akv[data-ask="${a.id}"] .nip-sl .nip-acts`, "Approve lease"))) chromeFailures.push(`${tag}: no Approve lease to press`);
  await app.until(`${partIn(a.id)}?.dataset.phase === "active"`, 20_000).catch(() => chromeFailures.push(`${tag}: the approval lent no active lease`));
  await partWhen(app.hub, a.id, "the vault locked again after the approval", (l) => l.lease_status === "active" && l.vault_state === "locked").catch((e) => chromeFailures.push(`${tag}: ${e.message}`));
  await both("after approval (lease active, vault locked)");
  await go(app, { kind: "needs", ask: a.id });
  await app.until(`!!${partIn(a.id)}`, 10_000);
  await shoot("chrome-after-approval");
  // After: the lease used, the session row gone.
  await spend(app, a).catch((e) => chromeFailures.push(`${tag}: ${e.message}`));
  await app.run(`__pill.sessions ? __pill.sessions.clear().then(() => true) : false`).catch(() => {});
  await both("after use");
  await go(app, { kind: "needs", ask: a.id });
  await app.until(`!!${partIn(a.id)}`, 10_000);
  await shoot("chrome-after-use");
}

// ------------------------------------------------------------------ the run

/**
 * Whether a PNG is one flat colour, or as good as (a page never drawn): under one pixel in two hundred differs from its
 * first. Read whole, unfiltered here (8-bit RGB or RGBA, as Chrome writes them), so nothing has to be installed.
 */
function isBlank(png) {
  const width = png.readUInt32BE(16);
  const height = png.readUInt32BE(20);
  const bpp = png[25] === 6 ? 4 : 3;
  const idat = [];
  for (let at = 8; at < png.length; ) {
    const size = png.readUInt32BE(at);
    if (png.toString("latin1", at + 4, at + 8) === "IDAT") idat.push(png.subarray(at + 8, at + 8 + size));
    at += size + 12;
  }
  const raw = inflateSync(Buffer.concat(idat));
  const line = width * bpp;
  let prev = Buffer.alloc(line);
  let first = null;
  let other = 0;
  for (let y = 0; y < height; y++) {
    const from = y * (line + 1);
    const kind = raw[from];
    const row = Buffer.from(raw.subarray(from + 1, from + 1 + line));
    for (let i = 0; i < line; i++) {
      const a = i >= bpp ? row[i - bpp] : 0;
      const b = prev[i];
      const c = i >= bpp ? prev[i - bpp] : 0;
      const p = a + b - c;
      const [pa, pb, pc] = [Math.abs(p - a), Math.abs(p - b), Math.abs(p - c)];
      const add = kind === 1 ? a : kind === 2 ? b : kind === 3 ? (a + b) >> 1 : kind === 4 ? (pa <= pb && pa <= pc ? a : pb <= pc ? b : c) : 0;
      row[i] = (row[i] + add) & 255;
    }
    first ??= [row[0], row[1], row[2]];
    for (let i = 0; i < line; i += bpp) if (Math.abs(row[i] - first[0]) + Math.abs(row[i + 1] - first[1]) + Math.abs(row[i + 2] - first[2]) > 12) other++;
    prev = row;
  }
  return other < (width * height) / 200;
}

const audit = [];
let count = 0;
for (const finger of [false, true]) {
  const frames = FRAMES.filter((f) => f.finger === finger);
  if (!frames.length) continue;
  const first = frames[0];
  const app = await openApp({ width: first.width, height: first.height, plugins: true, chrome: finger ? FINGER : HOVER_FLAGS, ...(process.env.SHOTS_DIST ? { dist: process.env.SHOTS_DIST } : {}) });
  try {
    await app.listen();
    const w = await seed(app);
    for (const line of seedLog) if (!/: ok$|^signed in: \d+$/.test(line)) audit.push({ frame: "-", mode: "-", shot: "seed", findings: [], errors: [`prep: seed: ${line}`] });
    console.log(`seed (${finger ? "finger" : "mouse"}):\n  ${seedLog.splice(0).join("\n  ")}`);
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: UNLOCK_WATCH });
    let chromed = false;
    for (const f of frames) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 0, mobile: f.finger, screenWidth: f.width, screenHeight: f.height });
      if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      for (const mode of MODES) {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main') && !!globalThis.__nw4`, 30_000);
        const take = async (name, opts = {}) => {
          await app.run("document.fonts.ready.then(() => true)");
          await sleep(450);
          let found = (await app.run(AUDIT).catch((e) => [`not measured: ${e.message}`])) ?? ["not measured"];
          // The one picture where the credential is shown on purpose: it is drawn, so only that is let pass.
          if (opts.shown) found = found.filter((x) => x !== "CREDENTIAL drawn as words");
          const said = (app.said ?? []).splice(0).filter((x) => x?.level === "error").map((x) => String(x.text).slice(0, 300)).filter((e) => !/favicon|ResizeObserver/.test(e));
          const file = join(OUT, `${String(++count).padStart(3, "0")}-${mode === "ink" ? "dark" : "light"}-${f.name}-${name}.png`);
          // Never a blank frame: one a reload left undrawn is one flat colour. Taken again once it is painted; still
          // blank, it is a finding, never a picture that passes.
          let png = Buffer.alloc(0);
          let blank = true;
          for (let n = 0; n < 6 && blank; n++) {
            if (n) await sleep(500);
            await painted(app);
            png = Buffer.from((await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false })).data, "base64");
            blank = isBlank(png);
          }
          if (blank) found.push("BLANK: the page was never drawn");
          writeFileSync(file, png);
          for (const x of found) if (x.startsWith("CHROME:")) chromeFailures.push(`${f.name} ${mode} ${name}: ${x}`);
          audit.push({ file, frame: f.name, mode, shot: name, findings: found, errors: [...(opts.errors ?? []), ...said] });
          console.log(`shot: ${file}${found.length ? `  FINDINGS: ${found.join("; ")}` : ""}${opts.errors?.length ? `  ERRORS: ${opts.errors.join("; ")}` : ""}`);
        };
        for (const [name, prep, after, opts] of shotsFor(app, w, f)) {
          let errors = [];
          let skip = "";
          try {
            const r = await prep();
            if (typeof r === "string" && r.startsWith("skip:")) skip = r;
          } catch (e) {
            errors.push(`prep: ${e instanceof Error ? e.message : String(e)}`);
          }
          if (skip) {
            audit.push({ frame: f.name, mode, shot: name, findings: [], errors: [], note: skip });
            continue;
          }
          await take(name, { ...(opts ?? {}), errors });
          if (opts?.shown) {
            // Hidden again and emptied: nothing of it stays on the page for the next picture.
            await app.run(`(() => { for (const f of document.querySelectorAll('.nip-cred-in')) { const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(f, ''); f.dispatchEvent(new InputEvent('input', { bubbles: true })); } return true; })()`).catch(() => {});
          }
          try {
            await after?.();
          } catch (e) {
            audit.push({ frame: f.name, mode, shot: `${name} (after)`, findings: [], errors: [`after: ${e instanceof Error ? e.message : String(e)}`] });
          }
        }
        // 5. The chrome check, once for each pointer: at its first frame, in Dark.
        if (!chromed && (!ONLY.length || ONLY.includes("chrome"))) {
          chromed = true;
          try {
            await chromeCheck(app, w, `${f.name} ${mode}`, (name) => take(name));
          } catch (e) {
            chromeFailures.push(`${f.name} ${mode}: the chrome check stopped: ${e instanceof Error ? e.message : String(e)}`);
          }
        }
      }
    }
  } catch (e) {
    audit.push({ frame: "-", mode: "-", shot: "-", findings: [], errors: [`prep: ${finger ? "finger" : "mouse"}: ${e instanceof Error ? e.message : String(e)}`] });
  } finally {
    await app.close();
  }
}

writeFileSync(join(OUT, "audit.json"), J({ shots: audit, chrome: chromeFailures }, null, 2));
const bad = audit.filter((a) => a.findings.length || a.errors.some((e) => /^(prep|after):/.test(e)));
console.log(`ni-w4-vault-lease-shots: ${count} shots in ${OUT}; ${bad.length} with findings; chrome check: ${chromeFailures.length ? `FAILED\n  ${chromeFailures.join("\n  ")}` : "no vault on the chrome pill"}`);
process.exit(bad.length || chromeFailures.length ? 1 : 0);
