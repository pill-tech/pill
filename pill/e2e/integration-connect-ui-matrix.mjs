#!/usr/bin/env node
// Tier 2 of the built-in integrations' connect matrix (waves/integrations #42206, Wave 1B): every built-in manifest's
// Settings → Integrations → <integration> → Connect, driven in the real web client against an isolated ephemeral hub,
// at Desktop (1440x900, a mouse), iPad (834x1194, a finger) and Phone (390x844, a finger), in Dark (Ink) and Light
// (Paper). Read-only on the product: it edits nothing in the app, the hub or the node.
//
// What runs, for each cell (a viewport and a theme), in a process of its own:
//
// - The demo (client/app/demo/run.mjs, through client/app/test/browser.mjs `openApp`): a fresh `pill-hub` on a temp
//   folder with the built-in plugins, its stand-in "Studio server", and the built app in headless Chrome.
// - A real `pill-node` ("Live studio", client/app/test/integrations-live-node.mjs), paired to that hub: a real Linux
//   machine in the sheet's "Runs on".
// - Phase "linux": the machines the member has are Linux only. The demo's Studio server says no system of its own, so
//   the page is told it is Linux (`studioOs`, below; the hub's row is not touched). The macOS-only manifests must then
//   say plainly that they need a Mac, never offer a Connect that cannot run.
// - Phase "macos": a stand-in node that says it is macOS ("Mac stand-in", the stand-in node's `--os`) is paired, and
//   every manifest whose systems leave out Linux is driven through its sheet again.
// - One the app shows under another's entry (`UNIFIED_UNDER`: Dia, under Your Browser) opens that one's page and sheet.
//   In phase "linux" the page offers Connect for its own sake: neither it nor its sheet may offer the child. In phase
//   "macos" the Mac and the child are chosen in the sheet, and the child's own body is what every check runs on.
//
// The calls a machine (or a vendor) answers are answered in the page, on its line to the sync worker, as
// integrations-stand-in.mjs and integrations-remote-mcp-oauth-shots.mjs do: `install`, the profile's secrets, its
// test, the owner's step (one-shot and live), an extension's pairing, a hosted server's sign-in. Nothing reaches a
// vendor and no tab opens. The record's own commands (connect, profile add/remove, disconnect) go to the real hub, so
// a phantom row is the hub's own. `--real a,b` lets those manifests' machine calls through to the real node instead
// (its real install and real failed test, with a made-up key), for one error pass each.
//
// Per manifest, per cell, the four invariants and the UX notes:
//
//   1. Sheet & challenge: the detail page offers Connect (or, with no machine that can keep it, says why in plain
//      words with a way on); the sheet opens with its kind's way in; fields filled, the primary is enabled (a stuck
//      disabled primary is a P1); pressed, the kind's challenge shows (a code and its page, a QR, the vendor's wait,
//      a spinner that says what it waits on) while the machine's answer is held.
//   2. Clean close: Cancel, ×, Escape, the backdrop or "Stop waiting" (rotated; every one for each auth kind's first
//      manifest and the owner's connected built-ins) leaves no `integration_connection` or `integration_profile` row
//      for it on the hub, and the page offers Connect again.
//   3. No phantom Connected: while the probe is held, neither the sheet nor the page behind it says Connected or
//      Signed in, and no profile the sheet made is `ok` on the hub.
//   4. Plain recoverable errors: each machine call refused with a raw reason (a JSON body, a Rust panic, an internal
//      id, an HTML error page, a tool's stderr), the sheet says it in plain words, with a way to try again, never a
//      spinner without end.
//   5. UX notes: sideways scroll, a sheet or its foot off the screen, tap targets under 44px on a finger, text under
//      4.5:1, a wall of prose, a placeholder or raw value showing, retired words.
//
//   CHROME=… node pill/e2e/integration-connect-ui-matrix.mjs [--only a,b] [--viewports desktop,ipad,phone]
//     [--themes light,dark] [--json out.json] [--markdown out.md] [--shots dir] [--gate] [--workers 6] [--shards 1]
//     [--errors all|reps|none] [--closes all|rotate] [--real a,b] [--shots-all]
//
// Needs the release `pill-hub`, `pill-node` and `stand_in_node` in pill/target/release and the built app
// (client/app/dist). Runs on a build sandbox (boat.dev), never on a member's machine, and never against a live hub.
// `--shards M` splits each cell's manifests over M workers (a hub, nodes and a browser each) and `--workers N` holds how
// many run at once (6, a cell each, by default). The parts are put together in the plan's order, whichever ended first,
// and the report's `coverage` says whether every manifest was swept in every cell and phase exactly once.
// `--gate`: exits 1 on a manifest swept in some cell never or twice, on any P1 (a typed secret echoed back as words and an unreadable hub read included), a manifest
// the matrix could not finish (`harness`), a raw reason shown to the member (`raw-error`), and a cell that could not
// run (a worker that died or wrote no part), for the release gate.

import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { availableParallelism, tmpdir, totalmem } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { DEFAULT_TRACK, heldBack, offeredAuth, trackOf, unifiedUnder } from "./lib/integration-matrix/catalog.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const PILL = resolve(here, "..");
const PLUGINS = join(PILL, "plugins", "integrations");
const STAND_IN = join(PILL, "target/release/examples/stand_in_node");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ------------------------------------------------------------------ arguments

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const has = (name) => argv.includes(`--${name}`);
/** The release track the demo's hub is on (`--track stable`), and the parts of the app it offers there. */
const TRACK = trackOf(flag("track", DEFAULT_TRACK));
/** Pill's own Telegram app, which an official `pill-node` is built with and one built here is not: made up. */
const TELEGRAM_APP = { PILL_TELEGRAM_API_ID: "7654321", PILL_TELEGRAM_API_HASH: "fedcba9876543210fedcba9876543210" };
const list = (name, fallback) => String(flag(name, fallback) ?? "").split(",").map((s) => s.trim()).filter(Boolean);

