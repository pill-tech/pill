// Category 1: protocol conformance. The suite's own checks of the Pill
// Sandbox Plugin API (pill/docs/pill-sandbox-plugin-spec.md, v1.1 + v1.2),
// driven as the hub drives a plugin, then `pill-hub plugin test [--live --yes]`
// itself when the test hub is built.

import { randomBytes } from "node:crypto";
import { lstatSync, readFileSync, readlinkSync, existsSync } from "node:fs";
import { join } from "node:path";
import { runCommand } from "../../lib/proc.mjs";
import { sha256 } from "../lib/jobproto.mjs";
import { DESCRIBE_WITHIN_MS } from "../lib/plugin.mjs";
import { skip } from "../lib/scorecard.mjs";
import { box, drop, needLifecycle } from "./common.mjs";

export const id = 1;

const FIELDS = ["active_count", "live_sandboxes", "owning_thread", "image", "age", "resources", "stop_action", "warm_bases"];
// The hub's own list (`CREATE_OPTIONS`, crates/hub/src/sandboxes.rs).
export const CREATE_OPTIONS = ["project", "ttl", "from", "inbound", "isolated", "size", "vcpu", "ram_gb", "gpu", "os", "job", "ephemeral", "endpoint_port"];
// Every `capabilities` flag the hub reads as true or false (`described`, same file).
export const CAPABILITY_FLAGS = ["endpoint", "resume", "endpoint_revoke", "screen", "screen_stream", "screen_vnc", "bind_all_interfaces", "renew", "daemon", "upload_tar"];

