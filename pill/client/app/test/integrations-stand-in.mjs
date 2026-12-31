// The page's stand-in for what a machine answers with its own CLI, for the Wave B browser tests and screenshot pack
// (integrations-wave-b-e2e.test.mjs, integrations-wave-b-shots.mjs). The demo's stand-in node does not run an
// integration's program, so `integration.install`, `profile_secret_set` / `_clear`, `profile_test`, `owner_step` and
// the extension's steps and reads are answered in the page, on its line to the sync worker, as Track 1's node answers
// them (waves/active #13134); the record's own commands still go to the real hub. `here`: the machine the page says
// it is on, with a host proof (Ruling 44), as the desktop app supplies them; and, since the desktop app's page is
// served by the hub on its own machine, the page reads that machine as the workspace's `local_node` too (the demo's
// hub runs no local node of its own), so `hubIsHere` holds and the extension's rows run from the page as they do there.
//
// The extension's steps and reads are first held to Track 1's hub preconditions (`owners_profile` and `pair_node`,
// hub/src/integrations/extension_pair.rs; waves/active #14327), against the stand-in's own copy of the record: the rows `record`
// seeds (what the test made on the hub before the page loaded, `recordOf`), then each connection and profile the page
// makes, moves or removes, as the hub answers it. So a step that names no profile while 2+ browsers exist is refused,
// as is one with neither a named profile nor a connection machine, and one on a machine that is away (`__wbAway`) or
// that the hub does not know. Each refusal is kept in `__wbRefused`.

const J = JSON.stringify;

/**
 * Track 1's preconditions for one `integration.extension_pair` step or read, as the hub applies them before it asks a
 * machine: the profile named (by id, slug or name, any case), else the only one, else none where there are none; 2+
 * with none named is refused; the machine is that profile's, else the connection's `default_node`; neither is refused.
 * A machine in `away`, or one `record.nodes` does not list, is refused as away. `{ node, profile }`, or `{ refused }`.
 */
export function pairPrecondition(record, args, away = []) {
  const integration = String(args.integration ?? "").trim().toLowerCase();
  const display = integration === "your-browser" ? "Your Browser" : integration;
  // A new browser's checklist, read on a machine named outright before anything is connected there: the checklist
  // alone (`poll`, no profile), on a machine the workspace has.
  const named = args.node ?? args.node_id;
  if (named && (!args.step || args.step === "poll")) {
    if (args.profile) return { refused: "invalid_arg: a `node` is named only to read a new browser's checklist" };
    const n = String(named);
    const known = record.nodes ? record.nodes[n] : n;
    if (!known) return { refused: `no machine \`${n}\` in the workspace` };
    if (away.includes(n)) return { refused: `${known} is away` };
    return { node: n, profile: null };
  }
  const profiles = (record.profiles ?? []).filter((p) => p.integration_id === integration);
  let picked = null;
  if (args.profile) {
    const n = String(args.profile);
    picked = profiles.find((p) => p.id === n || String(p.slug ?? "").toLowerCase() === n.toLowerCase() || String(p.name ?? "").toLowerCase() === n.toLowerCase()) ?? null;
    if (!picked) return { refused: `${integration} has no profile ${JSON.stringify(n)}` };
  } else if (profiles.length === 1) picked = profiles[0];
  else if (profiles.length > 1) return { refused: `name the profile of ${integration} to set up` };
  const node = (picked && picked.node_id) || (record.connections ?? {})[integration] || null;
  if (!node) return { refused: `pick the machine ${display} is set up on first` };
  const known = record.nodes ? record.nodes[node] : node;
  if (!known || away.includes(node)) return { refused: `${typeof known === "string" ? known : node} is away` };
  return { node, profile: picked ? picked.id : null };
}

/**
 * The record as the stand-in starts from it, read from the hub's rows: each connection's machine (by integration, and
 * its id), each profile with its machine, and the machines the hub knows (by id, their names).
 */