export const VIEWPORTS = {
  desktop: { width: 1440, height: 900, finger: false },
  ipad: { width: 834, height: 1194, finger: true },
  phone: { width: 390, height: 844, finger: true },
};
export const THEMES = { dark: "ink", light: "paper" };
/** The owner's connected built-ins (waves/integrations #42206): every close and two error passes in every cell. */
export const OWNER = ["uber", "zoho-cliq", "imessage", "google-places", "linear", "github", "emails", "browser-use-cloud", "run-cloud", "exa", "apple-notes", "wacli", "apple-reminders", "apple-calendar", "forgejo", "dia", "inbody", "perplexity", "better-stack", "agent-browser", "cloudflare", "aws"];
export const CLOSES = ["cancel", "x", "esc", "backdrop", "stop"];
/** Raw reasons a machine call is refused with (invariant 4): each must reach the member in plain words. */
export const RAW = [
  { tag: "json", reason: '{"error":"invalid_api_key","status":401,"detail":"Incorrect API key provided: e2e-****"}', leak: /\{"[a-z_]+"\s*:|"status"\s*:\s*\d/ },
  { tag: "panic", reason: "thread 'tokio-runtime-worker' panicked at crates/node/src/integrations/install.rs:412:9:\ncalled `Result::unwrap()` on an `Err` value: Os { code: 2, kind: NotFound }", leak: /panicked at|unwrap\(\)|Os \{ code/ },
  { tag: "id", reason: "node nod_01M90GF409V5KE71TTKBFF69GW is away (prf_01MABTM612ZHZYTF34XRQFM2S2)", leak: /\b(nod|prf|itm|thr|icn)_[0-9A-Z]{20,}/ },
  { tag: "html", reason: "<html><head><title>502 Bad Gateway</title></head><body><center><h1>502 Bad Gateway</h1></center><hr><center>nginx</center></body></html>", leak: /<html|<\/?(head|body|center|h1)>/i },
  { tag: "stderr", reason: "exit status 1: Error: getaddrinfo ENOTFOUND api.example.invalid\n    at GetAddrInfoReqWrap.onlookup [as oncomplete] (node:dns:120:26)", leak: /GetAddrInfoReqWrap|node:dns:\d+/ },
];

// ------------------------------------------------------------------ the manifests

/** Every built-in manifest, as the matrix reads it, for a hub that offers `features`. */
export function manifests(features = TRACK.features) {
  const all = readdirSync(PLUGINS)
    .filter((d) => existsSync(join(PLUGINS, d, "pill-plugin.json")))
    .sort()
    .map((dir) => {
      const m = JSON.parse(readFileSync(join(PLUGINS, dir, "pill-plugin.json"), "utf8"));
      m.auth = offeredAuth(m.auth, features);
      const ways = Array.isArray(m.auth?.providers) ? m.auth.providers : [];
      const os = m.runtime?.os_support ?? [];
      return {
        id: dir,
        name: m.display_name ?? m.name ?? dir,
        kind: m.auth?.flow ?? (ways[0]?.flow ? `ways:${ways[0].flow}` : "ways"),
        flow: m.auth?.flow ?? ways[0]?.flow ?? "none",
        // A device sign-in that gives a page to approve on and no code (`login_url_only`).
        link: (m.auth?.flow ? m.auth : ways[0])?.login_url_only === true,
        // One whose page may show a code to paste back, approved away from its machine (`login_complete_args`).
        pastes: !m.auth?.flow && ways[0]?.flow === "device_code" && !!ways[0]?.login_complete_args?.length,
        ways: ways.map((w) => ({ id: w.id, name: w.name, flow: w.flow ?? "" })),
        os,
        locality: m.runtime?.execution_locality ?? "",
        linux: !os.length || os.includes("linux"),
        mac: !os.length || os.includes("macos"),
        steps: (m.setup_steps ?? []).length,
        mode: m.runtime?.mode ?? "",
        program: m.binary_name ?? m.runtime?.command ?? "",
        samples: samplesOf(m),
      };
    });
  // One shown under another's entry: `under`, the entry its page and its sheet are.
  for (const [child, parent] of Object.entries(unifiedUnder())) {
    const [c, p] = [child, parent].map((id) => all.find((m) => m.id === id));
    if (!c || !p) throw new Error(`UNIFIED_UNDER: ${child} under ${parent}, and ${c ? parent : child} is no built-in`);
    c.under = { id: p.id, name: p.name, linux: p.linux };
  }
  return all;
}

/**
 * A value that fits a manifest field's `pattern` (the sheet checks each as it is typed): the first alternative of each
 * group, the first character each class allows, each quantifier at its least (one or more as eight). Null where the
 * sample does not match after all.
 */
export function sample(pattern) {
  let i = 0;
  const src = pattern;
  const CLS = { d: "0", w: "a", s: " ", S: "a", D: "a", W: "-" };
  const atomClass = () => {
    // [...]: its first allowed character.
    i++;
    const neg = src[i] === "^";
    if (neg) i++;
    const set = [];
    while (i < src.length && src[i] !== "]") {
      let c = src[i++];
      if (c === "\\") {
        const e = src[i++];
        set.push(e in CLS ? { esc: e } : { ch: e });
        continue;
      }
      if (src[i] === "-" && src[i + 1] && src[i + 1] !== "]") {
        set.push({ lo: c, hi: src[i + 1] });
        i += 2;
      } else set.push({ ch: c });
    }
    i++;
    if (neg) {
      for (const c of "aZ09x") if (!set.some((s) => (s.ch && s.ch === c) || (s.lo && c >= s.lo && c <= s.hi) || (s.esc === "s" && /\s/.test(c)))) return c;
      return "a";
    }
    const f = set[0];
    return f.lo ?? (f.esc ? CLS[f.esc] : f.ch);
  };
  const seq = () => {
    let out = "";
    while (i < src.length && src[i] !== "|" && src[i] !== ")") {
      let atom = "";
      const c = src[i];
      if (c === "^" || c === "$") {
        i++;
        continue;
      }
      if (c === "(") {
        i++;
        if (src[i] === "?") i += 2;
        atom = alt();
        i++;
      } else if (c === "[") atom = atomClass();
      else if (c === "\\") {
        const e = src[i + 1];
        atom = e in CLS ? CLS[e] : e;
        i += 2;
      } else if (c === ".") {
        atom = "a";
        i++;
      } else {
        atom = c;
        i++;
      }
      // Its quantifier.
      let n = 1;
      if (src[i] === "{") {
        const m = src.slice(i).match(/^\{(\d+)(,(\d*))?\}/);
        i += m[0].length;
        n = Math.max(Number(m[1]), m[2] && Number(m[1]) === 0 ? 1 : 0) || Number(m[1]);
      } else if (src[i] === "+") (n = 8), i++;
      else if (src[i] === "*") (n = 0), i++;
      else if (src[i] === "?") (n = 1), i++;
      out += atom.repeat(n);
    }
    return out;
  };
  const alt = () => {
    const first = seq();
    while (src[i] === "|") {
      i++;
      seq();
    }
    return first;
  };
  try {
    const v = alt();
    return new RegExp(`^(?:${pattern})$`).test(v) ? v : null;
  } catch {
    return null;
  }
}

/** Each field's label and name with a value that fits it, from the manifest's own lists (every way's too). */
function samplesOf(m) {
  const out = [];
  const walk = (o, secret = false) => {
    if (!o || typeof o !== "object") return;
    if (Array.isArray(o)) return o.forEach((x) => walk(x, secret));
    if (typeof o.pattern === "string" && (o.label || o.name)) {
      const v = sample(o.pattern);
      if (v) out.push({ label: String(o.label ?? "").toLowerCase(), name: String(o.name ?? "").toLowerCase(), value: v, ...(secret ? { secret: true } : {}) });
    }
    for (const k in o) walk(o[k], secret || k === "secrets");
  };
  walk(m.auth);
  return out;
}

/** The first manifest of each auth kind, each `ways` manifest and the owner's: every close, two error passes. */
export function representatives(all) {
  const reps = new Set(OWNER);
  const seen = new Set();
  for (const m of all) {
    if (!seen.has(m.kind)) reps.add(m.id), seen.add(m.kind);
    if (m.ways.length) reps.add(m.id);
  }
  return reps;
}

// ------------------------------------------------------------------ the page's stand-in for what machines answer

/** The integration commands a machine answers: the STUB holds or refuses them, and `--real` lets them through. */
export const MACHINE_CALLS = ["integration.install", "integration.profile_secret_set", "integration.profile_secret_clear", "integration.profile_test", "integration.owner_step", "integration.owner_step_start", "integration.owner_step_poll", "integration.owner_step_input", "integration.owner_step_cancel", "integration.extension_pair", "integration.remote_mcp_oauth_start", "integration.remote_mcp_oauth_poll", "integration.remote_mcp_oauth_finish", "integration.remote_mcp_oauth_cancel"];
const MACHINE_SET = new Set(MACHINE_CALLS);

/** A real-mode machine call's `refused` until its answer comes back ok: one never answered blocks too. */
export const UNANSWERED = "unanswered";

/**
 * Installed before the app's own code: `globalThis.__um` says how the machine calls are answered (`mode` "hang", "fail"
 * or "real"; `hangAt` "install" or "probe"; `reason` the refusal), and keeps every integration call the page made
 * (`__um.sent`). `gen` is new on every install (every load of the page), so a mark taken before a reload never reads
 * the next page's list as its own. `studio`/`studioOs`: the demo's Studio server is read as that system. `here`: the
 * machine the page says it is on, with a host proof, as the desktop app's page does. That page is served by the hub on
 * its own machine, so while it is set the workspace's row names it as `local_node` (the demo's hub runs no node of its
 * own); the row came as the page loaded, so it is told again each time `here` changes, and as the hub sent it once
 * `here` is let go. `failAt` "pair": only an extension's own steps are refused, never the install before them.
 */
export const STUB = (o) => `(() => {
  const um = (globalThis.__um = { gen: Date.now().toString(36) + "-" + Math.random().toString(36).slice(2, 10), mode: "hang", hangAt: "probe", reason: "", kind: "", sent: [], held: 0, studio: ${J(o.studio ?? "")}, studioOs: ${J(o.studioOs ?? "")} });
  window.open = () => null;
  // Each worker's subscriptions to the workspace's row, by number, with what the hub last sent for each.
  const lines = new Map();
  let here = "";
  const seated = (v) => ({ ...v, value: here && v.value && typeof v.value === "object" ? { ...v.value, local_node: here } : v.value });
  const noteSubs = (worker, subs, unsubs) => {
    const mine = lines.get(worker) ?? new Map();
    lines.set(worker, mine);
    for (const s of subs) if (s?.what?.row?.kind === "workspace") mine.set(s.sub, null);
    for (const sub of unsubs) mine.delete(sub);
  };
  // Once a message, whichever listener reads it first; \`um\` marks it done, and one told again here.
  const seat = (worker, d) => {
    if (d?.op !== "values" || d.um || !Array.isArray(d.values)) return;
    d.um = true;
    const mine = lines.get(worker);
    d.values.forEach((v, i) => { if (mine?.has(v.sub)) { mine.set(v.sub, v); d.values[i] = seated(v); } });
  };
  Object.defineProperty(um, "here", {
    enumerable: true,
    get: () => here,
    set: (id) => {
      if ((id || "") === here) return;
      here = id || "";
      for (const [worker, mine] of lines) {
        const values = [...mine.values()].filter(Boolean).map(seated);
        if (values.length) worker.dispatchEvent(new MessageEvent("message", { data: { op: "values", values, um: true } }));
      }
    },
  });
  // The desktop app's page, where asked (\`here\`): the machine it is on, with a host proof, as integrations-stand-in.mjs.
  Object.defineProperty(globalThis, "__pillHere", { configurable: true, get: () => (um.here ? () => um.here : undefined) });
  Object.defineProperty(globalThis, "__pillHostProof", { configurable: true, get: () => (um.here ? async () => "e2e-host-proof" : undefined) });
  const MACHINE = new Set(${J(MACHINE_CALLS)});
  const READS = new Set(["integration.extension_pair", "integration.profile_secrets_status"]);
  const ALWAYS_OK = new Set(["integration.owner_step_cancel", "integration.profile_secret_clear", "integration.remote_mcp_oauth_cancel"]);
  const QR = "2@" + "A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8S9t0U1v2W3x4Y5z6A7b8C9d0E1f2" + ",QWxhZGRpbjpvcGVuIHNlc2FtZQ0123456789abcdefg=,Zm9vYmFyYmF6cXV4MDEyMzQ1Njc4OWFiY2RlZmdoaWo=,c2VjcmV0c2VjcmV0c2VjcmV0c2VjcmV0c2VjcmV0MDE=";
  const found = () => {
    const k = um.kind;
    if (k === "device_code" || k === "oauth_pkce") return { device_code: "E2E7-C0DE", verification_uri: "https://example.com/login/device", expires_in_secs: 900 };
    // Telegram's own sign-in by phone (\`mode\`): it asks for the code it sent, never a QR.
    if (um.mode_asked === "phone") return { prompt: { kind: "code", seq: 1, delivery: "Sent by SMS." } };
    if (k === "device_link") return { verification_uri: "https://example.com/login/device/0f3f245f4edaecfad1eff8b4c140baf6" };
    if (k === "qr_code") return { qr_data: QR, qr_seq: 1, expires_in_secs: 60 };
    return {};
  };
  let session = 0;
  const HOLD = { never: true };
  const answer = (name, args) => {
    if (um.mode === "fail" && !ALWAYS_OK.has(name) && (um.failAt !== "pair" || name === "integration.extension_pair")) return { ok: false, reason: um.reason };
    switch (name) {
      case "integration.install":
        return um.hangAt === "install" ? HOLD : { ok: true, output: { kind: "integration_installed", ok: true, installed: true, version: "e2e" } };
      case "integration.profile_secret_set":
        return { ok: true, output: { kind: "integration_secrets_saved", ok: true, saved_keys: Object.keys(args.secrets || {}) } };
      case "integration.profile_secret_clear":
        return { ok: true, output: { kind: "integration_secrets_cleared", ok: true, cleared_keys: [] } };
      case "integration.profile_test":
        return HOLD;
      case "integration.owner_step":
        return args.step === "probe" && !um.probed ? ((um.probed = true), { ok: true, output: { kind: "integration_owner_step", ok: true, stdout: "", stderr: "", exit_code: 0 } }) : HOLD;
      case "integration.owner_step_input":
        return { ok: true, output: { kind: "integration_owner_step_input_accepted", session_id: args.session_id } };
      case "integration.owner_step_start":
        um.mode_asked = args.mode || "";
        return { ok: true, output: { kind: "integration_owner_step_started", session_id: "ows_e2e_" + ++session } };
      case "integration.owner_step_poll":
        return { delay: Math.min(Number(args.wait_ms) || 1500, 1500), ok: true, output: { kind: "integration_owner_step_events", session_id: args.session_id, seq: 1, state: "running", events: [], parsed: found() } };
      case "integration.owner_step_cancel":
        return { ok: true, output: { kind: "integration_owner_step_cancelled", session_id: args.session_id, cancelled: true } };
      case "integration.extension_pair":
        if (args.step === "start") return { ok: true, output: { kind: "pair_started", expires_at: Date.now() + 300000 } };
        if (args.step === "test") return HOLD;
        return { ok: true, output: { kind: "pair_" + args.step, ok: true } };
      case "integration.remote_mcp_oauth_start":
        return { ok: true, output: { kind: "integration_remote_mcp_oauth_started", flow_id: "rmf_e2e", authorize_url: "https://auth.example.com/authorize?client_id=pill&state=e2e", redirect_uri: location.origin + "/oauth/remote-mcp/callback", callback_mode: "hub", expires_in_secs: 600 } };
      case "integration.remote_mcp_oauth_poll":
      case "integration.remote_mcp_oauth_finish":
        return { ok: true, output: { kind: "integration_remote_mcp_oauth", flow_id: "rmf_e2e", state: "pending" } };
      case "integration.remote_mcp_oauth_cancel":
        return { ok: true, output: { kind: "integration_remote_mcp_oauth_cancelled", flow_id: "rmf_e2e", cancelled: true } };
    }
    return { ok: true, output: {} };
  };
  const read = (name, args) => {
    if (um.mode === "fail") return { failed: um.reason };
    if (name === "integration.profile_secrets_status") return { value: { keys: {} } };
    return { value: { kind: "pair_status", helper_installed: true, daemon_running: true, extension_connected: false, paired: false, browsers: [], detected_browsers: [] } };
  };
  // The Studio server, read as the system the phase says (its row on the hub is left as it is).
  const patch = (v, depth) => {
    if (!um.studio || !um.studioOs || !v || typeof v !== "object" || depth > 9) return;
    if (Array.isArray(v)) { for (const x of v) patch(x, depth + 1); return; }
    if (v.id === um.studio && typeof v.name === "string" && !v.os) v.os = um.studioOs;
    const c = v[um.studio];
    if (c && typeof c === "object" && !Array.isArray(c) && "online" in c) {
      if (!c.os) c.os = um.studioOs;
      // It signs in to Telegram itself and holds Pill's app, as every official build does.
      c.telegram_auth = true;
      c.telegram_default_app = true;
    }
    for (const k in v) if (v[k] && typeof v[k] === "object") patch(v[k], depth + 1);
  };
  // Real mode: each machine call's answer, matched to its entry by the command's id. Refused: the hub's own no, or a
  // command the hub took whose machine said no (its output's \`ok\` false: a failed test, install or owner step).
  const pending = new Map();
  const settle = (d) => {
    if (!d || d.op !== "answer" || !d.answer || !pending.has(d.answer.id)) return;
    const a = d.answer;
    const entry = pending.get(a.id);
    pending.delete(a.id);
    if (a.ok && a.output?.ok !== false) { delete entry.refused; return; }
    const err = a.output?.error;
    entry.refused = String(a.reason || a.rejected?.why || (typeof err === "string" ? err : err ? JSON.stringify(err) : "") || "refused").slice(0, 40);
  };
  // Settled on its own: a patch that throws never leaves a call unanswered.
  const wrap = (fn, self) => (ev) => { try { settle(ev.data); } catch {} try { seat(self, ev.data); } catch {} try { patch(ev.data, 0); } catch {} return fn.call(self, ev); };
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    addEventListener(type, fn, ...rest) { return super.addEventListener(type, type === "message" && typeof fn === "function" ? wrap(fn, this) : fn, ...rest); }
    set onmessage(fn) { super.onmessage = typeof fn === "function" ? wrap(fn, this) : fn; }
    get onmessage() { return super.onmessage; }
    postMessage(m, ...rest) {
      try {
        if (m?.op === "sub") noteSubs(this, [m], []);
        if (m?.op === "subs") noteSubs(this, m.subs ?? [], m.unsubs ?? []);
        if (m?.op === "unsub") noteSubs(this, [], [m.sub]);
        if (m && m.op === "cmd" && typeof m.name === "string" && m.name.startsWith("integration.")) {
          const args = JSON.parse(JSON.stringify(m.args ?? {}));
          const entry = { name: m.name, step: args.step ?? "", at: Date.now(), mode: um.mode };
          um.sent.push(entry);
          // Real mode: the call goes to the real node, \`refused\` until its answer (matched by id) comes back ok. A
          // cancel is never counted: the stub answers it ok too.
          if (MACHINE.has(m.name) && um.mode === "real" && !ALWAYS_OK.has(m.name)) {
            entry.refused = ${J(UNANSWERED)};
            if (m.id != null) pending.set(m.id, entry);
          }
          if (MACHINE.has(m.name) && um.mode !== "real") {
            const a = answer(m.name, args);
            if (a === HOLD) { um.held++; entry.held = true; return; }
            if (!a.ok) entry.refused = a.reason.slice(0, 40);
            const data = { op: "answer", answer: a.ok ? { id: m.id, ok: true, rev: 0, output: a.output } : { id: m.id, ok: false, reason: a.reason, rejected: { kind: "invalid", why: a.reason } } };
            setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data })), a.delay ?? 40);
            return;
          }
        }
        if (m && m.op === "get" && m.ask && m.ask.what === "read" && READS.has(m.ask.name) && um.mode !== "real") {
          um.sent.push({ name: "read:" + m.ask.name, at: Date.now(), mode: um.mode });
          const r = read(m.ask.name, m.ask.args || {});
          const data = r.failed ? { op: "reply", req: m.req, failed: r.failed } : { op: "reply", req: m.req, value: r.value };
          setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data })), 40);
          return;
        }
      } catch {}
      return super.postMessage(m, ...rest);
    }
  };
})();`;

// ------------------------------------------------------------------ what the page is measured for

/** A sheet's waits: a line beside its spinner (`Wait`, SetupFields.tsx), and a slow first setup's panel (`SetupWait`, kit/States.tsx). */
export const WAITS = [".um-int-wait", ".u-setup"];
/** Anything in a sheet that says it is still going. */
const GOING = [...WAITS, ".u-spin"].map((c) => `.u-sheet ${c}`).join(", ");

/**
 * The boxes in a sheet that cut off what they hold on purpose, beside text shortened with an ellipsis: a slow setup's
 * bar (its run passes both ends), words for a screen reader alone, and a drawing's own frame.
 */
export const CUTS = ".u-setup-bar, .u-sr, svg";

/**
 * In the page: whether `e` runs past the sides of `sheet` (a rect) by more than 2px. What a box inside the sheet's
 * `body` cuts off (`overflow: hidden` or `clip`) is let off only where it is cut on purpose: the box is one of `cuts`
 * (CUTS), or shortens its text with an ellipsis. Any other box, and the body's own edge, excuses nothing: what it cuts
 * off is lost to the member, and no scroll width tells of it (`sheet-overflow-x`). A box cuts off only what it holds, so
 * never a positioned descendant laid out against something further out.
 */
export function sticksOut(e, sheet, body, cuts, styleOf = getComputedStyle) {
  let { left, right } = e.getBoundingClientRect();
  if (!(right > left)) return false;
  let at = styleOf(e).position;
  for (let n = e.parentElement; n && n !== body; n = n.parentElement) {
    const c = styleOf(n);
    const held = at === "fixed" || at === "absolute" ? (at === "absolute" && c.position !== "static") || (c.transform ?? "none") !== "none" : true;
    if (!held) continue;
    if (/hidden|clip/.test(c.overflowX) && !/^(inline|contents)$/.test(c.display) && (c.textOverflow === "ellipsis" || n.matches(cuts))) {
      const b = n.getBoundingClientRect();
      left = Math.max(left, b.left);
      right = Math.min(right, b.right);
      if (!(right > left)) return false;
    }
    at = c.position;
  }
  return right > sheet.right + 2 || left < sheet.left - 2;
}

/**
 * In the page: the classes that name an element (its `class` attribute), less those that only say how it stands now
 * (open, focused, a QR's wait before its code), so one element is one overflow however it stands. "" where none names it.
 * A kind stays: a primary button (`pri`) and a fault's note are elements of their own.
 */
export function namedBy(classes) {
  const now = /^((is|has)-.+|on|off|open|closed|active|focus|focused|focus-visible|hover|pressed|selected|checked|expanded|collapsed|disabled|loading|busy|um-int-qr-later)$/;
  return (classes ?? "").split(/\s+/).filter((c) => c && !now.test(c)).join(" ");
}

/** The sheet, and the page behind it, read at once: words, buttons, fields, widgets, layout faults. */
export const INSPECT = `(() => {
  const vw = innerWidth, vh = innerHeight;
  const coarse = matchMedia("(pointer: coarse)").matches;
  const sheet = [...document.querySelectorAll(".u-sheet")].filter((s) => s.getClientRects().length).at(-1) || null;
  const page = document.querySelector(".us-page");
  const vis = (e) => !!e && e.getClientRects().length > 0 && getComputedStyle(e).visibility !== "hidden";
  const words = (e) => (e?.innerText ?? "").replace(/[ \\t]+/g, " ").trim();
  const out = { open: !!sheet, faults: [], ux: [] };
  const sheetWords = sheet && page && page.contains(sheet) ? words(sheet) : "";
  out.pageWords = (sheetWords ? words(page).replace(sheetWords, "") : words(page)).slice(0, 4000);
  out.connectBtn = (() => { const b = document.querySelector(".us-page .um-int-connect"); return b && vis(b) ? { label: words(b), disabled: !!b.disabled } : null; })();
  out.stuck = words(document.querySelector(".us-page .um-int-stuck"));
  out.pageActs = [...document.querySelectorAll(".us-page button")].filter(vis).map((b) => words(b)).filter(Boolean).slice(0, 30);
  out.sideways = Math.max(0, document.documentElement.scrollWidth - vw);
  if (out.sideways > 1) out.faults.push({ sev: "P2", code: "sideways-scroll", what: "the page scrolls sideways by " + out.sideways + "px" });
  if (!sheet) return out;
  const r = sheet.getBoundingClientRect();
  out.rect = { x: Math.round(r.left), y: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height) };
  out.title = words(sheet.querySelector(".u-sheet-h"));
  out.words = words(sheet).slice(0, 6000);
  const foot = sheet.querySelector(".u-sheet-f");
  out.buttons = [...sheet.querySelectorAll("button")].filter(vis).map((b) => ({ label: words(b) || b.getAttribute("aria-label") || "", disabled: !!b.disabled, pri: b.classList.contains("pri"), foot: !!foot && foot.contains(b) }));
  const pri = foot ? [...foot.querySelectorAll(".u-btn.pri")].filter(vis).at(-1) : null;
  out.primary = pri ? { label: words(pri), disabled: !!pri.disabled } : null;
  out.fields = [...sheet.querySelectorAll("input:not([type=hidden]):not([type=checkbox]):not([type=radio]), textarea, select")].filter(vis).map((f) => ({ tag: f.tagName.toLowerCase(), type: f.type || "", name: f.name || f.id || "", filled: !!f.value, readonly: !!f.readOnly, label: (f.closest("label")?.innerText || f.getAttribute("aria-label") || f.placeholder || "").trim().slice(0, 60) }));
  out.ways = [...sheet.querySelectorAll(".um-int-setup-top button, .um-int-setup-main [role=radio], .um-int-ways button, .um-int-way")].filter(vis).map((b) => words(b).split("\\n")[0]).slice(0, 12);
  out.widgets = {
    code: words(sheet.querySelector(".um-int-code-v")),
    codeLink: sheet.querySelector(".um-int-code ~ .um-int-say a, .um-int-say .um-int-link, a.um-int-link")?.getAttribute("href") || "",
    approve: !!sheet.querySelector(".um-int-approve"),
    qr: !!sheet.querySelector(".um-int-qr svg, .um-int-qr canvas, .um-int-qr img"),
    asked: [...sheet.querySelectorAll('input[autocomplete="one-time-code"]')].some(vis),
    wait: [...sheet.querySelectorAll(${J(WAITS.join(", "))})].filter(vis).map(words),
    spin: [...sheet.querySelectorAll(".u-spin")].filter(vis).length,
    pair: [...sheet.querySelectorAll(".um-int-pairrows")].some(vis),
    fault: [...sheet.querySelectorAll(".u-note.fault")].filter(vis).map(words),
    links: [...sheet.querySelectorAll("a[href]")].filter(vis).map((a) => a.getAttribute("href")).slice(0, 10),
    permRows: [...sheet.querySelectorAll("li, [role=row]")].filter(vis).length,
    runsOn: words(sheet.querySelector(".um-int-setup-on")).slice(0, 300),
    done: /Connected (as|to)\\b|\\bis connected\\b/.test(words(sheet.querySelector(".um-int-setup-main"))),
    notes: [...sheet.querySelectorAll(".u-note:not(.fault)")].filter(vis).map(words).slice(0, 3),
    fieldErrors: [...new Set([...[...sheet.querySelectorAll(".u-sheet-b svg, .u-sheet-b [data-i]")].filter((g) => /i-fault/.test(g.outerHTML) && !g.closest(".u-note")).map((g) => words(g.parentElement)), ...[...sheet.querySelectorAll(".u-sheet-b *")].filter((e) => vis(e) && !e.closest(".u-note") && [...e.childNodes].some((n) => n.nodeType === 3 && /does not look like|is required|^Enter (a|an|the)\b/.test(n.textContent.trim()))).map(words)])].filter(Boolean).slice(0, 4),
  };
  // Layout: the sheet and its foot on the screen; nothing in it wider than it.
  if (r.left < -1 || r.right > vw + 1) out.faults.push({ sev: "P2", code: "sheet-clipped-x", what: "the sheet runs off the screen sideways (" + Math.round(r.left) + ".." + Math.round(r.right) + " of " + vw + ")" });
  if (foot && vis(foot)) {
    const f = foot.getBoundingClientRect();
    if (f.bottom > vh + 1 || f.top < -1) out.faults.push({ sev: "P2", code: "foot-offscreen", what: "the sheet's foot (its primary) is off the screen (" + Math.round(f.top) + ".." + Math.round(f.bottom) + " of " + vh + ")" });
  }
  const body = sheet.querySelector(".u-sheet-b");
  if (body && body.scrollWidth > body.clientWidth + 2) out.faults.push({ sev: "P2", code: "sheet-overflow-x", what: "the sheet's body is " + (body.scrollWidth - body.clientWidth) + "px wider than the sheet" });
  const wide = [...sheet.querySelectorAll(".u-sheet-b *")].filter((e) => vis(e) && !e.closest("pre, code, .um-int-qr, [data-scroll-x]")).filter((e) => (${sticksOut})(e, r, body, ${J(CUTS)}));
  const first = wide.length ? (${namedBy})(wide[0].getAttribute("class")) || wide[0].tagName.toLowerCase() : "";
  if (wide.length) out.faults.push({ sev: "P2", code: "content-overflow", what: wide.length + " element(s) stick out of the sheet, first: " + first + " '" + words(wide[0]).slice(0, 40) + "'", first });
  // A finger's tap targets (layout-lint's rule: 44px, a segmented part 38px; the area that takes the tap).
  if (coarse) {
    const small = [];
    for (const c of sheet.querySelectorAll("button, a[href], [role=switch], [role=radio], select, input[type=checkbox]")) {
      if (!vis(c)) continue;
      const b = c.getBoundingClientRect();
      if (b.width < 4 || b.height < 4 || b.bottom < 0 || b.top > vh) continue;
      const need = c.matches("[data-slot=segmented-control-item], .seg *, [role=radio]") ? 38 : 44;
      const x = b.left + b.width / 2, y = b.top + b.height / 2;
      const hits = (px, py) => { const h = document.elementFromPoint(px, py); return !!h && (h === c || c.contains(h)); };
      const okH = b.height + 0.5 >= need || (hits(x, y - need / 2 + 1) && hits(x, y + need / 2 - 1));
      const okW = b.width + 0.5 >= need || (hits(x - need / 2 + 1, y) && hits(x + need / 2 - 1, y));
      if (!okH || !okW) small.push((c.getAttribute("aria-label") || words(c) || c.tagName).slice(0, 30) + " " + Math.round(b.width) + "x" + Math.round(b.height));
    }
    if (small.length) out.ux.push({ code: "tap-target", what: small.length + " tap target(s) under 44px: " + small.slice(0, 4).join("; ") });
  }
  // Contrast: the sheet's words against the background they sit on (WCAG AA 4.5:1, 3:1 at 18.66px bold or 24px).
  const rgb = (s) => { const m = String(s).match(/rgba?\\(([^)]+)\\)/); if (!m) return null; const p = m[1].split(/[ ,\\/]+/).filter(Boolean).map(Number); return { r: p[0], g: p[1], b: p[2], a: p.length > 3 ? p[3] : 1 }; };
  const lum = (c) => { const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); }; return 0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b); };
  const bgOf = (e) => { for (let n = e; n; n = n.parentElement) { const c = rgb(getComputedStyle(n).backgroundColor); if (c && c.a > 0.5) return c; } return rgb(getComputedStyle(document.body).backgroundColor) || { r: 255, g: 255, b: 255, a: 1 }; };
  const low = [];
  for (const e of sheet.querySelectorAll("p, span, label, button, a, h2, h3, li, code, dt, dd")) {
    if (!vis(e) || e.closest("[disabled], [aria-disabled=true], .u-sr") || ![...e.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim())) continue;
    const cs = getComputedStyle(e);
    const fg = rgb(cs.color); if (!fg) continue;
    const bg = bgOf(e);
    const a = fg.a ?? 1;
    const mix = { r: fg.r * a + bg.r * (1 - a), g: fg.g * a + bg.g * (1 - a), b: fg.b * a + bg.b * (1 - a) };
    const L1 = lum(mix), L2 = lum(bg);
    const ratio = (Math.max(L1, L2) + 0.05) / (Math.min(L1, L2) + 0.05);
    const px = parseFloat(cs.fontSize), bold = Number(cs.fontWeight) >= 700;
    const need = px >= 24 || (bold && px >= 18.66) ? 3 : 4.5;
    if (ratio + 0.01 < need) low.push(words(e).slice(0, 24) + " " + ratio.toFixed(2) + ":1");
  }
  if (low.length) out.ux.push({ code: "contrast", what: low.length + " text run(s) under AA: " + low.slice(0, 4).join("; ") });
  // Words: placeholders and raw values, retired words, a wall of prose.
  const main = words(sheet.querySelector(".u-sheet-b"));
  for (const [re, code] of [[/\\{[a-z_]+\\}/, "placeholder"], [/\\bundefined\\b|\\bnull\\b|\\[object Object\\]|\\bNaN\\b/, "raw-value"]]) {
    const m = main.match(re);
    if (m) out.faults.push({ sev: "P2", code, what: "the sheet shows '" + m[0] + "'" });
  }
  if (/\\bNodes?\\b/.test(main)) out.ux.push({ code: "glossary", what: "says Node (the glossary's word is machine)" });
  if (/Needs you/.test(main)) out.ux.push({ code: "glossary", what: "says Needs you (retired: Inbox)" });
  const paras = [...sheet.querySelectorAll(".u-sheet-b p")].filter(vis).map(words);
  const n = paras.join(" ").split(/\\s+/).filter(Boolean).length;
  out.proseWords = n;
  if (n > 120) out.ux.push({ code: "prose-wall", what: n + " words of prose in the sheet (structured rows or steps read faster)" });
  return out;
})()`;

// ------------------------------------------------------------------ one cell

/** One viewport and theme, in this process: its own hub, nodes and browser. The records. */
async function runCell(cell, picked, opts) {
  const { openApp } = await import("../client/app/test/browser.mjs");
  const live = await import("../client/app/test/integrations-live-node.mjs");
  const vp = VIEWPORTS[cell.viewport];
  const mode = THEMES[cell.theme];
  const tag = `${cell.viewport}-${cell.theme}`;
  const records = [];
  const notes = [];
  const shotsDir = opts.shots ? join(opts.shots, tag) : "";
  if (shotsDir) mkdirSync(shotsDir, { recursive: true });
  const t0 = Date.now();
  process.env.PILL_DEMO_HUB_ENV = J({ ...JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}"), ...TRACK.env });
  const app = await openApp({ width: vp.width, height: vp.height, plugins: true, scale: 1, hover: !vp.finger, chrome: vp.finger ? ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"] : [], listen: true, ...(opts.dist ? { dist: opts.dist } : {}) });
  let node = null;
  let mac = null;
  try {
    const hub = app.hub;
    // A read that fails is a P1 of its own (once per kind and reason): every phantom-row check that read nothing
    // would pass.
    const unreadable = new Set();
    const rows = (kind) => {
      try {
        const got = live.rows(hub, kind);
        if (!Array.isArray(got)) throw new Error(`not a list: ${J(got).slice(0, 120)}`);
        return got;
      } catch (e) {
        const why = String(e?.message ?? e).split("\n")[0].slice(0, 240);
        if (!unreadable.has(`${kind}|${why}`)) {
          unreadable.add(`${kind}|${why}`);
          records.push({ id: "*", cell: tag, phase: "rows", findings: [{ sev: "P1", code: "rows-unreadable", what: `the hub's ${kind} rows could not be read, so its phantom-row checks did not run: ${why}` }], ux: [] });
        }
        return [];
      }
    };
    const studio = rows("node").find((n) => n.name === "Studio server");
    node = await live.liveNode(app, { env: TELEGRAM_APP });
    const machinesAt = () => rows("node").filter((n) => !n.revoked).map((n) => ({ id: n.id, name: n.name, os: n.os ?? "" }));
    notes.push(`machines (linux phase): ${J(machinesAt())}`);
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB({ studio: studio?.id ?? "", studioOs: opts.studioOs }) });
    if (vp.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const openHome = async () => {
      await app.send("Page.navigate", { url: "about:blank" });
      await sleep(200);
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)} && !!globalThis.__um && Array.isArray(__pill.the?.()?.status?.features)`, 30_000);
      await sleep(400);
    };
    await openHome();
    const baseline = { conns: rows("integration_connection").map((c) => c.integration_id), profiles: rows("integration_profile").map((p) => p.integration_id) };
    notes.push(`seeded before the sweep: connections ${J(baseline.conns)}; profiles ${J(baseline.profiles)}`);
    const ctx = { app, hub, rows, baseline, tag, cell, shotsDir, opts, notes, nodeId: node.id, reopen: openHome };

    // Phase linux: every manifest; the macOS-only ones must say they need a Mac.
    for (const m of picked) {
      const rec = await sweepOne(ctx, m, { phase: "linux", expectOffer: m.linux });
      records.push(rec);
      if (opts.progress) console.error(`[${tag}] linux ${m.id}: ${rec.findings.length ? rec.findings.map((f) => f.sev + " " + f.code).join(", ") : "ok"} (${rec.ms}ms)`);
    }
    // Phase macos: a stand-in Mac paired, and each manifest Linux cannot keep driven through its sheet.
    const macOnly = picked.filter((m) => !m.linux);
    if (macOnly.length) {
      mac = await macStandIn(app, live);
      ctx.mac = { id: mac.id, name: MAC_NAME };
      await sleep(1500);
      notes.push(`machines (macos phase): ${J(machinesAt())}`);
      await openHome();
      for (const m of macOnly) {
        const rec = await sweepOne(ctx, m, { phase: "macos", expectOffer: true });
        records.push(rec);
        if (opts.progress) console.error(`[${tag}] macos ${m.id}: ${rec.findings.length ? rec.findings.map((f) => f.sev + " " + f.code).join(", ") : "ok"} (${rec.ms}ms)`);
      }
    }
    // The list at the end: no row the sweep left behind in Added.
    await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: [] })} }), true)`);
    await sleep(1500);
    const listed = String(await app.run(`(document.querySelector('[aria-label="Added integrations"]')?.innerText ?? '')`).catch(() => ""));
    const added = new Set(records.flatMap((r) => (r.checks?.steps ?? []).filter((s) => /^Add /.test(s)).map(() => r.id)));
    let left = rows("integration_connection").map((c) => c.integration_id).filter((id) => !baseline.conns.includes(id));
    // A tool a sheet's own "Add <tool>" step connected on purpose (Uber adds Web Browser) stays: a note, not a phantom.
    if (added.size && left.includes("agent-browser")) {
      records.push({ id: "agent-browser", cell: tag, phase: "end", findings: [], ux: [{ code: "added-tool-stays", what: `Web Browser stays connected after ${[...added].join(", ")}'s sheet was cancelled: its "Add Web Browser" step connected it` }] });
      left = left.filter((id) => id !== "agent-browser");
    }
    notes.push(`after the sweep: Added list ${J(listed.replace(/\s+/g, " ").slice(0, 600))}; hub connections not seeded ${J(left)}`);
    records.push(...leftoverRecords(left, tag));
    const errors = app.said.filter((s) => s.level === "error").map((s) => s.text.slice(0, 300));
    notes.push(`page errors: ${errors.length}${errors.length ? ` (first: ${J(errors.slice(0, 5))})` : ""}`);
  } finally {
    mac?.stop();
    await node?.stop().catch(() => {});
    await app.close();
  }
  return { cell: tag, records, notes, ms: Date.now() - t0 };
}

/**
 * One `phantom-row-end` record a leftover integration (its connections' `integration_id`s, one an id however many it
 * left), so a known one can be waived by its id and never hides a new one.
 */
export function leftoverRecords(left, cell) {
  const ids = [...new Set(left)];
  return ids.map((id) => {
    const n = left.filter((x) => x === id).length;
    const all = ids.length > 1 ? ` (${ids.length} integrations left in all)` : "";
    return { id, cell, phase: "end", findings: [{ sev: "P1", code: "phantom-row-end", what: `${n > 1 ? `${n} connections` : "a connection"} left on the hub after the sweep${all}` }], ux: [] };
  });
}

/** What the stand-in Mac is called. */
const MAC_NAME = "Mac stand-in";

/** A stand-in node that says it is macOS, paired to the hub: `{ id, stop() }`. */
async function macStandIn(app, live) {
  const paired = JSON.parse(execFileSync(live.HUB, ["pair", MAC_NAME, "--data", app.hub]).toString());
  if (!paired.ok || !paired.node) throw new Error(`pair the Mac stand-in: ${J(paired)}`);
  const addr = readFileSync(join(app.hub, "nodes.addr"), "utf8").trim();
  const child = spawn(STAND_IN, ["--hub", addr, "--node", paired.node, "--key", paired.key, "--os", "macOS 26.1", "--machine", "Mac mini"], { stdio: ["pipe", "ignore", "ignore"] });
  let failed = null;
  child.on("error", (e) => (failed = e));
  child.on("exit", (code, sig) => (failed ??= new Error(`exited ${code ?? sig}`)));
  child.stdin.on("error", () => {});
  let online = false;
  for (let i = 0; i < 100 && !failed && !online; i++) {
    try {
      const s = JSON.parse(execFileSync(live.HUB, ["get", "status", "{}", "--data", app.hub]).toString());
      online = J(s.result?.connected ?? s.connected ?? []).includes(paired.node);
    } catch {}
    if (!online) await sleep(150);
  }
  // The macOS phase without its Mac would sweep nothing it says it swept: the cell fails instead.
  if (failed || !online) {
    child.kill("SIGKILL");
    throw new Error(`the Mac stand-in (${STAND_IN}) ${failed ? `failed: ${failed.message}` : "never came online"}`);
  }
  return { id: paired.node, stop: () => child.kill("SIGKILL") };
}

// ------------------------------------------------------------------ one manifest

/** How often the page's words say it is connected or signed in ("Not connected" aside). */
const claims = (w) => ((w ?? "").replace(/Not connected|Added integrations/g, "").match(/\b(Connected|Signed in)\b/g) ?? []).length;

const text = (sel) => `(document.querySelector(${J(sel)})?.innerText ?? '')`;
const SHEET = `[...document.querySelectorAll('.u-sheet')].some((s) => s.getClientRects().length)`;
/** The top sheet still loads its sign-in options: a skeleton shows, and no fault says they did not come. */
const LOADING = `(() => { const s = [...document.querySelectorAll('.u-sheet')].at(-1); return !!s && !s.querySelector('.u-note.fault') && [...s.querySelectorAll('.u-sk')].some((e) => e.getClientRects().length); })()`;

/**
 * What `m`'s page owes in `phase` (`offerDrawn`): "connect" where a machine can keep it, or where the page is its
 * parent's and Linux runs that one; "note" where none can; "" where it is connected already (`seeded`).
 */
export const owedOn = (m, phase, seeded = false) => (seeded ? "" : phase === "macos" || m.linux || m.under?.linux ? "connect" : "note");

/** Drives one manifest through its checks in one cell: the record. */
async function sweepOne(ctx, m, { phase, expectOffer }) {
  const { app, opts } = ctx;
  const t0 = Date.now();
  const rep = opts.reps.has(m.id);
  const rec = { id: m.id, name: m.name, kind: m.kind, flow: m.flow, cell: ctx.tag, phase, rep, checks: {}, findings: [], ux: [], shots: [], closes: [], errors: [], ms: 0 };
  const find = (sev, code, what, state = "") => rec.findings.push({ sev, code, what, ...(state ? { state } : {}) });
  try {
    await setStub(app, { mode: "hang", hangAt: m.flow === "none" ? "install" : "probe", kind: challengeKind(m) });
    const seeded = ctx.baseline.conns.includes(m.id);
    const pre = await goDetail(ctx, rec, m, owedOn(m, phase, seeded));
    if (!pre) {
      find("P1", "detail-missing", "its page in Settings → Integrations did not draw");
      return rec;
    }
    if (seeded) {
      rec.checks.skipped = "the demo seeds it connected: its page is the connected one";
      return rec;
    }
    // Invariant 1a: offered where a machine can keep it; said plainly where none can.
    rec.checks.offer = pre.connectBtn ? pre.connectBtn.label : "";
    if (!expectOffer && m.under?.linux) {
      // Its page is its parent's, which Linux runs: that one's Connect is right, and must not lead to the child.
      await childNotOffered(ctx, rec, m, pre);
      return rec;
    }
    if (!expectOffer) {
      rec.checks.unsupported = pre.stuck;
      if (pre.connectBtn) find("P1", "offers-unrunnable", `offers "${pre.connectBtn.label}" though no machine the member has can run it (${m.os.join(", ")})`);
      else if (!pre.stuck) find("P2", "unsupported-silent", "no Connect and nothing says why");
      else if (!pre.pageActs.some((a) => /Add a machine/i.test(a))) find("P2", "unsupported-dead-end", `says "${pre.stuck}" with no way on (Add a machine)`);
      await snap(ctx, rec, "unsupported", true);
      if (!pre.connectBtn) return rec;
    } else if (!pre.connectBtn) {
      find("P1", "no-connect", `no Connect on its page${pre.stuck ? `: "${pre.stuck}"` : ""}`);
      await snap(ctx, rec, "no-connect", true);
      return rec;
    } else if (pre.connectBtn.disabled) find("P1", "connect-disabled", `"${pre.connectBtn.label}" is disabled on its page`);
    if (m.under && !(await inTime(app, `(${runsChild(m)})(${WHAT_RUNS})`, DRAWN_MS))) find("P1", "child-not-offered", `${m.under.name}'s page does not say ${m.name} under What runs, though ${ctx.mac?.name} can run it`);
    rec.claims = claims(pre.pageWords);
    if (rec.claims) rec.ux.push({ code: "connected-word-idle", what: `its page says Connected or Signed in ${rec.claims}x before anything is set up (its own copy?)` });

    // Invariants 1-3, once for each close.
    const closes = opts.closes === "all" || rep ? CLOSES : [CLOSES[opts.index(m.id) % CLOSES.length]];
    for (const [i, method] of closes.entries()) {
      await setStub(app, { mode: "hang", hangAt: m.flow === "none" ? "install" : "probe", kind: challengeKind(m) });
      const r = await pressThrough(ctx, rec, m, { snapIdle: i === 0, snapChallenge: i === 0, opening: { attempt: i + 1, of: closes.length, method } });
      if (!r) break;
      const c = await closeAndCheck(ctx, rec, m, method);
      rec.closes.push(c);
    }

    // Invariant 4: a machine call refused with a raw reason.
    const passes = opts.errors === "none" ? [] : opts.real.has(m.id) ? ["real"] : opts.errors === "all" || rep ? (rep ? [0, 1] : [0]).map((k) => ({ ...RAW[(opts.index(m.id) + k * 2) % RAW.length], ...(k && m.flow === "extension_pair" ? { at: "pair" } : {}) })) : [];
    await refusalChecks(rec, passes, (raw) => errorPass(ctx, rec, m, raw));
  } catch (e) {
    find("P2", "harness", `the matrix could not finish it: ${String(e.message ?? e).slice(0, 300)}`);
    await ctx.reopen().catch(() => {});
  } finally {
    rec.ms = Date.now() - t0;
    rec.sent = await app.run(`(globalThis.__um?.sent ?? []).slice(-30).map((s) => s.name.replace('integration.', '') + (s.step ? ':' + s.step : '') + (s.held ? '(held)' : '') + (s.refused ? (s.refused === ${J(UNANSWERED)} ? '(unanswered)' : '(refused)') : ''))`).catch(() => []);
    await app.run(`(globalThis.__um && (globalThis.__um.sent = []), true)`).catch(() => {});
  }
  return rec;
}

// An extension's pairing is the desktop app's alone: for it, the page poses as the desktop app on the Studio server.
const setStub = (app, s) => app.run(`(() => { const u = globalThis.__um; if (!u) return false; Object.assign(u, ${J({ reason: "", failAt: "", probed: false, ...s })}); u.here = u.kind === "extension_pair" ? u.studio : ""; return true; })()`);

/** A Connect drawn later than this on its page is said (`connect-late`): one on time is there in well under a second. */
export const OFFER_SLOW_MS = 4_000;

/** In the page: whether the page has `sel`; and which it says, "connect" (its Connect), "note" (`um-int-stuck`) or "". */
const onPage = (sel) => `!!document.querySelector('.us-page ${sel}')`;
const OFFER = `${onPage(".um-int-connect")} ? "connect" : ${onPage(".um-int-stuck")} ? "note" : ""`;

/**
 * Waits until its page says what it `owes` (`owedOn`): "connect" (its Connect) or "note" (why no machine can keep it, or
 * a Connect it should not offer); "" owes neither. A page says no machine is connected (`um-int-stuck`) only once the
 * machines' list is in, so where Connect is owed that note is wrong however briefly it stands: it is no answer, Connect
 * is still waited for, and `noted` says it was there. One that stands for `ms` is the answer, and is a `no-connect`.
 * `{ drawn, ms, noted }`: whether what is owed came, how long that took, and whether the note stood where Connect is owed.
 */
export async function offerDrawn(app, owes, ms = DRAWN_MS) {
  if (!owes) return { drawn: true, ms: 0, noted: false };
  const t = Date.now();
  const seen = await app.until(OFFER, ms).catch(() => "");
  const noted = owes === "connect" && seen === "note";
  const drawn = noted ? await inTime(app, onPage(".um-int-connect"), Math.max(0, ms - (Date.now() - t))) : !!seen;
  return { drawn, ms: Date.now() - t, noted };
}

/**
 * `offerDrawn` for a page timed from now (its sheet just closed) while something else is waited for: `look` at it on the
 * way, then wait for it with `drawn`. A Connect up since an earlier look is timed to that look, not to the wait it stood
 * through; a note any look saw where Connect is owed is `noted`.
 */
export function offerFrom(app, owes) {
  const t = Date.now();
  let upAt = null;
  let noted = false;
  const look = async () => {
    const seen = owes === "connect" ? await app.run(OFFER).catch(() => "") : "";
    noted ||= seen === "note";
    upAt = seen === "connect" ? (upAt ?? Date.now() - t) : null;
  };
  const drawn = async () => {
    await look();
    if (upAt !== null) return { drawn: true, ms: upAt, noted };
    const offer = await offerDrawn(app, owes);
    return { ...offer, ms: owes ? Date.now() - t : 0, noted: noted || offer.noted };
  };
  return { look, drawn };
}

/**
 * Keeps how long a page took to draw the Connect it owes (`checks.offerMs`, the longest), and says so where it came late
 * or in place of the note that no machine is connected: a member reads that note as the answer. One UX note a record: a
 * wait that note stood in (`noted`) before one that was only slow, whatever each took, then the longer; a Connect that
 * never came is a finding of its own, not this.
 */
export function offerTimed(rec, { drawn, ms, noted }, when) {
  rec.checks.offerMs = Math.max(rec.checks.offerMs ?? 0, ms);
  if (!drawn || (!noted && ms <= OFFER_SLOW_MS)) return;
  const was = rec.ux.find((u) => u.code === "connect-late");
  if (was && (was.noted === noted ? was.ms >= ms : was.noted)) return;
  const note = { code: "connect-late", what: `${when}, its page ${noted ? "first said no machine that can keep it is connected, then drew" : "was slow to draw"} Connect, ${ms}ms in`, ms, noted };
  if (was) Object.assign(was, note);
  else rec.ux.push(note);
}

/** Its detail page, drawn, with what it `owes` (`offerDrawn`): what it says. */
async function goDetail(ctx, rec, m, owes) {
  const { app } = ctx;
  await closeAnySheet(app);
  const t = Date.now();
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: [m.id] })} }), true)`);
  // One shown under another's entry opens that one's page: read only once the address is that page's.
  if (m.under && !(await inTime(app, `location.hash.endsWith(${J(`/integrations/${m.under.id}`)})`, 15_000))) return null;
  const ok = await app.until(`!!document.querySelector('.us-page #us-t')?.textContent && (!!document.querySelector('.us-page .um-int-connect') || !!document.querySelector('.us-page .um-int-stuck') || !!document.querySelector('.us-page .um-int-intro'))`, 15_000).then(
    () => true,
    () => false,
  );
  if (!ok) return null;
  const offer = await offerDrawn(app, owes);
  if (owes === "connect") offerTimed(rec, { ...offer, ms: Date.now() - t }, "opened");
  await sleep(250);
  return app.run(INSPECT);
}

// ------------------------------------------------------------------ one shown under another's entry (`under`)

/** In the page: the rows of the page's "What runs", each as its words. */
const WHAT_RUNS = `[...document.querySelectorAll('.us-page section[aria-labelledby="int-runs"] li')].filter((e) => e.getClientRects().length).map((e) => e.innerText.replace(/\\s+/g, ' ').trim())`;

/** Whether rows of "What runs" name the child `m`: its program, or a "Tool for" row of its own. A function's source, for the page. */
export const runsChild = (m) => `(rows) => rows.some((r) => r.includes(${J(m.program)}) || r.startsWith(${J(`Tool for ${m.name.replace(/ Browser$/, "")}`)}))`;

/** In the page: the top sheet's browser choice, once the machine has said what it has: the ids offered, else null. */
const CHOICE = `(() => { const c = [...document.querySelectorAll('.u-sheet')].at(-1)?.querySelector('.um-int-chips:not([data-wait])'); return c?.getClientRects().length ? [...c.querySelectorAll('[data-browser]')].map((b) => b.dataset.browser) : null; })()`;

/**
 * What is wrong with a parent's page and sheet where no machine can run the child: `[{ sev, code, what }]`, none where
 * the child is offered in neither. `runs` is WHAT_RUNS, `choice` CHOICE, `all` whether "Other browsers" opened, so that
 * every browser was in it. Either one not drawn, or read in part, is a finding of its own: what was never read never
 * passes for a child not offered.
 */
export function childOffers(m, { runs, choice, all }) {
  const out = [];
  const add = (code, what) => out.push({ sev: "P1", code, what });
  const none = `though no machine the member has can run it (${m.os.join(", ")})`;
  if (!runs?.length) add("what-runs-missing", `${m.under.name}'s page has no What runs, so whether it names ${m.name} is not known`);
  else if (new Function(`return ${runsChild(m)}`)()(runs)) add("offers-unrunnable", `${m.under.name}'s page names ${m.name} under What runs ${none}`);
  if (!choice?.length) add("browser-choice-missing", `${m.under.name}'s sheet offers no browser, so whether it offers ${m.name} is not known`);
  else if (choice.includes(m.id)) add("offers-unrunnable", `${m.under.name}'s sheet offers ${m.name} ${none}`);
  else if (!all) add("browser-choice-missing", `"Other browsers" in ${m.under.name}'s sheet did not open, so whether it offers ${m.name} there is not known`);
  return out;
}