export async function run(ctx, cat) {
  const p = ctx.plugin;

  await cat.check("describe", async () => {
    const r = await p.describe();
    cat.metric("describeMs", r.ms);
    if (r.code !== 0 || !r.json) throw new Error(`describe: exit ${r.code}, no JSON`);
    if (r.ms > DESCRIBE_WITHIN_MS) throw new Error(`describe took ${r.ms} ms; the hub gives it ${DESCRIBE_WITHIN_MS}`);
    const d = r.json;
    if (d.api !== 1) throw new Error("`api` is not 1");
    if (typeof d.name !== "string" || !d.name.trim()) throw new Error("no `name`");
    if (!d.fields || typeof d.fields !== "object") throw new Error("no `fields`");
    const unknown = Object.keys(d.fields).filter((k) => !FIELDS.includes(k));
    if (unknown.length) throw new Error(`unknown fields (a hub refuses describe): ${unknown.join(", ")}`);
    if (Object.values(d.fields).some((v) => typeof v !== "boolean")) throw new Error("every field is true or false");
    if (d.secrets !== undefined && (!Array.isArray(d.secrets) || d.secrets.some((s) => !/^[A-Za-z0-9_]+$/.test(s)))) throw new Error("`secrets` names environment variables");
    if (d.create !== undefined && !Array.isArray(d.create)) throw new Error("`create` is a list");
    const caps = d.capabilities ?? {};
    checkCapabilities(caps, d.create ?? []);
    if (d.resources !== undefined) checkResources(d.resources);
    if (d.setup_url !== undefined) checkSetupUrl(d.setup_url);
    if (d.tier !== undefined) checkTier(d.tier);
    const ignored = (d.create ?? []).filter((o) => !CREATE_OPTIONS.includes(o));
    return { detail: `${d.name}: ${Object.entries(d.fields).filter(([, v]) => v).map(([k]) => k).join(", ") || "no optional fields"}; create [${(d.create ?? []).join(", ")}]; capabilities ${JSON.stringify(caps)}${d.resources ? `; resources: ${(d.resources.sizes ?? []).length} sizes, ${(d.resources.gpus ?? []).length} GPUs` : ""}${ignored.length ? `; unknown create options a hub leaves out: ${ignored.join(", ")}` : ""}`, data: { describe: d } };
  });
  if (!p.described) {
    cat.skipAll(["declared-reads", "undeclared-exit-3", "errors-json", "lifecycle", "hub-plugin-test", "secret-non-leak"], "describe_failed", "describe did not answer");
    return;
  }

  await cat.check("declared-reads", async () => {
    if (!ctx.credential) skip("no_credential", "reads ask the provider's account: give --credential-env to check them");
    const f = p.fields();
    const said = [];
    if (f.active_count) {
      const c = await p.ok(["count"]);
      if (!Number.isInteger(c.active) || c.active < 0) throw new Error("count: `active` is not a whole number");
      said.push(`count ${c.active}`);
    }
    if (f.live_sandboxes) {
      const { items, pages } = await p.follow(["list"], "sandboxes");
      if (items.some((s) => typeof s?.id !== "string")) throw new Error("list: an item without `id`");
      said.push(`list ${items.length} in ${pages} page(s)`);
    }
    if (f.warm_bases) {
      const { items, pages } = await p.follow(["warm", "list"], "bases");
      if (items.some((b) => typeof b?.name !== "string" || !b.name)) throw new Error("warm list: an item without `name`");
      said.push(`warm list ${items.length} in ${pages} page(s)`);
    }
    if (!said.length) skip("not_declared", "no read field declared");
    return said.join("; ");
  });

  await cat.check("undeclared-exit-3", async () => {
    const f = p.fields();
    const caps = p.capabilities();
    // A made-up command is arguments pill would never send: exit 2 (`unknown_command` / `bad_args`) or 3
    // (`unsupported`) both hold. Only an undeclared optional spec command must exit 3 (spec: "A command for a
    // field you did not declare exits 3").
    const bogus = ["pill-e2e-frobnicate"];
    const probes = [];
    if (!f.active_count) probes.push(["count"]);
    if (!f.live_sandboxes) probes.push(["list"]);
    if (!f.warm_bases) probes.push(["warm", "list"]);
    if (!f.stop_action) probes.push(["stop", "--", `${ctx.prefix}-none`], ["kill", "--", `${ctx.prefix}-none`]);
    if (!caps.endpoint) probes.push(["endpoint", "--", `${ctx.prefix}-none`, "--port", "8080"]);
    if (!caps.resume) probes.push(["resume", "--", `${ctx.prefix}-none`]);
    const bad = [];
    const b = await p.call(bogus, { probe: true });
    const bogusOk = (b.code === 2 && ["unknown_command", "bad_args"].includes(p.errorCode(b))) || (b.code === 3 && p.errorCode(b) === "unsupported");
    if (!bogusOk) bad.push(`${bogus[0]} → exit ${b.code} ${p.errorCode(b) ?? "(no code)"} (want exit 2 unknown_command/bad_args or exit 3 unsupported)`);
    for (const a of probes) {
      const r = await p.call(a, { probe: true });
      if (r.code !== 3 || p.errorCode(r) !== "unsupported") bad.push(`${a.slice(0, 2).join(" ")} → exit ${r.code} ${p.errorCode(r) ?? "(no code)"}`);
    }
    if (bad.length) throw new Error(`want exit 3 + unsupported: ${bad.join("; ")}`);
    return `${probes.length} undeclared command(s) exit 3 with unsupported; ${bogus[0]} → exit ${b.code} ${p.errorCode(b)}`;
  });

  await cat.check("errors-json", async () => {
    const r = await p.call(["status", "--", `${ctx.prefix}-no-such-sandbox`]);
    if (r.code === 0) throw new Error("status of a sandbox that is not there exited 0");
    if (!r.json?.error?.code) throw new Error(`the error is not JSON on stdout: ${(r.stdout || r.stderr).slice(0, 200)}`);
    if (/^\s+at\s|Traceback \(most recent call last\)|panicked at/m.test(r.stdout)) throw new Error("a stack trace on stdout");
    const bad = await p.call(["status", "--", "-rf"]);
    if (bad.code === 0) throw new Error("an id starting with - was taken");
    return `not there → ${r.json.error.code} (exit ${r.code}); "-rf" as an id → exit ${bad.code} ${p.errorCode(bad) ?? ""}`.trim();
  });

  await cat.check("lifecycle", async () => {
    needLifecycle(ctx);
    let sid = null;
    try {
      const made = await box(ctx, "c1-lifecycle");
      sid = made.id;
      const st = await p.ok(["status", "--", sid]);
      if (st.state !== "running") throw new Error(`status: ${st.state}`);
      // stdin passed through byte for byte (binary), stdout and stderr apart, exit codes exact.
      const bin = randomBytes(256 * 1024);
      const cat_ = await p.call(["exec", "--", sid, "cat"], { stdin: bin, timeoutMs: 120_000 });
      if (cat_.code !== 0 || sha256(cat_.stdoutBytes) !== sha256(bin)) throw new Error(`binary stdin → stdout changed (${cat_.stdoutBytes.length} of ${bin.length} bytes back)`);
      const split = await p.call(["exec", "--", sid, "sh", "-c", "echo out; echo err >&2; exit 7"]);
      if (split.code !== 7 || split.stdout.trim() !== "out" || !split.stderr.includes("err") || split.stdout.includes("err")) throw new Error(`split streams/exit: exit ${split.code}, stdout ${JSON.stringify(split.stdout.slice(0, 60))}`);
      const codes = [];
      for (const c of [0, 1, 42, 255]) {
        const r = await p.call(["exec", "--", sid, "sh", "-c", `exit ${c}`]);
        if (r.code !== c) throw new Error(`exit ${c} came back as ${r.code}`);
        codes.push(c);
      }
      // sync: nested folders, a symlink, modes, a binary file.
      const mk = await p.call(["exec", "--", sid, "sh", "-c", "mkdir -p e2e/a/b/c && printf deep > e2e/a/b/c/f.txt && chmod 750 e2e/a/b && chmod 640 e2e/a/b/c/f.txt && ln -sf b/c/f.txt e2e/a/link && printf '\\000\\001\\002' > e2e/bin.dat && printf run > e2e/x.sh && chmod 755 e2e/x.sh"]);
      if (mk.code !== 0) throw new Error(`making the sync tree: exit ${mk.code}: ${mk.stderr.slice(0, 200)}`);
      const to = ctx.run.dir("artifacts", "c1-sync");
      const s = await p.ok(["sync", "--to", to, "--", sid], { timeoutMs: 300_000 });
      if (!Number.isInteger(s.bytes)) throw new Error("sync: no `bytes`");
      const f = join(to, "e2e/a/b/c/f.txt");
      if (!existsSync(f) || readFileSync(f, "utf8") !== "deep") throw new Error("sync: the nested file did not come back");
      const link = join(to, "e2e/a/link");
      if (!lstatSync(link).isSymbolicLink() || readlinkSync(link) !== "b/c/f.txt") throw new Error("sync: the symlink did not come back as a symlink to b/c/f.txt");
      const mode = (pth) => (lstatSync(join(to, pth)).mode & 0o777).toString(8);
      const modes = { "e2e/a/b": mode("e2e/a/b"), "e2e/a/b/c/f.txt": mode("e2e/a/b/c/f.txt"), "e2e/x.sh": mode("e2e/x.sh") };
      if (modes["e2e/x.sh"] !== "755" || modes["e2e/a/b/c/f.txt"] !== "640" || modes["e2e/a/b"] !== "750") throw new Error(`sync: modes changed: ${JSON.stringify(modes)}`);
      if (!readFileSync(join(to, "e2e/bin.dat")).equals(Buffer.from([0, 1, 2]))) throw new Error("sync: the binary file changed");
      // destroy, twice: idempotent.
      const d1 = await p.ok(["destroy", "--", sid]);
      const d2 = await p.ok(["destroy", "--", sid]);
      if (d1.state !== "destroyed" || d2.state !== "destroyed") throw new Error("destroy is not idempotent");
      const after = await p.call(["status", "--", sid]);
      const gone = p.errorCode(after) === "not_found" || after.json?.state === "destroyed";
      if (!gone) throw new Error(`status after destroy: ${JSON.stringify(after.json).slice(0, 120)}`);
      sid = null;
      return `create → running; binary stdin ${bin.length} B intact; stdout/stderr apart; exits ${codes.join("/")}; sync ${s.bytes} B (nested, symlink, modes ${JSON.stringify(modes)}); destroy ×2 idempotent`;
    } finally {
      await drop(ctx, sid);
    }
  });

  await cat.check("hub-plugin-test", async () => {
    if (!ctx.hubBuild?.hub) skip("needs_hub_build", "pill-hub is not in --bin-dir");
    const live = ctx.mode !== "static";
    // Before SP-0b, `pill-hub plugin test` hands the key only under the names describe.secrets gives (main.rs),
    // never as PILL_SANDBOX_CREDENTIAL: a plugin naming 0 or 2+ gets no key there, through no fault of its own.
    const names = p.secretNames;
    if (live && names.length !== 1 && !ctx.hub?.sp0b?.present) skip("hub_plugin_test_secret_env_gap", `describe.secrets names ${names.length} variables; this hub's \`plugin test\` gives the key only under a declared name (fixed in Wave SP-0b)`);
    if (live && ctx.aborted) throw new Error("aborting");
    const env = ctx.run.env();
    // The plugin's secrets as `plugin test` reads them: by the names describe gives.
    // Without --live, `plugin test` only reads (count, list, warm list): the key is safe to give it.
    if (ctx.credential) for (const n of names) env[n] = ctx.credential;
    if (live) ctx.conformance.ran = true;
    const call = runCommand(ctx.hubBuild.bins.hub, ["plugin", "test", p.program, ...(live ? ["--live", "--yes"] : [])], { env, timeoutMs: 600_000, signal: null });
    // An abort waits for it (its create, and its own destroy) before the sweep.
    ctx.inflight.add(call);
    let r;
    try {
      r = await call;
    } finally {
      ctx.inflight.delete(call);
    }
    // The sandbox it made, by the id it printed (`pass create: <id>`): the sweep's to check.
    for (const m of r.stdout.matchAll(/^(?:pass|FAIL) create: (\S+)\s*$/gm)) if (!/\s/.test(m[1]) && m[1].length < 200) ctx.conformance.ids.push(m[1]);
    const out = ctx.secrets.redact(r.stdout);
    if (ctx.secrets.leaks(r.stdout) || ctx.secrets.leaks(r.stderr)) throw new Error("pill-hub plugin test printed a secret");
    const fails = out.split("\n").filter((l) => l.startsWith("FAIL"));
    if (r.code !== 0) throw new Error(`pill-hub plugin test${live ? " --live --yes" : ""}: exit ${r.code}; ${fails.join("; ").slice(0, 600) || (r.stderr || out).slice(-400)}`);
    const passes = out.split("\n").filter((l) => l.startsWith("pass")).length;
    return `pill-hub plugin test${live ? " --live --yes" : ""}: ${passes} checks pass, "${out.trim().split("\n").pop()}"`;
  });

  await cat.check("secret-non-leak", async () => {
    if (!ctx.credential) skip("no_credential", "no credential to look for");
    const leaks = p.stats.leaks;
    if (leaks.length) throw new Error(`${leaks.length} call(s) printed a secret back: ${leaks.map((l) => `${l.command} (${l.where})`).join(", ")}`);
    return `${p.stats.calls} calls so far, none printed the credential (or any endpoint key) back`;
  });
}