export function recordOf(rows) {
  const conns = rows("integration_connection");
  return {
    connections: Object.fromEntries(conns.map((c) => [c.integration_id, c.default_node_id ?? null])),
    connIds: Object.fromEntries(conns.map((c) => [c.id, c.integration_id])),
    profiles: rows("integration_profile").map((p) => ({ id: p.id, integration_id: p.integration_id, node_id: p.node_id ?? null, slug: p.slug, name: p.name })),
    nodes: Object.fromEntries(rows("node").filter((n) => !n.revoked).map((n) => [n.id, n.name])),
  };
}

/**
 * The page's stand-in for the calls a machine answers (see the top). Kept in `globalThis.__wbSent` in order, with
 * every integration command the page sends (the record's too, which still go to the hub). `__wbPoll` is what the
 * extension's poll answers; `__wbFail` names a call to refuse with its reason (a record command too, which then never
 * reaches the hub); `__wbHold` holds one that many milliseconds, or a record command given `true` until
 * `__wbRelease()`; `__wbAway` lists machines that are away.
 */
export const STUB = (o = {}) => `(() => {
  const OWNER = new Set(["integration.install", "integration.profile_secret_set", "integration.profile_secret_clear", "integration.profile_secret_import", "integration.profile_import", "integration.profile_test", "integration.owner_step", "integration.open_privacy_pane", "integration.extension_pair"]);
  // A live sign-in, stood in for only where \`__wbLogin\` says how it goes: the page it opens, and its end (none: it waits).
  const LIVE = new Set(["integration.owner_step_start", "integration.owner_step_poll", "integration.owner_step_cancel"]);
  let polled = 0;
  const READS = new Set(["integration.extension_pair", "integration.profile_secrets_status"]);
  const RECORD = new Set(["integration.connect", "integration.update", "integration.disconnect", "integration.profile_add", "integration.profile_update", "integration.profile_remove"]);
  const sent = (globalThis.__wbSent = []);
  globalThis.__wbFail = {};
  globalThis.__wbAway = [];
  const held = [];
  globalThis.__wbRelease = () => held.splice(0).map((go) => go()).length;
  // A record command the hub is made to refuse, by its name and the arguments it carries (\`{ "integration.set_access":
  // { integration_id: "dia" } }\`), answered here as the hub refuses one; and how long a read takes to answer.
  globalThis.__wbRefuse = {};
  globalThis.__wbReadDelay = 40;
  const refused = (globalThis.__wbRefused = []);
  globalThis.__wbPoll = ${J(o.poll ?? null)};
  const seed = ${J(o.record ?? null)};
  const enforce = !!seed;
  const record = (globalThis.__wbRecord = { connections: { ...(seed?.connections ?? {}) }, connIds: { ...(seed?.connIds ?? {}) }, profiles: [...(seed?.profiles ?? [])], nodes: seed?.nodes ?? null });
  const pairPrecondition = ${pairPrecondition.toString()};
  const kept = {};
  ${o.here ? `globalThis.__pillHere = () => ${J(o.here)}; globalThis.__pillHostProof = async () => "e2e-host-proof";` : ""}
  /** What the hub answered for a record command, taken into the stand-in's copy. */
  const learn = (name, args, output) => {
    const id = output?.row?.id;
    if (name === "integration.connect") {
      if (!(args.integration_id in record.connections) || args.default_node) record.connections[args.integration_id] = args.default_node ?? record.connections[args.integration_id] ?? null;
      if (id) record.connIds[id] = args.integration_id;
    } else if (name === "integration.update" && "default_node" in args) {
      const integration = record.connIds[args.connection];
      if (integration) record.connections[integration] = args.default_node ?? null;
    } else if (name === "integration.disconnect") {
      const integration = record.connIds[args.connection];
      if (integration) {
        delete record.connections[integration];
        record.profiles = record.profiles.filter((p) => p.integration_id !== integration);
      }
    } else if (name === "integration.profile_add" && id) {
      record.profiles.push({ id, integration_id: args.integration_id, node_id: args.node ?? null, slug: args.slug, name: args.name });
    } else if (name === "integration.profile_update") {
      const p = record.profiles.find((x) => x.id === args.profile);
      if (p && args.node) p.node_id = args.node;
      if (p && args.name) p.name = args.name;
    } else if (name === "integration.profile_remove") {
      record.profiles = record.profiles.filter((p) => p.id !== args.profile);
    }
  };
  const pending = new Map();
  /** Track 1's hub preconditions for an extension's step or read: the reason it is refused, or "". */
  const pairRefusal = (args) => {
    if (!enforce) return "";
    const r = pairPrecondition(record, args, globalThis.__wbAway);
    if (r.refused) refused.push({ step: args.step, profile: args.profile ?? null, reason: r.refused });
    return r.refused ?? "";
  };
  const answer = (name, args) => {
    const fail = globalThis.__wbFail[name];
    if (fail) return { ok: false, reason: fail };
    switch (name) {
      case "integration.install": return { ok: true, output: { kind: "integration_installed", ok: true, installed: true, version: "e2e" } };
      case "integration.profile_secret_set":
        kept[args.profile_id] = { ...(kept[args.profile_id] || {}), ...Object.fromEntries(Object.keys(args.secrets || {}).map((k) => [k, true])) };
        return { ok: true, output: { kind: "integration_secrets_saved", ok: true, saved_keys: Object.keys(args.secrets || {}) } };
      case "integration.profile_secret_clear": {
        if (args.node_id && globalThis.__wbAway.includes(args.node_id)) return { ok: false, reason: args.node_id + " is away" };
        const had = Object.keys(kept[args.profile_id] || {});
        delete kept[args.profile_id];
        return { ok: true, output: { kind: "integration_secrets_cleared", ok: true, cleared_keys: had } };
      }
      // A one-click sign-in (Flighty on a Mac): the machine reads the app's token itself; only the keys kept and the
      // account's name come back (\`__wbAccount\`, else a stand-in name).
      case "integration.profile_secret_import":
        kept[args.profile_id] = { ...(kept[args.profile_id] || {}), token: true };
        return { ok: true, output: { kind: "integration_secret_imported", ok: true, saved_keys: ["token"], account_label: globalThis.__wbAccount ?? "Jane Flyer" } };
      // Set up from another integration's profile: the hub or the machine copies the secret, and says its name alone.
      case "integration.profile_import": {
        const name = args.provider === "google" ? "client_secret" : "password";
        kept[args.profile_id] = { ...(kept[args.profile_id] || {}), [name]: true };
        return { ok: true, output: { kind: "integration_secrets_saved", ok: true, saved_keys: [name] } };
      }
      case "integration.profile_test": return { ok: true, output: { kind: "integration_tested", ok: true, summary: "Signed in" } };
      case "integration.open_privacy_pane": return { ok: true, output: { kind: "integration_owner_step", ok: true } };
      case "integration.owner_step_start":
        polled = 0;
        return { ok: true, output: { kind: "integration_owner_step_started", session_id: "ostep_stand_in" } };
      case "integration.owner_step_poll": {
        const { page, end } = globalThis.__wbLogin;
        const over = end && polled++ > 0;
        return { ok: true, output: { kind: "integration_owner_step_events", session_id: args.session_id, seq: polled, state: "running", parsed: { verification_uri: page }, chunks: [], ...(over ? end : {}) } };
      }
      case "integration.owner_step_cancel": return { ok: true, output: { kind: "integration_owner_step_cancelled", cancelled: true } };
      case "integration.owner_step": return { ok: true, output: { kind: "integration_owner_step", ok: true, stdout: "", stderr: "", exit_code: 0 } };
      case "integration.extension_pair": {
        const no = pairRefusal(args);
        if (no) return { ok: false, reason: no };
        if (args.step === "start") return { ok: true, output: { kind: "pair_started", expires_at: Date.now() + 300000 } };
        if (args.step === "test") return { ok: true, output: { kind: "pair_tested", ok: true } };
        return { ok: true, output: { kind: "pair_" + args.step, ok: true } };
      }
    }
    return { ok: true, output: {} };
  };
  const read = (name, args) => {
    // A hub from before \`extension_pair_node\` leaves the machine named unread.
    if (LACKS.includes("extension_pair_node")) args = { ...args, node: undefined, node_id: undefined };
    if (name === "integration.profile_secrets_status") return { value: { keys: kept[args.profile_id] || {} } };
    const no = pairRefusal(args);
    if (no) return { failed: no };
    return { value: globalThis.__wbPoll ?? { kind: "pair_status", helper_installed: false, daemon_running: false, extension_connected: false, paired: false, browsers: [], detected_browsers: [] } };
  };
  const HERE = ${J(o.here ?? null)};
  // Features of the hub's welcome the page is never told of (\`lacks\`): a hub from before them.
  const LACKS = ${J(o.lacks ?? [])};
  // The subscriptions to the workspace's row: what the worker sends for them names \`here\` as its local node.
  const workspaceSubs = new Set();
  const healthSubs = new Set();
  const noteSub = (sub, what) => {
    if (what?.row?.kind === "workspace") workspaceSubs.add(sub);
    if (what?.row?.kind === "health") healthSubs.add(sub);
  };
  // \`__wbTick()\`: the line's status and the machines' health told again as the hub tells them, new objects that say the
  // same but for when each machine was last heard. Answers which of the two it had to tell.
  const last = { worker: null, status: null, health: null, rev: 0 };
  globalThis.__wbTick = () => {
    const tell = (data) => last.worker.dispatchEvent(new MessageEvent("message", { data }));
    const again = (x) => JSON.parse(JSON.stringify(x));
    if (last.health) {
      const v = again(last.health);
      for (const p of v.value.places ?? []) if (p.up === true) p.beat_at = Date.now();
      tell({ op: "values", values: [v], rev: last.rev });
    }
    if (last.status) tell({ op: "status", status: again(last.status) });
    return { health: !!last.health, status: !!last.status };
  };
  // A sync reconnect, as the page sees one: \`__wbBehind(true)\` says the line is no longer caught up (every status the
  // worker sends meanwhile is read so too), \`__wbBehind(false)\` says the worker's last status again, caught up. The
  // worker itself, and the hub, are left as they are.
  let lastStatus = null;
  let behind = false;
  let statusWorker = null;
  globalThis.__wbBehind = (on) => {
    behind = !!on;
    if (statusWorker && lastStatus) statusWorker.dispatchEvent(new MessageEvent("message", { data: { op: "status", status: { ...lastStatus, ...(behind ? { caughtUp: false } : {}) } } }));
    return !!(statusWorker && lastStatus);
  };
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    constructor(...a) {
      super(...a);
      // The hub's answer to a record command, before the page reads it: the stand-in's copy of the record follows.
      // Registered first, so the workspace's row is the desktop app's (\`here\` its local node) before the page sees it.
      this.addEventListener("message", (ev) => {
        try {
          const d = ev.data;
          if (LACKS.length && d?.op === "status" && Array.isArray(d.status?.features)) d.status.features = d.status.features.filter((f) => !LACKS.includes(f));
          if (d?.op === "status" && d.status && ev.isTrusted) {
            statusWorker = this;
            lastStatus = { ...d.status };
            if (behind) d.status.caughtUp = false;
          }
          if (d?.op === "status") Object.assign(last, { worker: this, status: d.status });
          if (d?.op === "values" && ev.isTrusted) last.rev = d.rev;
          if (d?.op === "values" && Array.isArray(d.values)) for (const v of d.values) if (healthSubs.has(v.sub) && Array.isArray(v.value?.places)) Object.assign(last, { worker: this, health: v });
          if (HERE && d?.op === "values" && Array.isArray(d.values)) {
            for (const v of d.values) if (workspaceSubs.has(v.sub) && v.value && typeof v.value === "object" && !Array.isArray(v.value)) v.value.local_node = HERE;
          }
          if (!d || d.op !== "answer" || !d.answer) return;
          const p = pending.get(d.answer.id);
          if (!p) return;
          pending.delete(d.answer.id);
          if (d.answer.ok) learn(p.name, p.args, d.answer.output);
        } catch {}
      });
    }
    postMessage(m, ...rest) {
      try {
        if (m?.op === "sub") noteSub(m.sub, m.what);
        if (m?.op === "subs") for (const x of m.subs ?? []) noteSub(x.sub, x.what);
        if (m && m.op === "cmd" && typeof m.name === "string" && m.name.startsWith("integration.")) {
          const args = JSON.parse(JSON.stringify(m.args ?? {}));
          const entry = { name: m.name, args, at: Date.now() };
          sent.push(entry);
          const no = globalThis.__wbRefuse[m.name];
          if (no && Object.entries(no).every(([k, v]) => entry.args[k] === v)) {
            entry.refused = "refused by the e2e";
            const data = { op: "answer", answer: { id: m.id, ok: false, reason: "The hub refused it (e2e).", rejected: { kind: "invalid", why: "The hub refused it (e2e)." } } };
            setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data })), 40);
            return;
          }
          if (OWNER.has(m.name) || (globalThis.__wbLogin && LIVE.has(m.name))) {
            const a = answer(m.name, m.args || {});
            if (!a.ok) entry.refused = a.reason;
            const data = { op: "answer", answer: a.ok ? { id: m.id, ok: true, rev: 0, output: a.output } : { id: m.id, ok: false, reason: a.reason, rejected: { kind: "invalid", why: a.reason } } };
            // \`__wbHold\`: a call held this long before it is answered (a machine reading an app, a test), for a picture of the wait.
            // A live sign-in's poll waits on its machine a moment, as a real one does.
            setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data })), (globalThis.__wbHold || {})[m.name] ?? (m.name === "integration.owner_step_poll" ? 500 : 40));
            return;
          }
          if (RECORD.has(m.name)) {
            const fail = globalThis.__wbFail[m.name];
            const hold = (globalThis.__wbHold || {})[m.name];
            if (fail || hold) {
              const go = () => {
                if (fail) {
                  entry.refused = fail;
                  this.dispatchEvent(new MessageEvent("message", { data: { op: "answer", answer: { id: m.id, ok: false, reason: fail, rejected: { kind: "invalid", why: fail } } } }));
                  return;
                }
                pending.set(m.id, { name: m.name, args });
                super.postMessage(m, ...rest);
              };
              if (hold === true) held.push(go);
              else setTimeout(go, hold ?? 40);
              return;
            }
            pending.set(m.id, { name: m.name, args });
          }
        }
        if (m && m.op === "get" && m.ask && m.ask.what === "read" && READS.has(m.ask.name)) {
          const entry = { name: "read:" + m.ask.name, args: JSON.parse(JSON.stringify(m.ask.args ?? {})), at: Date.now() };
          sent.push(entry);
          const r = read(m.ask.name, m.ask.args || {});
          if (r.failed) entry.refused = r.failed;
          const data = r.failed ? { op: "reply", req: m.req, failed: r.failed } : { op: "reply", req: m.req, value: r.value };
          setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data })), globalThis.__wbReadDelay);
          return;
        }
      } catch {}
      return super.postMessage(m, ...rest);
    }
  };
})();`;