/** Phase linux of a child whose parent Linux runs: the parent's page and sheet open, and offer the child in neither. */
async function childNotOffered(ctx, rec, m, pre) {
  const { app } = ctx;
  const find = (sev, code, what) => rec.findings.push({ sev, code, what });
  if (!pre.connectBtn || pre.connectBtn.disabled) {
    find("P1", pre.connectBtn ? "connect-disabled" : "no-connect", `${m.under.name}'s page ${pre.connectBtn ? `has "${pre.connectBtn.label}" disabled` : `offers no Connect${pre.stuck ? `: "${pre.stuck}"` : ""}`}`);
    await snap(ctx, rec, "no-connect", true);
    return;
  }
  rec.claims = claims(pre.pageWords);
  const runs = await app.run(WHAT_RUNS);
  if (!(await openConnect(ctx, rec, { attempt: 1, of: 1, method: "x" }))) return;
  let choice = null;
  let all = false;
  if (await inTime(app, `!!${CHOICE}`, DRAWN_MS)) {
    // Every browser it has, those under "Other browsers" too.
    await app.run(`(() => { const b = [...document.querySelectorAll('.u-sheet')].at(-1)?.querySelector('.um-int-chips-more[aria-expanded="false"]'); b?.click(); return true; })()`);
    all = await inTime(app, `!!document.querySelector('.u-sheet .um-int-chips-more[aria-expanded="true"]')`, DRAWN_MS);
    choice = await app.run(CHOICE);
  }
  rec.checks.under = { parent: m.under.id, runs, choice, all };
  const wrong = childOffers(m, { runs, choice, all });
  rec.findings.push(...wrong);
  await atRest(app);
  await snap(ctx, rec, "unsupported", wrong.length > 0);
  rec.closes.push(await closeAndCheck(ctx, rec, m, "x"));
}