/** As the hub's check_setup_url: an https:// page with a real host, no user, no spaces. */
function checkSetupUrl(url) {
  if (typeof url !== "string") throw new Error("setup_url is an https:// address, as text");
  const t = url.trim();
  if (/[\s\u0000-\u001f]/.test(t)) throw new Error("setup_url holds spaces or control characters");
  let u;
  try {
    u = new URL(t);
  } catch {
    throw new Error("setup_url is not a URL");
  }
  if (u.protocol !== "https:") throw new Error("setup_url is not https://");
  if (u.username || u.password) throw new Error("setup_url names a user");
  if (!(u.hostname === "localhost" || /^[a-z0-9-]+(\.[a-z0-9-]+)+$/i.test(u.hostname))) throw new Error("setup_url has no real host");
}

/** `capabilities`, and the `create` options that need one, as the hub refuses them (`described`). */
export function checkCapabilities(caps, create) {
  if (!caps || typeof caps !== "object" || Array.isArray(caps)) throw new Error("`capabilities` is an object");
  for (const k of CAPABILITY_FLAGS) if (caps[k] !== undefined && typeof caps[k] !== "boolean") throw new Error(`capabilities.${k} is true or false`);
  if (caps.closed_inbound !== undefined) {
    if (typeof caps.closed_inbound !== "string" || !/^[A-Za-z0-9_.:][A-Za-z0-9_.:-]{0,63}$/.test(caps.closed_inbound)) throw new Error("capabilities.closed_inbound is 1-64 of [A-Za-z0-9_.:-], not starting with -");
    if (!create.includes("inbound")) throw new Error("capabilities.closed_inbound needs `inbound` in create");
  }
  if (create.includes("endpoint_port") && !caps.endpoint) throw new Error("`endpoint_port` in create needs capabilities.endpoint");
}