/**
 * The page's stand-in for a machine's system: every machine the page reads (a node row, and what the catalog says of
 * each) says \`os\`, from \`localStorage["stand-in-os"]\` at load ("macOS", "Linux"; unset: as the hub says). The demo's
 * nodes run on Linux; a Mac's one-click ways are drawn against this.
 */
export const OS_AS = `(() => {
  const os = localStorage.getItem("stand-in-os");
  if (!os) return;
  const mark = (v, depth = 0) => {
    if (!v || typeof v !== "object" || depth > 12) return;
    if (Array.isArray(v)) return void v.forEach((x) => mark(x, depth + 1));
    if ((typeof v.id === "string" && v.id.startsWith("nod_") && "name" in v) || "sandboxes_integrations" in v) v.os = os;
    for (const k in v) if (v[k] && typeof v[k] === "object") mark(v[k], depth + 1);
  };
  const wrap = (fn, self) => (ev) => {
    try {
      mark(ev.data);
    } catch {}
    return fn.call(self, ev);
  };
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    addEventListener(type, fn, ...rest) {
      return super.addEventListener(type, type === "message" && typeof fn === "function" ? wrap(fn, this) : fn, ...rest);
    }
    set onmessage(fn) {
      super.onmessage = typeof fn === "function" ? wrap(fn, this) : fn;
    }
    get onmessage() {
      return super.onmessage;
    }
  };
})();`;