/**
 * The child `m` chosen in its parent's open sheet, as a person does: `mac` (`{ id, name }`) under Runs on, then its
 * chip, which that machine alone offers. The machine first: the child's own check begins as its body is drawn, and
 * begins again on another machine. "" once the child's own body is up on that Mac (a local permission's rows, "What Dia
 * needs on Mac stand-in"), else what never came: the parent's body is never read as the child's.
 */
export async function chooseChild(app, m, mac, ms = DRAWN_MS) {
  const inSheet = (body) => `(() => { const s = [...document.querySelectorAll('.u-sheet')].at(-1); if (!s) return false; ${body} })()`;
  // Each looks, and presses only while it is not chosen yet; so asked again, it changes nothing.
  const machine = inSheet(`const on = s.querySelector('[data-k="on"]'); const sel = on?.querySelector('select'); if (!sel) return on?.querySelector('.um-int-v')?.textContent.trim() === ${J(mac.name)}; if (sel.value === ${J(mac.id)}) return true; if (![...sel.options].some((o) => o.value === ${J(mac.id)} && !o.disabled)) return false; sel.value = ${J(mac.id)}; for (const e of ['input', 'change']) sel.dispatchEvent(new Event(e, { bubbles: true })); return false;`);
  if (!(await inTime(app, machine, ms))) return `Runs on never offers ${mac.name}`;
  const chip = inSheet(`const c = s.querySelector('.um-int-chips:not([data-wait]) [data-browser=${J(m.id)}]'); if (!c) return false; if (c.getAttribute('aria-checked') === 'true') return true; c.click(); return false;`);
  if (!(await inTime(app, chip, ms))) return `it is never among the browsers on ${mac.name}`;
  if (m.flow !== "local_permission") return "";
  const body = inSheet(`return [...s.querySelectorAll('ul[aria-label]')].some((u) => u.getClientRects().length && /^What .+ needs on /.test(u.getAttribute('aria-label')) && u.getAttribute('aria-label').endsWith(${J(` needs on ${mac.name}`)}));`);
  return (await inTime(app, body, ms)) ? "" : `chosen on ${mac.name}, its permissions are never drawn`;
}

async function closeAnySheet(app) {
  if (!(await app.run(SHEET).catch(() => false))) return;
  await app.run(`(() => { for (const b of document.querySelectorAll('.u-sheet .u-sheet-x')) b.click(); return true; })()`);
  await app.until(`!(${SHEET})`, 4000).catch(() => {});
  // A close that asked first ("Stop and close?"): yes.
  await app.run(`(() => { const b = [...document.querySelectorAll('.u-confirm button')].find((b) => /^(Close|Stop|Discard|Leave)/.test(b.textContent.trim())); b?.click(); return true; })()`).catch(() => {});
  await sleep(300);
}

/** The longest a sheet's sign-in options may load before it is read as it stands. */
export const OPTIONS_MS = 15_000;