/** The PluginTier shape (docs/plugins/channel.md, "Plans"). */
function checkTier(t) {
  if (!t || typeof t !== "object") throw new Error("tier is an object");
  for (const k of ["id", "label"]) if (typeof t[k] !== "string" || !t[k]) throw new Error(`tier.${k} is text`);
  if (t.source !== undefined && !["api", "webhook", "config", "unknown"].includes(t.source)) throw new Error("tier.source is api, webhook, config or unknown");
  if (t.available !== undefined && (!Array.isArray(t.available) || t.available.some((x) => typeof x !== "string"))) throw new Error("tier.available is a list of feature keys");
  if (t.unavailable !== undefined && (!Array.isArray(t.unavailable) || t.unavailable.some((x) => !x || typeof x.feature !== "string"))) throw new Error("tier.unavailable is a list of {feature, label, reason}");
}

function checkResources(r) {
  if (typeof r !== "object" || r === null) throw new Error("describe.resources is an object");
  if (r.sizes !== undefined) {
    if (!Array.isArray(r.sizes)) throw new Error("resources.sizes is a list");
    for (const s of r.sizes) if (typeof s?.name !== "string" || !s.name) throw new Error("a resources.sizes item without `name`");
  }
  for (const k of ["max_vcpu", "max_ram_gb", "default_vcpu", "default_ram_gb"]) if (r[k] !== undefined && !(typeof r[k] === "number" && r[k] > 0)) throw new Error(`resources.${k} is a positive number`);
  if (r.default_vcpu && r.max_vcpu && r.default_vcpu > r.max_vcpu) throw new Error("resources.default_vcpu is past max_vcpu");
  if (r.default_ram_gb && r.max_ram_gb && r.default_ram_gb > r.max_ram_gb) throw new Error("resources.default_ram_gb is past max_ram_gb");
  if (r.gpus !== undefined && (!Array.isArray(r.gpus) || r.gpus.some((g) => typeof g !== "string" || !g))) throw new Error("resources.gpus is a list of GPU names");
  if (r.templates !== undefined) {
    // As the hub keeps them (`SandboxResources::sanitized`): any other is dropped there.
    if (!Array.isArray(r.templates)) throw new Error("resources.templates is a list of template names");
    if (r.templates.length > 32) throw new Error("resources.templates is at most 32 names");
    for (const t of r.templates) {
      if (typeof t !== "string" || !/^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/.test(t)) throw new Error(`resources.templates: ${JSON.stringify(t)} is not a template name`);
      if (/^(macos|windows|gpu|gpu-.*)$/i.test(t)) throw new Error(`resources.templates: "${t}" is reserved (ask macOS by --os, a GPU by --gpu)`);
    }
    if (new Set(r.templates.map((t) => t.toLowerCase())).size !== r.templates.length) throw new Error("resources.templates names one twice");
  }
}