/**
 * Waits until the sheet's sign-in options are in, or are said not to have come: `{ ms, settled }`. A sheet opened before
 * the hub's catalog came shows a skeleton first, where that catalog may change its ways in.
 */
export async function optionsWait(app, most = OPTIONS_MS) {
  const t = Date.now();
  const settled = await app.until(`!${LOADING}`, most).then(
    () => true,
    () => false,
  );
  return { ms: Date.now() - t, settled };
}

/** What a sheet says where its sign-in options did not come (`CatalogWait`, SetupSheet.tsx), over its own "Try again". */
export const OPTIONS_LOST = "Sign-in options did not load.";
/** The fewest times "Try again" is pressed for them before they are given up on: a crowded hub answers one of these. */
export const OPTIONS_TRIES = 3;
/**
 * The least time they are tried for, from the first fault: with the page's line to the hub down each read is refused at
 * once, and OPTIONS_TRIES presses alone would be over in 1.5 s, before the line is back.
 */
export const OPTIONS_RETRY_MS = 30_000;

const LOST = `(() => { const s = [...document.querySelectorAll('.u-sheet')].at(-1); return !!s && [...s.querySelectorAll('.u-note.fault')].some((e) => e.getClientRects().length && e.textContent.includes(${J(OPTIONS_LOST)})); })()`;
const TRY_AGAIN = `(() => { const b = ${LOST} && [...[...document.querySelectorAll('.u-sheet')].at(-1).querySelectorAll('.u-sheet-f .u-btn.pri')].find((b) => /^Try again$/.test(b.textContent.trim())); if (!b) return false; b.click(); return true; })()`;

/**
 * `optionsWait`, and past the sheet's own fault where the options did not come: "Try again" is pressed as a person
 * would, and they are waited for anew, until both `tries` tries and `least` ms since the first fault are spent.
 * `{ ms, settled, retries, lost }`: `ms` in all, `lost` when the fault still stands. Never read as the sheet's form: its
 * primary is that "Try again", with nothing to fill.
 */
export async function optionsIn(app, { most = OPTIONS_MS, tries = OPTIONS_TRIES, least = OPTIONS_RETRY_MS, pause = 500 } = {}) {
  const t = Date.now();
  let retries = 0;
  let since = 0;
  for (let k = 0; ; k++) {
    const { settled } = await optionsWait(app, most);
    const lost = settled && !!(await app.run(LOST));
    if (lost) since ||= Date.now();
    if (!lost || (k >= tries && Date.now() - since >= least)) return { ms: Date.now() - t, settled, retries, lost };
    // Not pressed where the options came by themselves just now: the next look finds them.
    if (await app.run(TRY_AGAIN)) retries++;
    await sleep(pause);
  }
}

/**
 * The longest the page may take to draw what it owes at once (the sheet a press opens, the end of a refused call's
 * spinner): a crowded machine draws it late, and one never drawn is a P1. A page on time is never waited on.
 */
export const DRAWN_MS = 20_000;

const inTime = (app, expression, ms) =>
  app.until(expression, ms).then(
    () => true,
    () => false,
  );

/** Whether the sheet a press opens is drawn. */
export const sheetOpened = (app, ms = DRAWN_MS) => inTime(app, SHEET, ms);

/** Whether a refused call is said as a fault, or at least nothing spins any more (the sheet back, or gone). */
export const refusalSettled = (app, ms = DRAWN_MS) =>
  inTime(app, `!!document.querySelector('.u-sheet .u-note.fault') || ![...document.querySelectorAll('${GOING}')].some((e) => e.getClientRects().length)`, ms);

/**
 * Its sheet opened from the page's own Connect (or, `already`, opened for it), its sign-in options in: whether it can be
 * read; a finding says why not.
 */
export async function openConnect(ctx, rec, opening, already = false) {
  const { app } = ctx;
  const find = (sev, code, what, state = "", more = {}) => rec.findings.push({ sev, code, what, ...(state ? { state } : {}), ...more });
  if (!already) await markSent(app, rec);
  if (!already) await app.until(`!!document.querySelector('.us-page .um-int-connect')`, DRAWN_MS).catch(() => {});
  if (!already) await app.run(`(() => { const b = document.querySelector('.us-page .um-int-connect'); if (!b) return false; b.scrollIntoView({ block: 'center' }); b.click(); return true; })()`);
  const pressed = Date.now();
  const opened = await sheetOpened(app);
  rec.checks.sheetMs = Math.max(rec.checks.sheetMs ?? 0, Date.now() - pressed);
  if (!opened) {
    find("P1", "sheet-not-open", `pressing Connect opened no sheet in ${DRAWN_MS / 1000}s`);
    await snap(ctx, rec, "sheet-not-open", true);
    return false;
  }
  const options = await optionsIn(app);
  rec.checks.optionsMs = Math.max(rec.checks.optionsMs ?? 0, options.ms);
  if (!options.settled) rec.checks.optionsLate = true;
  if (options.retries || options.lost) {
    (rec.checks.optionsLost ??= []).push({ ...opening, ms: options.ms, retries: options.retries, loaded: options.settled && !options.lost });
    if (options.lost) {
      const late = { ...opening, optionsMs: Date.now() - pressed, retries: options.retries };
      find("P1", "options-not-loaded", `its sign-in options never loaded (${openingAt(late)})`, "", late);
      await snap(ctx, rec, `options-not-loaded-${openingFile(opening)}`, true);
      return false;
    }
    rec.ux.push({ code: "options-retried", what: `its sign-in options did not load at first; ${triedAgain(options.retries)}, ${options.settled ? "in" : "still loading"} after ${options.ms}ms (${openingWords(opening)})` });
  }
  return true;
}

/**
 * Opens its sheet from the page's own Connect, picks the first way where there are several, fills what it asks with
 * made-up values, and presses the primary: the state then, or null where it could not go on.
 */
export async function pressThrough(ctx, rec, m, { snapIdle, snapChallenge, fail = false, opened: already = false, opening = { attempt: 1, of: 1, method: "" } }) {
  const { app } = ctx;
  const find = (sev, code, what, state = "", more = {}) => rec.findings.push({ sev, code, what, ...(state ? { state } : {}), ...more });
  if (!(await openConnect(ctx, rec, opening, already))) return null;
  // One shown under another's entry: chosen in that one's sheet, so what follows is its own way in and never its parent's.
  if (m.under) {
    const why = await chooseChild(app, m, ctx.mac);
    (rec.checks.under ??= { parent: m.under.id, on: ctx.mac.name, chosen: 0 }).chosen += why ? 0 : 1;
    if (why) {
      find("P1", "child-not-offered", `${m.under.name}'s sheet does not set it up: ${why} (${openingAt(opening)})`, "", opening);
      await snap(ctx, rec, `child-not-offered-${openingFile(opening)}`, true);
      return null;
    }
  }
  // Measured once the sheet has come to rest (a phone's slides up from below the screen).
  await atRest(app);
  await sleep(250);
  let idle = await app.run(INSPECT);
  // Several ways in: the list first, then the first way.
  if (!idle.primary && idle.buttons.some((b) => !b.foot)) {
    const picked = await app.run(`(() => { const s = [...document.querySelectorAll('.u-sheet')].at(-1); const b = [...s.querySelectorAll('.um-int-setup-main button, .um-int-setup-main [role=button], .um-int-setup-main li a')].find((b) => b.getClientRects().length && !b.disabled); if (!b) return ''; const t = b.innerText.split('\\n')[0]; b.click(); return t; })()`);
    if (picked) {
      rec.checks.wayPicked = picked;
      await sleep(500);
      await atRest(app);
      idle = await app.run(INSPECT);
    }
  }
  if (snapIdle) {
    rec.checks.idle = summarize(idle);
    addFaults(rec, idle, "idle");
    await snap(ctx, rec, "idle", false);
  }
  if (!idle.words) find("P1", "sheet-blank", "the sheet opened blank", "idle");
  // Fill every field it asks with made-up values, as a person types.
  const typed = await fillFields(app, m.samples);
  TYPED.set(rec, [...(TYPED.get(rec) ?? []), ...typed]);
  // A machine's own permissions are checked as the sheet opens: Connect follows once they are found allowed.
  if (m.flow === "local_permission" && !fail) await inTime(app, `(() => { const p = [...document.querySelectorAll('.u-sheet .u-sheet-f .u-btn.pri')].at(-1); return !!p && !p.disabled; })()`, DRAWN_MS);
  // A phone is never at the machine, whatever the page says of itself: it says where to finish, and pairs nothing.
  if (m.flow === "extension_pair" && ctx.cell.viewport === "phone") {
    await inTime(app, `!!document.querySelector('.u-sheet .u-note, .u-sheet .u-sheet-f .u-btn.pri')`, DRAWN_MS);
    const there = await app.run(INSPECT);
    const wrong = pairsAway(there);
    if (wrong) {
      find("P1", "pairs-away", `on a phone, ${wrong} (${openingAt(opening)})`, "idle", opening);
      await snap(ctx, rec, `pairs-away-${openingFile(opening)}`, true);
    } else rec.checks.blocked = there.widgets.notes.join(" ").slice(0, 200);
    return there;
  }
  // An extension's first half finds out whether this page is at its machine, then offers "Continue": never offered is a P1.
  if (m.flow === "extension_pair") await inTime(app, `!!document.querySelector('.u-sheet .u-sheet-f .u-btn.pri:not(:disabled)')`, DRAWN_MS);
  const ready = await app.run(INSPECT);
  if (!ready.primary) {
    const why = [...ready.widgets.notes, ...ready.widgets.fault].join(" ");
    // The page poses as the desktop app at that machine (`setStub`), so "Open Pill on …" here is a pairing never tried,
    // not a step that is rightly another screen's: a code of its own, never waived (UNWAIVABLE, gate-verdict.mjs). A real
    // pass is on the real node, where it is.
    if (m.flow === "extension_pair" && opening.refusal !== "real") {
      find("P1", "pairing-not-tried", `at its machine, the sheet offers no way to begin pairing${why ? `: "${why.slice(0, 200)}"` : ""} (${openingAt(opening)})`, "idle", opening);
      await snap(ctx, rec, `pairing-not-tried-${openingFile(opening)}`, true);
      return ready;
    }
    if (why) rec.checks.blocked = why.slice(0, 200);
    else if (!fail) find("P2", "no-primary", `no primary action in the sheet's foot, and nothing says why (buttons: ${ready.buttons.map((b) => b.label).join(", ") || "none"})`, "idle");
    return ready;
  }
  if (ready.primary.disabled) {
    if (!fail) {
      find("P1", "stuck-disabled", `"${ready.primary.label}" stays disabled with every field filled${ready.widgets.fault.length ? ` (it says: ${ready.widgets.fault.join(" ")})` : ""}`, "idle");
      await snap(ctx, rec, "stuck-disabled", true);
    }
    return ready;
  }
  rec.checks.primary = ready.primary.label;
  // As a person's own press (`userGesture`): after a script's bare click() the browser holds a vendor's page back, and the
  // sheet asks for it to be opened instead of waiting on it.
  const press = async () => (await app.send("Runtime.evaluate", { expression: `(() => { const p = [...document.querySelectorAll('.u-sheet .u-sheet-f .u-btn.pri')].at(-1); if (!p || p.disabled) return ''; p.scrollIntoView({ block: 'end' }); const t = p.innerText.trim(); p.click(); return t; })()`, returnByValue: true, userGesture: true })).result?.value ?? "";
  await press();
  if (fail) return ready;
  // The challenge (or the wait) as the machine's answer is held. A primary that only readies the next step (Uber's
  // "Add Web Browser" before "Open sign-in window") is pressed on, up to twice.
  const want = challengeOf(challengeKind(m), m);
  const steps = [ready.primary.label];
  let ch;
  let shown;
  for (let k = 0; k < 3; k++) {
    shown = await challengeShown(app, want, steps, k ? 4000 : 6000);
    ch = shown.ch;
    if (!shown.moved || k === 2) break;
    steps.push(await press());
  }
  if (steps.length > 1) rec.checks.steps = steps;
  // An extension's rows are pressed on to its link, which the machine then waits on its browser to use.
  if (m.flow === "extension_pair" && shown.up) {
    const unpaired = await pairSteps(app);
    await atRest(app);
    ch = { ...(await app.run(INSPECT)), unpaired };
    if (!unpaired) rec.checks.linksWaited = (rec.checks.linksWaited ?? 0) + 1;
  }
  // Stopped by the sheet's own field checks (made-up values it refuses): said, and nothing reached the hub.
  if (ch.open && ch.widgets.fieldErrors.length && !ch.widgets.wait.length && !ch.widgets.spin && !ch.widgets.code && !ch.widgets.qr && !ch.widgets.asked) {
    rec.checks.validation = ch.widgets.fieldErrors;
    if (snapChallenge) await snap(ctx, rec, "validation", false);
    return ch;
  }
  rec.checks.challenge = summarize(ch);
  if (ch.open) (rec.checks.challengeMs ??= []).push({ ...opening, ms: shown.ms, shown: shown.up });
  checkEcho(rec, ch, "challenge");
  if (snapChallenge) addFaults(rec, ch, "challenge");
  if (!ch.open) {
    // Nothing for a machine to answer (a hosted server with no sign-in): the sheet is done at once. Said, and undone.
    const conns = ctx.rows("integration_connection").filter((c) => c.integration_id === m.id);
    rec.checks.addedAtOnce = conns.length;
    if (conns.length) {
      // Only an add no machine had a say in (a keyless hosted server) is done at once on purpose.
      const blocked = await machineBlocked(app, rec);
      if (blocked.length) find("P1", "phantom-row", `pressing "${ready.primary.label}" closed the sheet and left ${conns.length} connection(s) though its machine calls were held, refused or unanswered (${blocked.slice(0, 6).join(", ")})`, "challenge");
      else rec.ux.push({ code: "added-without-probe", what: `"${ready.primary.label}" adds it at once and closes; nothing checks the server answers before it reads Added` });
      for (const p of ctx.rows("integration_profile").filter((p) => p.integration_id === m.id)) execHub(ctx, "integration.profile_remove", { profile: p.id });
      for (const c of conns) execHub(ctx, "integration.disconnect", { connection: c.id });
      await sleep(800);
    } else find("P1", "sheet-closed-on-press", `pressing "${ready.primary.label}" closed the sheet with the machine's answer still held, and nothing was made`, "challenge");
    return null;
  }
  else {
    const missing = want.check(ch);
    if (missing) {
      const late = { ...opening, challengeMs: shown.ms };
      find(want.sev, "challenge-missing", `${missing} (${openingAt(late)})`, "challenge", { ...late, seen: summarize(ch) });
      await snap(ctx, rec, `challenge-missing-${openingFile(opening)}`, true);
    }
    if (!ch.widgets.wait.length && !ch.widgets.spin && !ch.widgets.code && !ch.widgets.qr && !ch.widgets.asked && !ch.widgets.fault.length) find("P2", "no-progress", `after "${ready.primary.label}" nothing shows it is waiting, and nothing says what to do`, "challenge");
    if (ch.widgets.fault.length) find("P2", "fault-while-waiting", `says a fault while the machine's answer is only held: ${ch.widgets.fault.join(" ")}`, "challenge");
  }
  // Invariant 3: nothing says Connected while the probe is held, on the sheet, the page behind it, or the hub.
  if (ch.widgets?.done) find("P1", "phantom-connected-sheet", "the sheet says it is connected before the probe answered", "challenge");
  if (claims(ch.pageWords) > (rec.claims ?? 0)) find("P1", "phantom-connected-page", `the page behind the sheet says Connected or Signed in before the probe answered: "${(ch.pageWords.match(/[^\n]*\b(Connected|Signed in)\b[^\n]*/) ?? [""])[0].slice(0, 120)}"`, "challenge");
  const conns = ctx.rows("integration_connection").filter((c) => c.integration_id === m.id);
  const profs = ctx.rows("integration_profile").filter((p) => p.integration_id === m.id);
  rec.checks.during = { connections: conns.length, profiles: profs.map((p) => p.auth_state ?? "?") };
  if (profs.some((p) => (p.auth_state ?? "ok") === "ok")) find("P1", "phantom-ok-profile", `the hub holds its new profile as ok (signed in) before any probe passed (${profs.map((p) => p.auth_state ?? "ok(default)").join(", ")})`, "challenge");
  if (snapChallenge) await snap(ctx, rec, "challenge", false);
  return ch;
}

/**
 * What is wrong with an extension's sheet read where it cannot pair, a screen that is not at its machine (Ruling 44): ""
 * where it says to open Pill there and offers no step of the pairing.
 */
export function pairsAway(s) {
  if (s.widgets.pair || s.primary) return `its sheet offers to pair from here${s.primary ? ` ("${s.primary.label}")` : ""}`;
  return s.widgets.notes.some((n) => /^Open Pill on .+ to connect its .+\.$/.test(n)) ? "" : "its sheet does not say where to pair it";
}

/** In the page: presses the button of an extension's pairing rows that `re` names, once it can be; whether it did. */
const pressPairRow = (app, re, ms = DRAWN_MS) => inTime(app, `(() => { const b = [...document.querySelectorAll('.u-sheet .um-int-pairrows button')].find((b) => ${re}.test(b.textContent.trim()) && !b.disabled && b.getAttribute('aria-disabled') !== 'true'); if (!b) return false; b.click(); return true; })()`, ms);

/**
 * An extension's pairing as a person does it, up to where its browser must answer: its store page opened, its link
 * copied, and the wait for that link up, with its clock. "" once it is, else what never came.
 */
export async function pairSteps(app, ms = DRAWN_MS) {
  if (!(await pressPairRow(app, /^Open /, ms))) return "its extension's store page is never offered";
  if (!(await pressPairRow(app, /^Copy link$/, ms))) return 'no "Copy link" once its store page was opened';
  return (await inTime(app, `!!document.querySelector('.u-sheet .um-int-wait .um-int-clock')`, ms)) ? "" : "its link copied, no wait for the browser shows";
}

/** Which of a record's openings, in words: "opening 3 of 5, closed by esc"; an error pass's own, "refusal check (json)". */
const openingWords = (o) => (o.refusal ? `refusal check (${o.refusal})` : `opening ${o.attempt} of ${o.of}${o.method ? `, closed by ${o.method}` : ""}`);

/** The same for a picture's file name: "3-esc", "refusal-json". */
const openingFile = (o) => (o.refusal ? `refusal-${o.refusal}` : `${o.attempt}-${o.method || "open"}`);

const triedAgain = (n) => `"Try again" pressed ${n}x`;

/**
 * Which opening a finding is of, in words, with how long after its press and how often it was tried again where it says;
 * "" for one that is of no single opening.
 */
export function openingAt(f) {
  if (!f.attempt) return "";
  const ms = f.challengeMs ?? f.optionsMs;
  return [openingWords(f), ...(ms === undefined ? [] : [`${ms}ms after the press`]), ...(f.retries === undefined ? [] : [triedAgain(f.retries)])].join(", ");
}

/** The nearest-rank percentile of numbers sorted low to high; 0 of none. */
const rank = (sorted, p) => sorted[Math.max(0, Math.ceil((p / 100) * sorted.length) - 1)] ?? 0;

/** How long the challenges took to show across the records' openings (`checks.challengeMs`), and how many never did. */
export function challengeTimes(records) {
  const all = records.flatMap((r) => r.checks?.challengeMs ?? []);
  const ms = all.filter((o) => o.shown).map((o) => o.ms).sort((a, b) => a - b);
  return { openings: all.length, shown: ms.length, p50: rank(ms, 50), p95: rank(ms, 95), max: ms.at(-1) ?? 0 };
}

/**
 * The longest a challenge is waited for: a crowded machine draws one late (17.5 s, six workers at a load of 41), and one
 * never drawn is a P1. One on time is never waited on.
 */
export const CHALLENGE_MS = 45_000;

/**
 * The sheet once the primary was pressed: `{ ch, moved, up, ms }`, `moved` when it only readied a next step (a new
 * primary, not in `steps`; never one under a code asked for, which is the challenge itself), `up` whether `want.ready`
 * came, `ms` how long that took or was waited for. Looked at after `first` ms or once `want.ready`; then, only while nothing on the sheet says why there is
 * no challenge (it closed, moved on, refused a field or says a fault), waited for up to CHALLENGE_MS in all.
 */
export async function challengeShown(app, want, steps, first, { most = CHALLENGE_MS, pause = 600 } = {}) {
  const start = Date.now();
  const end = start + most;
  for (let ms = first; ; ms = Math.min(first, end - Date.now())) {
    const up = await app.until(want.ready, ms).then(
      () => true,
      () => false,
    );
    const took = Date.now() - start;
    await sleep(pause);
    await atRest(app);
    const ch = await app.run(INSPECT);
    const w = ch.widgets ?? {};
    const moved = !!(ch.open && ch.primary && !ch.primary.disabled && !steps.includes(ch.primary.label) && !w.wait?.length && !w.code && !w.approve && !w.qr && !w.asked);
    if (up || moved || !ch.open || w.fieldErrors?.length || w.fault?.length || Date.now() >= end) return { ch, moved, up, ms: took };
  }
}

/** How many frames in a row the sheet must be drawn in one place, with nothing of its own moving, to be at rest. */
export const REST_FRAMES = 6;

/**
 * In the page: whether the top sheet comes to rest within `ms`. Counted in the frames the browser draws, not in time: on
 * a crowded machine a slide that has not begun reads the same twice 50 ms apart, still below the screen. An animation
 * that never ends (a spinner's) is no movement of the sheet.
 */
export const AT_REST = (ms) => `new Promise((done) => {
  const s = [...document.querySelectorAll('.u-sheet')].at(-1);
  if (!s) return done(false);
  const end = performance.now() + ${ms};
  let was = "", still = 0;
  const moving = () => { for (let e = s; e; e = e.parentElement) for (const a of e.getAnimations?.() ?? []) if ((a.pending || a.playState === "running") && a.effect?.getComputedTiming?.().endTime !== Infinity) return true; return false; };
  const look = () => {
    if (!s.isConnected) return done(false);
    const r = s.getBoundingClientRect();
    const at = [r.left, r.top, r.width, r.height].map(Math.round).join();
    still = at === was && !moving() ? still + 1 : 0;
    was = at;
    if (still >= ${REST_FRAMES}) done(true);
    else if (performance.now() > end) done(false);
    else requestAnimationFrame(look);
  };
  requestAnimationFrame(look);
  // No frame drawn at all: never a hang.
  setTimeout(() => done(false), ${ms} + 500);
})`;

const atRest = (app, ms = 10_000) => app.run(AT_REST(ms)).catch(() => false);

/** What a manifest's first way in is answered with, and must show: its flow, a page alone apart from a code. */
const challengeKind = (m) => (m.link ? "device_link" : m.flow);

/** What the kind's challenge must show while the machine's answer is held. */
function challengeOf(flow, m) {
  const has = (re) => `(${text(".u-sheet")}).match(${re})`;
  switch (flow) {
    case "device_code":
      return { ready: `!!document.querySelector('.u-sheet .um-int-code-v')`, sev: "P1", check: (c) => (!/E2E7-C0DE/.test(c.widgets.code) ? "the device code never shows" : !c.words.includes("example.com") ? "the code shows without the page to enter it on" : "") };
    case "device_link":
      return { ready: `!!document.querySelector('.u-sheet .um-int-approve')`, sev: "P1", check: (c) => (!c.words.includes("example.com") ? "the sign-in link never shows" : c.widgets.code ? "a link alone is drawn as a code" : !c.buttons.some((b) => /^Copy link$/.test(b.label)) ? 'no "Copy link"' : /Expires in/.test(c.words) ? "a clock is shown though the sign-in said no time" : m?.pastes && !/shows a code, paste it here/.test(c.words) ? "no field for the code its page may show" : "") };
    case "qr_code":
      // A QR; or, where Telegram signs in by phone (a phone's own default), the code asked for.
      return { ready: `!!document.querySelector('.u-sheet .um-int-qr svg, .u-sheet .um-int-qr img, .u-sheet .um-int-qr canvas, .u-sheet input[autocomplete="one-time-code"]')`, sev: "P1", check: (c) => (!c.widgets.qr && !/Sent by SMS/.test(c.words) ? "the QR never shows, nor a code asked for" : "") };
    case "remote_mcp_oauth":
      return { ready: `!!${has("/Waiting for sign-in/")}`, sev: "P1", check: (c) => (!/Waiting for sign-in/.test(c.words) ? "no wait for the vendor's page" : !c.buttons.some((b) => /Stop waiting/.test(b.label)) ? 'no "Stop waiting"' : "") };
    case "oauth_pkce":
      return { ready: `!!${has("/Waiting|approve|E2E7-C0DE/")}`, sev: "P2", check: (c) => (!/Waiting|approve|E2E7-C0DE/.test(c.words) ? "no wait for the browser's approval" : "") };
    case "extension_pair":
      // Its rows, once the tool is on the machine (its store page can be opened); `unpaired` is what `pairSteps` missed.
      return { ready: `!!document.querySelector('.u-sheet .um-int-pairrows button:not(:disabled)')`, sev: "P1", check: (c) => (!c.widgets.pair ? "its pairing steps never show" : (c.unpaired ?? "its extension's store page is never offered") || (!c.primary ? 'no "Connect" under its pairing steps' : !c.primary.disabled ? `"${c.primary.label}" can be pressed before its browser has answered` : "")) };
    default:
      return { ready: `!!document.querySelector('${GOING}')`, sev: "P2", check: () => "" };
  }
}

/** What is wrong with the page a closed sheet leaves (as `INSPECT` read it), by what it `owes` (`owedOn`); "" for nothing. */
export const offerLost = (after, owes) => (after.connectBtn || (owes !== "connect" && after.stuck) ? "" : `after the close its page offers no Connect${after.stuck ? `: "${after.stuck}"` : ""}`);

/** Closes the open sheet the asked way; then the hub must hold nothing it made, and the page offer Connect again. */
async function closeAndCheck(ctx, rec, m, method) {
  const { app } = ctx;
  const find = (sev, code, what) => rec.findings.push({ sev, code, what, state: `close:${method}` });
  let used = method;
  // A sheet already done (nothing for a machine to answer: its "Done" is up) made what it made on purpose.
  const done = await app.run(`[...document.querySelectorAll('.u-sheet .u-sheet-f button')].some((b) => /^Done$/.test(b.textContent.trim()))`).catch(() => false);
  if (method === "stop") {
    const ok = await app.run(`(() => { const b = [...document.querySelectorAll('.u-sheet button')].find((b) => b.getClientRects().length && /^Stop waiting$/.test(b.textContent.trim())); if (!b) return false; b.click(); return true; })()`);
    if (ok) {
      // "Stop waiting" stops the wait and leaves the sheet open: then it is closed by its Cancel.
      await sleep(600);
      if (await app.run(SHEET)) await app.run(`(() => { const b = [...document.querySelectorAll('.u-sheet .u-sheet-f button')].find((b) => /^Cancel$/.test(b.textContent.trim())); (b ?? document.querySelector('.u-sheet .u-sheet-x'))?.click(); return true; })()`);
    } else used = "cancel(no stop)";
  }
  if (used.startsWith("cancel")) {
    const ok = await app.run(`(() => { const b = [...document.querySelectorAll('.u-sheet .u-sheet-f button')].find((b) => b.getClientRects().length && /^Cancel$/.test(b.textContent.trim())); if (!b) return false; b.click(); return true; })()`);
    if (!ok) {
      used = "x(no cancel)";
      await app.run(`(document.querySelector('.u-sheet .u-sheet-x')?.click(), true)`);
    }
  } else if (method === "x") await app.run(`(document.querySelector('.u-sheet .u-sheet-x')?.click(), true)`);
  else if (method === "esc") {
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27, nativeVirtualKeyCode: 27 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27, nativeVirtualKeyCode: 27 });
  } else if (method === "backdrop") {
    // A point on the scrim the sheet does not cover; a sheet that fills the screen has none.
    const at = await app.run(`(() => { const s = [...document.querySelectorAll('.u-sheet')].at(-1).getBoundingClientRect(); const pts = [[8, 8], [innerWidth - 8, 8], [8, innerHeight / 2], [innerWidth - 8, innerHeight / 2], [innerWidth / 2, 8]]; for (const [x, y] of pts) { if (x >= s.left && x <= s.right && y >= s.top && y <= s.bottom) continue; const h = document.elementFromPoint(x, y); if (h && h.closest('.u-scrim')) return { x, y }; } return null; })()`);
    if (at) {
      for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: 1 });
    } else {
      used = "x(no backdrop)";
      await app.run(`(document.querySelector('.u-sheet .u-sheet-x')?.click(), true)`);
    }
  }
  const gone = await app.until(`!(${SHEET})`, 5000).then(
    () => true,
    () => false,
  );
  // A close that asks first is answered yes; the sheet must then be gone.
  let asked = "";
  if (!gone) {
    asked = String(await app.run(text(".u-confirm")).catch(() => ""));
    if (asked) {
      await app.run(`(() => { const b = [...document.querySelectorAll('.u-confirm button')].filter((b) => !/^(Cancel|Keep|Back|No)/.test(b.textContent.trim())).at(-1); b?.click(); return true; })()`);
      await app.until(`!(${SHEET})`, 4000).catch(() => {});
    }
  }
  const closed = !(await app.run(SHEET));
  if (!closed) {
    find(used === method ? "P1" : "P2", "close-failed", `${used} did not close the sheet${asked ? ` (it asked: "${asked.slice(0, 80)}")` : ""}`);
    await snap(ctx, rec, `close-${method}-stuck`, true);
    await closeAnySheet(app);
  }
  // The page is timed from here, the sheet gone: what its rows take to go is a wait the member sees too.
  const owes = owedOn(m, rec.phase);
  let offer = offerFrom(app, owes);
  // Invariant 2: what the sheet made is taken back (its calls may still be in flight: up to 8 s).
  // One shown under another's entry shares its sheet: a row of either is that sheet's.
  const ours = (r) => r.integration_id === m.id || r.integration_id === m.under?.id;
  let conns = [];
  let profs = [];
  for (let i = 0; i < 32; i++) {
    conns = ctx.rows("integration_connection").filter(ours);
    profs = ctx.rows("integration_profile").filter(ours);
    if (!conns.length && !profs.length) break;
    await offer.look();
    await sleep(250);
  }
  // A sheet that is done made what it made on purpose only when no machine call was held, refused or unanswered since
  // it opened.
  const blocked = (conns.length || profs.length) && done ? await machineBlocked(app, rec) : [];
  if ((conns.length || profs.length) && done && !blocked.length) {
    if (!rec.ux.some((u) => u.code === "added-without-probe")) rec.ux.push({ code: "added-without-probe", what: "it is added at once (its sheet is done before any check), and nothing checks the server answers before it reads Added" });
    for (const p of profs) execHub(ctx, "integration.profile_remove", { profile: p.id });
    for (const c of conns) execHub(ctx, "integration.disconnect", { connection: c.id });
    await sleep(800);
  } else if (conns.length || profs.length) {
    find("P1", "phantom-row", `after ${used}, the hub still holds ${conns.length} connection(s) and ${profs.length} profile(s) for it (${profs.map((p) => p.auth_state ?? "ok").join(", ") || "-"})${blocked.length ? `; its sheet read Done though its machine calls were held, refused or unanswered (${blocked.slice(0, 6).join(", ")})` : ""}`);
    await snap(ctx, rec, `phantom-${method}`, true);
    // Cleaned so the next check starts from nothing.
    for (const p of profs) execHub(ctx, "integration.profile_remove", { profile: p.id });
    for (const c of conns) execHub(ctx, "integration.disconnect", { connection: c.id });
  }
  // Rows taken back by hand: the page could not offer Connect before that, so it is timed from here instead, and the
  // rows' wait and the clean-up are not counted as its redraw.
  if (conns.length || profs.length) offer = offerFrom(app, owes);
  // The page offers Connect again, and says nothing is connected (it redraws a moment after the rows go).
  const drawn = await offer.drawn();
  if (owes === "connect") offerTimed(rec, drawn, `after ${used}`);
  await sleep(200);
  const after = await app.run(INSPECT);
  const lost = offerLost(after, owes);
  if (lost) find("P2", "page-after-close", lost);
  if (claims(after.pageWords) > (rec.claims ?? 0)) find("P1", "phantom-connected-after", "after the close its page still says Connected or Signed in");
  return { method, used, closed, asked: asked.slice(0, 80), left: { connections: conns.length, profiles: profs.length } };
}

/** One manifest's passes, for a test to run each on a page of its own. */
export { closeAndCheck, errorPass, sweepOne };

function execHub(ctx, name, args) {
  try {
    execFileSync(join(PILL, "target/release/pill-hub"), ["cmd", name, J(args), "--data", ctx.hub], { stdio: "ignore" });
  } catch {}
}

/** What an error pass is called: its raw reason's tag, or "real". */
const refusalTag = (raw) => (raw === "real" ? "real" : raw.tag);

/** Whether the record's sign-in options were given up on (`options-not-loaded`). */
export const optionsNeverCame = (rec) => rec.findings.some((f) => f.code === "options-not-loaded");

/**
 * Runs each of `passes` with `run`, until the record's sign-in options are given up on: they were tried for as long as
 * they get, and a refusal check would only wait on them again. What is left is named (`refusalsSkipped`, and a note).
 */
export async function refusalChecks(rec, passes, run) {
  for (const [i, raw] of passes.entries()) {
    if (optionsNeverCame(rec)) {
      const skipped = passes.slice(i).map(refusalTag);
      rec.checks.refusalsSkipped = skipped;
      rec.ux.push({ code: "refusals-skipped", what: `refusal checks not run (${skipped.join(", ")}): its sign-in options never loaded` });
      return;
    }
    await run(raw);
  }
}

/**
 * One error pass: every machine call refused with `raw.reason` (or, `real`, the real node's own refusal). `raw.at` "pair":
 * the tool goes on the machine, and an extension's own steps are what is refused.
 */
async function errorPass(ctx, rec, m, raw) {
  const { app } = ctx;
  const real = raw === "real";
  const tagged = refusalTag(raw);
  const find = (sev, code, what) => rec.findings.push({ sev, code, what, state: `error:${tagged}` });
  await goDetail(ctx, rec, m, owedOn(m, rec.phase));
  await setStub(app, real ? { mode: "real", kind: challengeKind(m) } : { mode: "fail", reason: raw.reason, failAt: raw.at ?? "", kind: challengeKind(m) });
  if (real) {
    // Marked before the sheet opens (a stub pass is marked before its Connect press): a call it makes as it opens is the
    // pass's own. Its machine: the real node, chosen as the sheet is opened.
    await markSent(app, rec);
    await app.run(`(__pill.integrations.openSetup(${J({ integration: m.id, node: ctx.nodeId })}), true)`);
  }
  const ready = await pressThrough(ctx, rec, m, { snapIdle: false, snapChallenge: false, fail: true, opened: real, opening: { attempt: 1, of: 1, method: "", refusal: tagged } });
  if (!ready) return;
  if (raw.at === "pair" && ready.primary) {
    if (!(await pressPairRow(app, /^Open /))) find("P1", "pairing-not-tried", "its extension's store page is never offered, so its refusal was not tried");
    else await inTime(app, `!!document.querySelector('.u-sheet .u-note.fault')`, DRAWN_MS);
  }
  // The refusal: said as a fault, or the stage back with its words. Never a spinner without end.
  const ms = real ? 120_000 : DRAWN_MS;
  await refusalSettled(app, ms);
  await sleep(500);
  await atRest(app);
  const f = await app.run(INSPECT);
  const said = [...(f.widgets?.fault ?? []), f.words ?? ""].join("\n");
  checkEcho(rec, f, `error:${tagged}`);
  // Never pressed: held by the sheet's own field checks, or by a step it explains (the desktop app, another screen).
  const heldBy = f.open && !f.widgets?.fault?.length ? (f.widgets?.fieldErrors?.length ? "the sheet's own field checks" : !f.primary && f.widgets?.notes?.length ? f.widgets.notes.join(" ").slice(0, 160) : "") : "";
  if (heldBy) {
    rec.errors.push({ tag: tagged, blocked: heldBy, fieldErrors: f.widgets.fieldErrors ?? [] });
    await closeAndCheck(ctx, rec, m, "cancel");
    return;
  }
  const entry = { tag: tagged, ...(raw.at ? { at: raw.at } : {}), fault: (f.widgets?.fault ?? []).join(" ").slice(0, 300), spinning: !!(f.widgets?.wait?.length || f.widgets?.spin), primary: f.primary?.label ?? "", primaryDisabled: !!f.primary?.disabled };
  rec.errors.push(entry);
  const madeConns = ctx.rows("integration_connection").filter((c) => c.integration_id === m.id);
  if (!f.open && madeConns.length) {
    // The add finished at once. No machine call held, refused or unanswered (stubbed, or real and answered ok): said.
    // Otherwise a phantom.
    const blocked = await machineBlocked(app, rec);
    if (blocked.length) {
      find("P1", "phantom-row", `refused (${tagged}), the sheet closed and the hub still holds ${madeConns.length} connection(s) for it though its machine calls were held, refused or unanswered (${blocked.slice(0, 6).join(", ")})`);
      await snap(ctx, rec, `phantom-error-${tagged}`, true);
    } else rec.errors.push({ tag: tagged, blocked: "added at once: no machine call held, refused or unanswered" });
    // Undone as closeAndCheck undoes it: profiles, then connections.
    for (const p of ctx.rows("integration_profile").filter((p) => p.integration_id === m.id)) execHub(ctx, "integration.profile_remove", { profile: p.id });
    for (const c of madeConns) execHub(ctx, "integration.disconnect", { connection: c.id });
    await sleep(800);
    return;
  }
  if (!f.open) find("P2", "error-closed", "the refusal closed the sheet without a word");
  else {
    if (entry.spinning && !entry.fault) find("P1", "dead-end-spinner", `refused (${tagged}), the sheet still spins after ${ms / 1000}s with nothing said`);
    if (!entry.spinning && !entry.fault && !/could not|couldn't|did not|didn't|failed|refused|try again|not found|away|wrong|isn't|is not/i.test(f.words)) find("P2", "error-silent", `refused (${tagged}), the sheet says nothing about it`);
    if (!real && raw.leak.test(said)) find("P2", "raw-error", `the ${tagged} refusal reaches the member raw: "${(said.match(new RegExp(`[^\\n]*(${raw.leak.source})[^\\n]*`, raw.leak.flags)) ?? [""])[0].slice(0, 160)}"`);
    if (real && /\{"[a-z_]+"\s*:|panicked at|\b(nod|prf)_[0-9A-Z]{20,}/.test(said)) find("P2", "raw-error", `the real node's refusal reaches the member raw: "${entry.fault.slice(0, 160)}"`);
    const way = (f.primary && !f.primary.disabled) || f.buttons.some((b) => !b.disabled && /^(Try again|Retry|Back|Check again|Install & check|Start over|Sign in|Connect|Test and connect|Continue|Add\b|Show a|Open\b)/.test(b.label));
    if (!way) find("P2", "error-no-retry", `refused (${tagged}), the sheet offers no way to try again (buttons: ${f.buttons.map((b) => b.label + (b.disabled ? "(off)" : "")).join(", ")})`);
  }
  addFaults(rec, f, `error:${tagged}`);
  if (rec.rep || rec.findings.some((x) => x.state === `error:${tagged}`)) await snap(ctx, rec, `error-${tagged}`, !rec.rep);
  await closeAndCheck(ctx, rec, m, "cancel");
}

async function fillFields(app, samples = []) {
  const typed = [];
  const plain = [];
  const n = await app.run(`(() => { const s = [...document.querySelectorAll('.u-sheet')].at(-1); return [...s.querySelectorAll('input:not([type=hidden]):not([type=checkbox]):not([type=radio]):not([readonly]), textarea:not([readonly])')].filter((f) => f.getClientRects().length && !f.disabled && !f.value).length; })()`);
  for (let i = 0; i < n; i++) {
    const t = await app.run(`(() => { const s = [...document.querySelectorAll('.u-sheet')].at(-1); const f = [...s.querySelectorAll('input:not([type=hidden]):not([type=checkbox]):not([type=radio]):not([readonly]), textarea:not([readonly])')].filter((f) => f.getClientRects().length && !f.disabled && !f.value)[0]; if (!f) return null; f.scrollIntoView({ block: 'center' }); f.focus(); const hint = ((f.closest('label, .u-field, .um-int-f')?.innerText || '') + ' ' + (f.placeholder || '') + ' ' + (f.name || '') + ' ' + (f.id || '')).toLowerCase(); return { type: f.type || '', hint }; })()`);
    if (!t) break;
    const fit = samples.filter((x) => (x.label && t.hint.includes(x.label)) || (x.name && t.hint.includes(x.name))).sort((a, b) => b.label.length - a.label.length)[0];
    const secret = !!fit?.secret || t.type === "password";
    // A secret field gets a value of its own: one shared with a plain field (a URL, a user name) is shown on purpose.
    const v = secret && !fit ? syntheticSecret(i) : fit ? fit.value : /account id|account number/.test(t.hint) ? "123456789012" : /start url|portal|sso/.test(t.hint) ? "https://e2e-test.awsapps.com/start" : /permission set|role/.test(t.hint) ? "ReadOnlyAccess" : t.type === "email" || /e-?mail/.test(t.hint) ? "e2e@example.invalid" : t.type === "url" || /url|address|server|host|endpoint|domain|site/.test(t.hint) ? "https://e2e.example.invalid" : /phone|number/.test(t.hint) ? "+15550100" : /region/.test(t.hint) ? "us-east-1" : /port/.test(t.hint) ? "443" : "e2e-test-value-0123456789";
    await app.send("Input.insertText", { text: v });
    (secret ? typed : plain).push(v);
    await sleep(60);
  }
  // A select with nothing chosen: its first real option.
  await app.run(`(() => { const s = [...document.querySelectorAll('.u-sheet')].at(-1); for (const sel of s.querySelectorAll('select')) { if (!sel.value && sel.options.length > 1) { sel.value = sel.options[1].value; sel.dispatchEvent(new Event('change', { bubbles: true })); } } return true; })()`);
  await sleep(200);
  return secretsTyped(typed, plain);
}

/** A made-up secret for the `n`th field of a sheet, never the same twice in a run. */
export const syntheticSecret = (n) => `e2e-secret-${n}-${Math.random().toString(36).slice(2, 10)}`;

/** The secrets typed into a sheet, less any value also typed into a plain field (it is shown there on purpose). */
export function secretsTyped(secrets, plain) {
  const shown = new Set(plain);
  return secrets.filter((v) => !shown.has(v));
}

/** Where `__um.sent` stood when a record's latest press-through began. */
const SENT_AT = new WeakMap();

/**
 * Marks where the record's press-through begins: `{ gen, n }`, the STUB's install and the length of its `__um.sent`.
 * A mark that cannot be read (or a page with no `__um` yet) is `{ gen: "", n: 0 }`: read from 0, which over-reports.
 */
export async function markSent(app, rec) {
  const at = await app.run(`(globalThis.__um ? { gen: String(globalThis.__um.gen ?? ""), n: (globalThis.__um.sent ?? []).length } : null)`).catch(() => null);
  SENT_AT.set(rec, at && typeof at === "object" ? { gen: String(at.gen ?? ""), n: Math.max(0, Number(at.n) || 0) } : { gen: "", n: 0 });
}

/**
 * The machine calls held, refused or unanswered in `read` (`{ gen, sent }`, the page's `__um`) since `mark` (`{ gen, n }`),
 * each named as `name:step(held|refused|unanswered)`. A real-mode machine call is refused until its own answer comes back
 * ok (a cancel aside): one refused or never answered counts, one the real node answered ok does not.
 * An add that finishes at once is excused only when this is empty: a keyless hosted server makes no machine call.
 * Fails closed: no `__um` or a list that is not one is `__um.sent unreadable`; another install (`gen`: the page
 * reloaded and the STUB began a new list, however long it has grown since) or a mark past its end is
 * `__um.sent was reset`.
 */
export function blockedSince(read, mark = { gen: "", n: 0 }) {
  if (!read || typeof read !== "object" || !Array.isArray(read.sent)) return ["__um.sent unreadable"];
  const at = Math.max(0, Number(mark?.n) || 0);
  if ((mark?.gen && String(read.gen ?? "") !== mark.gen) || at > read.sent.length) return ["__um.sent was reset"];
  const why = (s) => (s.held ? "held" : s.refused === UNANSWERED ? "unanswered" : s.refused ? "refused" : "");
  return read.sent.slice(at).filter((s) => s && why(s)).map((s) => `${String(s.name ?? "").replace("integration.", "")}${s.step ? `:${s.step}` : ""}(${why(s)})`);
}

/** The machine calls held, refused or unanswered since the record's latest mark; unreadable counts as blocked. */
export async function machineBlocked(app, rec) {
  const read = await app.run(`(globalThis.__um ? { gen: String(globalThis.__um.gen ?? ""), sent: (globalThis.__um.sent ?? []).map((s) => ({ name: s.name, step: s.step, held: !!s.held, refused: s.refused ?? "" })) } : null)`).catch(() => null);
  return blockedSince(read, SENT_AT.get(rec));
}

/** The made-up secrets typed into a record's sheets: kept beside it, never in the report. */
const TYPED = new WeakMap();

/**
 * A secret typed into the sheet must never come back as words (a field's own value is not its innerText): on the
 * sheet, a fault, or the page behind it. P1 `secret-echo`.
 */
export function secretEcho(secrets, said) {
  const vals = [...new Set(secrets ?? [])].filter((v) => String(v).length >= 10 && !/^\d+$/.test(v));
  const text = (Array.isArray(said) ? said : [said]).filter(Boolean).join("\n");
  return vals.filter((v) => text.includes(v));
}

function checkEcho(rec, f, state) {
  const hit = secretEcho(TYPED.get(rec), [f?.words, f?.pageWords, ...(f?.widgets?.fault ?? [])]);
  if (hit.length && !rec.findings.some((x) => x.code === "secret-echo" && x.state === state)) rec.findings.push({ sev: "P1", code: "secret-echo", what: `a secret typed into the sheet comes back as words (${hit.length} value${hit.length > 1 ? "s" : ""}, length ${hit.map((v) => v.length).join("/")})`, state });
}

function summarize(s) {
  if (!s?.open) return { open: false };
  return { title: s.title, primary: s.primary, fields: s.fields.length, ways: s.ways.length, code: s.widgets.code, qr: s.widgets.qr, asked: s.widgets.asked, wait: s.widgets.wait.slice(0, 2), fault: s.widgets.fault.slice(0, 2), runsOn: s.widgets.runsOn.slice(0, 120), proseWords: s.proseWords, rect: s.rect };
}

/** A read sheet's layout faults and notes on the record, each once: an overflow, once for each element first to stick out (`namedBy`). */
export function addFaults(rec, s, state) {
  for (const f of s.faults ?? []) if (!rec.findings.some((x) => x.code === f.code && x.first === f.first)) rec.findings.push({ ...f, state });
  for (const u of s.ux ?? []) if (!rec.ux.some((x) => x.code === u.code)) rec.ux.push({ ...u, state });
}

/** A picture of the screen now, where asked: representatives always, every manifest with `--shots-all`, faults always. */
async function snap(ctx, rec, state, fault) {
  if (!ctx.shotsDir) return;
  if (!fault && !rec.rep && !ctx.opts.shotsAll) return;
  const file = join(ctx.shotsDir, `${rec.phase}-${rec.id}-${state}.${fault || rec.rep ? "png" : "jpg"}`);
  try {
    const g = await ctx.app.send("Page.captureScreenshot", fault || rec.rep ? { format: "png" } : { format: "jpeg", quality: 55 });
    writeFileSync(file, Buffer.from(g.data, "base64"));
    rec.shots.push(file);
  } catch {}
}

// ------------------------------------------------------------------ the report

const SEV = ["P1", "P2"];

/**
 * The layout faults whose reason is a measurement (px, a count, the first element that sticks out), another in nearly
 * every cell. The report says each once a manifest and state, as its first cell measured it; the JSON has them all. An
 * overflow is once for each element first to stick out too (`first`, its `namedBy`): the chips and a button are two faults.
 */
export const MEASURED = new Set(["sideways-scroll", "sheet-clipped-x", "foot-offscreen", "sheet-overflow-x", "content-overflow"]);

/** The matrix's markdown: coverage by auth flow and cell, every P1 and P2 with its cells, the UX notes grouped. */
export function markdown(report) {
  const { cells, records, all } = report;
  const lines = [];
  const kinds = [...new Set(all.map((m) => m.kind))].sort();
  lines.push(`# Integration connect-flow UI matrix (Tier 2)`, "");
  lines.push(`- Manifests: ${all.length} · cells: ${cells.map((c) => c.cell).join(", ")} · records: ${records.length}`);
  lines.push(`- P1: ${count(records, "P1")} · P2: ${count(records, "P2")} · UX notes: ${records.reduce((n, r) => n + (r.ux?.length ?? 0), 0)}`);
  const took = challengeTimes(records);
  if (took.openings) lines.push(`- Challenge shown after its press: p50 ${took.p50}ms · p95 ${took.p95}ms · max ${took.max}ms (${took.shown} of ${took.openings} openings)`);
  lines.push("");
  lines.push(`## Coverage (manifests swept clean / swept, a cell; a macOS-only one counts once, clean only if both its phases are)`, "");
  lines.push(`| Auth flow | n | ${cells.map((c) => c.cell).join(" | ")} |`, `|---|---|${cells.map(() => "---").join("|")}|`);
  for (const k of kinds) {
    const ids = all.filter((m) => m.kind === k).map((m) => m.id);
    const row = cells.map((c) => {
      // The sweep's own records: the end-of-sweep ones (a leftover row, a tool a sheet added) are no manifest swept.
      // A macOS-only manifest is swept in both phases (its "needs a Mac" page, then its sheet): one manifest.
      const rs = records.filter((r) => r.cell === c.cell && r.phase !== "end" && ids.includes(r.id));
      const swept = new Set(rs.map((r) => r.id));
      const dirty = new Set(rs.filter((r) => r.findings.some((f) => SEV.includes(f.sev))).map((r) => r.id));
      return `${swept.size - dirty.size}/${swept.size}`;
    });
    lines.push(`| ${k} | ${ids.length} | ${row.join(" | ")} |`);
  }
  lines.push("", `## Findings`, "");
  const grouped = new Map();
  for (const r of records)
    for (const f of r.findings) {
      // Each opening that failed is said beside its own cell, never the first one's for them all; and each reason on a
      // line of its own, with the cells it is the reason in.
      const at = openingAt(f);
      const what = at ? f.what.replace(` (${at})`, "") : f.what;
      const key = J([f.sev, r.id, f.code, f.state ?? "", MEASURED.has(f.code) ? (f.first ?? "") : what]);
      const g = grouped.get(key) ?? { sev: f.sev, id: r.id, kind: r.kind, code: f.code, what, whats: new Set(), state: f.state ?? "", cells: new Map(), shots: new Set() };
      g.whats.add(what);
      const cell = `${r.cell}${r.phase === "macos" ? "(mac)" : ""}`;
      g.cells.set(cell, [...(g.cells.get(cell) ?? []), ...(at ? [at] : [])]);
      for (const s of r.shots ?? []) if (s.includes(f.state?.replace(/:.*/, "") ?? "~")) g.shots.add(s);
      grouped.set(key, g);
    }
  for (const sev of ["P1", "P2"]) {
    const gs = [...grouped.values()].filter((g) => g.sev === sev).sort((a, b) => a.code.localeCompare(b.code) || a.id.localeCompare(b.id));
    lines.push(`### ${sev} (${new Set(gs.map((g) => J([g.id, g.code]))).size})`, "");
    if (!gs.length) lines.push("None.", "");
    const byCode = new Map();
    for (const g of gs) byCode.set(g.code, [...(byCode.get(g.code) ?? []), g]);
    for (const [code, xs] of byCode) {
      const ids = [...new Set(xs.map((g) => g.id))];
      const listed = new Set(ids.slice(0, 40));
      lines.push(`- **${code}** (${ids.length} manifest${ids.length > 1 ? "s" : ""})`);
      for (const g of xs.filter((g) => listed.has(g.id))) lines.push(`  - \`${g.id}\` (${g.kind}) ${g.state ? `[${g.state}] ` : ""}${g.what}${g.whats.size > 1 ? ` (${[...g.cells.keys()][0]}; measured ${g.whats.size} ways, all in the JSON)` : ""} — ${[...g.cells].map(([cell, at]) => (at.length ? `${cell} (${at.join("; ")})` : cell)).join(", ")}`);
      if (ids.length > 40) lines.push(`  - … ${ids.length - 40} more in the JSON`);
    }
    lines.push("");
  }
  lines.push(`## UX & nativeness notes`, "");
  const ux = new Map();
  for (const r of records) for (const u of r.ux ?? []) ux.set(u.code, [...(ux.get(u.code) ?? []), `${r.id}@${r.cell}: ${u.what}`]);
  for (const [code, xs] of ux) {
    lines.push(`- **${code}** (${xs.length})`);
    for (const x of xs.slice(0, 12)) lines.push(`  - ${x}`);
    if (xs.length > 12) lines.push(`  - … ${xs.length - 12} more in the JSON`);
  }
  lines.push("", `## Cells`, "");
  for (const c of cells) lines.push(`- ${c.cell}: ${c.records} records in ${Math.round(c.ms / 1000)}s${c.error ? ` — FAILED: ${c.error}` : ""}`, ...c.notes.map((n) => `  - ${n}`));
  return lines.join("\n") + "\n";
}

const count = (records, sev) => records.reduce((n, r) => n + r.findings.filter((f) => f.sev === sev).length, 0);

/** P2 codes `--gate` blocks on all the same: a manifest the matrix could not finish, a raw reason shown to the member. */
export const GATE_P2 = new Set(["harness", "raw-error"]);

/** The findings that stop a release (`--gate`): every P1, and the P2s in GATE_P2. `[{ id, cell, sev, code }]`. */
export function gateBlocking(records) {
  return records.flatMap((r) => r.findings.filter((f) => f.sev === "P1" || GATE_P2.has(f.code)).map((f) => ({ id: r.id, cell: r.cell, sev: f.sev, code: f.code })));
}

// ------------------------------------------------------------------ the plan and its parts

/** Every cell of a full run, as a record names it. */
export const CELLS = Object.keys(VIEWPORTS).flatMap((v) => Object.keys(THEMES).map((t) => `${v}-${t}`));

/** The most workers a cell's manifests are split over unless asked: past it, starting hubs costs what it saves. */
const MAX_SHARDS = 4;
/** The fewest manifests worth a hub, two nodes and a browser of their own. */
const MIN_PER_SHARD = 12;

/**
 * How a run of `manifests` built-ins over every cell is split where nobody says: `{ workers, shards }`. A worker is a
 * browser, a hub and its nodes, given 2 CPUs and 2 GiB, with 4 CPUs and 6 GiB left for Tier 1's installs beside it: 6
 * on 16 CPUs. 12 there finished sooner but at a load of 137, and what a crowded machine draws late reads as a breach.
 */
export function uiPlan({ manifests: n, cpus = availableParallelism(), memory = memoryLimit() }) {
  const shards = Math.max(1, Math.min(MAX_SHARDS, Math.ceil(n / MIN_PER_SHARD)));
  const fits = Math.min(Math.floor((cpus - 4) / 2), Math.floor((memory / 2 ** 30 - 6) / 2));
  return { workers: Math.max(1, Math.min(CELLS.length * shards, fits)), shards };
}

/** The memory this process may use: the machine's, or its cgroup's limit where that is lower. */
function memoryLimit() {
  const held = process.constrainedMemory?.() ?? 0;
  return held > 0 ? Math.min(held, totalmem()) : totalmem();
}

/** A count flag's value: a whole number from 1, or a bad call (a NaN would plan no work at all). */
function countOf(name, value) {
  if (!/^[1-9]\d{0,3}$/.test(String(value))) throw new Error(`--${name} is a whole number from 1, not ${value}`);
  return Number(value);
}

/** The jobs of a run, in order: each cell's shards. */
export const jobsOf = (cells, shards) => cells.flatMap((c) => Array.from({ length: shards }, (_, i) => ({ ...c, shard: `${i}/${shards}` })));

/** The manifests of shard `i/n`: every nth, so slow kinds spread evenly. */
export function shardOf(picked, shard) {
  const [i, n] = String(shard).split("/").map(Number);
  return picked.filter((_, k) => k % n === i);
}

/**
 * The parts of a run (one a job, in `jobsOf`'s order) as one report's `{ cells, records }`: the same whichever worker
 * ended first. Records go by cell, then the sweep's phases, then `order` (the manifests').
 */
export function mergeParts(parts, order = () => 0) {
  const byCell = new Map();
  for (const p of parts) {
    const c = byCell.get(p.cell) ?? { cell: p.cell, records: 0, ms: 0, notes: [], error: "" };
    c.records += p.records.length;
    c.ms = Math.max(c.ms, p.ms);
    c.notes.push(...p.notes);
    if (p.error) c.error = (c.error ? c.error + "; " : "") + p.error.split("\n")[0];
    byCell.set(p.cell, c);
  }
  const phase = (r) => (SWEPT.includes(r.phase) ? SWEPT.indexOf(r.phase) : SWEPT.length);
  const cmp = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
  return {
    cells: [...byCell.values()].sort((a, b) => cmp(a.cell, b.cell)),
    records: parts.flatMap((p) => p.records).sort((a, b) => cmp(a.cell, b.cell) || phase(a) - phase(b) || order(a.id) - order(b.id) || cmp(a.id, b.id)),
  };
}

/** The phases that sweep manifests; a record of any other (`end`, `rows`) is about the cell. */
const SWEPT = ["linux", "macos"];

/**
 * Whether `records` sweep every manifest of `all` in every one of `cells` exactly once, a macOS-only one in both phases:
 * `{ ok, expected, swept, missing, duplicate, unexpected }`, each list of `id@cell/phase`. Never judged by a count: one
 * lost and one swept twice is the right number of records.
 */
export function coverageOf(records, all, cells) {
  const want = new Set(cells.flatMap((cell) => all.flatMap((m) => (m.linux ? SWEPT.slice(0, 1) : SWEPT).map((phase) => `${m.id}@${cell}/${phase}`))));
  const seen = new Map();
  for (const r of Array.isArray(records) ? records : []) {
    if (!SWEPT.includes(r?.phase)) continue;
    const key = `${r.id}@${r.cell}/${r.phase}`;
    seen.set(key, (seen.get(key) ?? 0) + 1);
  }
  const missing = [...want].filter((k) => !seen.has(k)).sort();
  const duplicate = [...seen].filter(([, n]) => n > 1).map(([k]) => k).sort();
  const unexpected = [...seen.keys()].filter((k) => !want.has(k)).sort();
  return { ok: want.size > 0 && !missing.length && !duplicate.length && !unexpected.length, expected: want.size, swept: [...want].filter((k) => seen.has(k)).length, missing, duplicate, unexpected };
}

// ------------------------------------------------------------------ main

async function main() {
  // The built-ins the hub holds back have no page and no sheet to drive.
  const held = heldBack(TRACK.features);
  const shipped = manifests();
  const all = shipped.filter((m) => !held.has(m.id));
  const only = list("only", "");
  const asked = only.filter((id) => held.has(id));
  if (asked.length) throw new Error(`--only: held back, not offered to connect: ${asked.join(", ")}`);
  const picked = only.length ? all.filter((m) => only.includes(m.id)) : all;
  if (only.length && picked.length !== only.length) throw new Error(`no such manifest: ${only.filter((id) => !all.some((m) => m.id === id)).join(", ")}`);
  // Placed among every manifest shipped, so holding some back never changes which refusals and closes the rest are given.
  const order = new Map(shipped.map((m, i) => [m.id, i]));
  const opts = {
    shots: flag("shots", "") ? resolve(flag("shots")) : "",
    shotsAll: has("shots-all"),
    errors: flag("errors", "all"),
    closes: flag("closes", "rotate"),
    real: new Set(list("real", "")),
    reps: representatives(all),
    index: (id) => order.get(id) ?? 0,
    studioOs: flag("studio-os", "Linux"),
    dist: flag("dist", ""),
    progress: !has("quiet"),
  };
  const viewports = list("viewports", "desktop,ipad,phone");
  const themes = list("themes", "light,dark");
  for (const v of viewports) if (!VIEWPORTS[v]) throw new Error(`no viewport ${v}`);
  for (const t of themes) if (!THEMES[t]) throw new Error(`no theme ${t}`);

  // A worker: one cell (and one shard of the manifests), its part written for the parent.
  if (flag("cell", "")) {
    const [viewport, theme] = flag("cell").split(":");
    const mine = shardOf(picked, flag("shard", "0/1"));
    let part;
    try {
      part = await runCell({ viewport, theme }, mine, opts);
    } catch (e) {
      part = { cell: `${viewport}-${theme}`, records: [], notes: [], ms: 0, error: String(e.stack ?? e).slice(0, 2000) };
    }
    writeFileSync(flag("part"), J(part));
    return;
  }

  const cells = viewports.flatMap((viewport) => themes.map((theme) => ({ viewport, theme })));
  // Never more shards than manifests: an empty one would start a hub and a browser for nothing.
  const shards = Math.min(countOf("shards", flag("shards", "1")), Math.max(1, picked.length));
  const workers = countOf("workers", flag("workers", String(Math.max(1, cells.length))));
  const jobs = jobsOf(cells, shards);
  // Its own folder unless given: never another run's parts.
  const partsDir = resolve(flag("parts", "") || (opts.shots ? join(opts.shots, "ui-matrix-parts") : mkdtempSync(join(tmpdir(), "ui-matrix-parts-"))));
  mkdirSync(partsDir, { recursive: true });
  const self = fileURLToPath(import.meta.url);
  const passOn = argv.filter((a, k) => !["--workers", "--shards", "--viewports", "--themes", "--json", "--markdown", "--gate", "--parts"].includes(a) && !["--workers", "--shards", "--viewports", "--themes", "--json", "--markdown", "--parts"].includes(argv[k - 1]));
  // By job, never by which worker ended first.
  const parts = new Array(jobs.length);
  let next = 0;
  const run = async () => {
    for (;;) {
      const at = next++;
      const j = jobs[at];
      if (!j) return;
      const file = join(partsDir, `${j.viewport}-${j.theme}-${j.shard.replace("/", "of")}.json`);
      const t = Date.now();
      console.error(`cell ${j.viewport}-${j.theme} shard ${j.shard}: started`);
      // A part left from an earlier run is never read as this one's.
      rmSync(file, { force: true });
      const exit = await new Promise((res) => {
        const c = spawn(process.execPath, [self, ...passOn, "--cell", `${j.viewport}:${j.theme}`, "--shard", j.shard, "--part", file], { stdio: ["ignore", "inherit", "inherit"] });
        c.on("error", (e) => res({ error: e.message }));
        c.on("exit", (code, signal) => res({ code, signal }));
      });
      let part;
      try {
        part = JSON.parse(readFileSync(file, "utf8"));
        if (part?.cell !== `${j.viewport}-${j.theme}` || !Array.isArray(part.records) || !Array.isArray(part.notes)) throw new Error("not this cell's part");
      } catch (e) {
        part = { cell: `${j.viewport}-${j.theme}`, records: [], notes: [], ms: Date.now() - t, error: `the worker wrote no part: ${String(e.message).split("\n")[0]}` };
      }
      // A worker that died (a crash, out of memory, a signal) is a failed cell, whatever it wrote.
      if (exit.error || exit.code !== 0) part.error = [part.error, `the worker ${exit.error ? `could not start: ${exit.error}` : `exited ${exit.code ?? exit.signal}`}`].filter(Boolean).join("; ");
      console.error(`cell ${j.viewport}-${j.theme} shard ${j.shard}: ${part.records.length} records in ${Math.round((Date.now() - t) / 1000)}s${part.error ? ` FAILED ${part.error.slice(0, 400)}` : ""}`);
      parts[at] = part;
    }
  };
  await Promise.all(Array.from({ length: Math.min(workers, jobs.length) }, run));
  const merged = mergeParts(parts, opts.index);
  const coverage = coverageOf(merged.records, picked, cells.map((c) => `${c.viewport}-${c.theme}`));
  const report = { version: 1, at: new Date().toISOString(), all: picked.map(({ id, name, kind, flow, os, locality }) => ({ id, name, kind, flow, os, locality })), workers, shards, coverage, ...merged };
  const md = markdown(report);
  if (flag("json", "")) writeFileSync(resolve(flag("json")), J(report, null, 1));
  if (flag("markdown", "")) writeFileSync(resolve(flag("markdown")), md);
  console.log(md);
  const p1 = count(report.records, "P1");
  const failedCells = report.cells.filter((c) => c.error).length;
  const blocking = gateBlocking(report.records);
  console.log(`integration-connect-ui-matrix: ${report.records.length} records, ${report.cells.length} cells (${failedCells} failed), P1 ${p1}, P2 ${count(report.records, "P2")}, gate-blocking ${blocking.length}`);
  if (!coverage.ok) console.log(`integration-connect-ui-matrix: swept ${coverage.swept} of ${coverage.expected}: ${coverage.missing.length} missing, ${coverage.duplicate.length} twice, ${coverage.unexpected.length} not asked for (first: ${[...coverage.missing, ...coverage.duplicate, ...coverage.unexpected].slice(0, 5).join(", ")})`);
  if (has("gate") && (blocking.length || failedCells || !coverage.ok)) process.exit(1);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((e) => {
    console.error(e.stack ?? e);
    process.exit(2);
  });
}
