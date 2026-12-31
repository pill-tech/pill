// A manifest's result in the connect matrix: its status (pass / warn / fail /
// timeout / env_missing / skipped_os) and its findings, each with a severity
// (P1 must-fix, P2 should-fix, Minor) and a kind the report groups by. The
// gate (`--gate`) fails on any P1 that is not systemic, any install failure of
// a manifest the OS is said to run, and any phantom Connected. A harness that
// crashed on a manifest, a profile row it could not read back and a synthetic
// secret that came back in what the hub says are P1s of their own: a check that
// did not run never passes. `error_copy_jargon` is a P2, report-only.

import { INTERACTIVE_FLOWS, KEYLESS_FLOWS } from "./catalog.mjs";
import { HUB_GAVE_UP, errorJargon, installRootCause } from "./probes.mjs";

/** Toolchain or system program the sandbox lacks: the environment's, not the manifest's (still reported). */
const ENV_CAUSES = new Set(["toolchain_missing", "system_binary_absent"]);
/** Where the node looks for a program (probes.mjs `versionProbe`), as the findings say it. */
const LOOKED_IN = "the node's integrations/bin, the folder pill-node is in (--bin-dir, for Pill's own helpers alone), PATH, then /opt/homebrew/bin, /usr/local/bin, ~/.local/bin and ~/.cargo/bin";
/** A program run that shows the build does not run on this OS. */
const EXEC_P1 = new Set(["wrong_arch", "glibc_too_old", "missing_shared_lib", "broken_shebang", "module_not_found", "crash", "hang", "permission_denied"]);
/** Profile states the client shows as "Connected" (catalog.ts `health`). */
const SAYS_CONNECTED = new Set(["ok"]);

/** Where in `obj` (a dotted path) any of the synthetic `values` comes back, verbatim. Short or digit-only values are left out (a coincidence, not an echo). */
export function secretEchoes(values, obj) {
  const vals = [...new Set((values ?? []).map(String))].filter((v) => v.length >= 10 && !/^\d+$/.test(v));
  if (!vals.length) return [];
  const where = [];
  const walk = (o, path) => {
    if (typeof o === "string") {
      if (vals.some((v) => o.includes(v))) where.push(path || "(root)");
    } else if (Array.isArray(o)) o.forEach((x, i) => walk(x, `${path}[${i}]`));
    else if (o && typeof o === "object") for (const [k, v] of Object.entries(o)) walk(v, path ? `${path}.${k}` : k);
  };
  walk(obj, "");
  return where;
}

/** Whether a manifest's way in keeps a sign-in the matrix can only fake (or leave out). */
export const needsSignIn = (m) => !KEYLESS_FLOWS.has(m.flow) && m.flow !== "local_permission" && m.flow != null;

/**
 * @param {ReturnType<import('./catalog.mjs').describe>} m
 * @param {any} r the steps the orchestrator ran (see integration-connect-matrix.mjs)
 */
export function verdict(m, r, { os = "linux" } = {}) {
  const findings = [];
  const add = (severity, kind, note, extra = {}) => findings.push({ severity, kind, note, ...extra });
  const s = r.steps ?? {};
  let status = "pass";
  const timedOut = Object.entries(s).filter(([, v]) => v && v.timedOut).map(([k]) => k);

  // The harness itself: a crash, or something it said back that must never be said.
  if (r.error) add("P1", "harness_crash", `the matrix crashed on it${Object.keys(s).length ? ` after ${Object.keys(s).join(", ")}` : ""}: ${String(r.error).split("\n")[0].slice(0, 300)}`);
  if (s.secret_echo?.length) add("P1", "secret_echo", `a synthetic secret comes back verbatim in ${s.secret_echo.slice(0, 6).join(", ")}`);

  if (r.unsupported) {
    // Not on this OS: a clean, plain refusal is the pass.
    status = "skipped_os";
    const inst = s.install ?? {};
    if (inst.timedOut) add("P1", "unsupported_os_hang", `install on ${os} hung instead of refusing`);
    else if (inst.installed === true) add("P1", "unsupported_os_installed", `installed on ${os} although os_support is ${m.os.join("+")}`);
    else {
      const why = String(inst.error ?? "");
      if (!why) add("P2", "unsupported_os_silent", `install on ${os} refused with no reason a member could read`);
      else {
        if (!/mac ?os|this (machine|system|computer)|not (offered|available|supported)|only on|runs on/i.test(why)) add("P2", "unsupported_os_unclear", `refusal does not say it is macOS-only: "${why.slice(0, 160)}"`);
        const j = errorJargon(why);
        if (j.length) add("P2", "error_copy_jargon", `install refusal leaks ${j.join(", ")}: "${why.slice(0, 160)}"`);
      }
    }
    if (s.connect?.ok) add("P2", "unsupported_os_connect_accepted", `integration.connect with a ${os} machine as default_node was accepted for a ${m.os.join("+")}-only integration`);
    return { status: findings.some((f) => f.severity === "P1") ? "fail" : status, findings };
  }

  // ---------------------------------------------------------------- install
  const local = m.mode !== "remote_mcp";
  const inst = s.install;
  let installCause = null;
  if (local && inst) {
    if (inst.timedOut) add("P1", "install_timeout", `integration.install did not answer in ${Math.round((inst.ms ?? 0) / 1000)} s`);
    else if (!inst.ok) {
      installCause = installRootCause(inst.error);
      const env = ENV_CAUSES.has(installCause) || (m.strategy === "system_binary" && installCause !== "asset_404");
      const gaveUp = String(inst.error ?? "").includes(HUB_GAVE_UP) ? `the hub gave up waiting for it after ${Math.round((inst.ms ?? 0) / 1000)} s: ` : "";
      add(env ? "P2" : "P1", env ? `env_${installCause}` : `install_${installCause}`, `install failed (${m.strategy}): ${gaveUp}${String(inst.error ?? "no reason given").slice(0, 300)}`);
      const j = errorJargon(inst.error);
      if (j.length) add("P2", "error_copy_jargon", `install error leaks ${j.join(", ")}`);
      if (env) status = "env_missing";
    }
  }

  // ------------------------------------------------------------ program run
  const v = s.version;
  if (local && inst && !inst.ok && v?.found && v.ok && ENV_CAUSES.has(installCause)) {
    add("P2", "install_refused_with_program_on_path", `install refused (${installCause}) although \`${m.program}\` already runs from ${v.path} (looked for in ${LOOKED_IN}): the member is told to install something they have`);
  }
  if (local && inst?.ok && v) {
    if (!v.found && v.cause === "not_linked" && m.program) add("P2", "program_not_linked", `install said ok but \`${m.program}\` is in none of the places the node looks: ${LOOKED_IN}`);
    else if (v.found && EXEC_P1.has(v.cause)) add("P1", `exec_${v.cause}`, `\`${m.program} ${v.args?.join(" ")}\` → ${v.cause}${v.out ? `: ${v.out.slice(0, 200)}` : ""}`);
  }

  // ------------------------------------------------------ connect / profile
  if (s.connect && !s.connect.ok && !s.connect.timedOut) add("P1", "connect_refused", `integration.connect refused: ${String(s.connect.error).slice(0, 240)}`);
  if (s.profile_add && !s.profile_add.ok && !s.profile_add.timedOut) add("P1", "profile_add_refused", `integration.profile_add refused: ${String(s.profile_add.error).slice(0, 240)}`);
  if (s.secrets && !s.secrets.ok && !s.secrets.timedOut) add("P2", "secret_set_refused", `integration.profile_secret_set refused a synthetic value${s.secrets.matched === false ? " (could not satisfy its pattern)" : ""}: ${String(s.secrets.error).slice(0, 200)}`);
  const pre = s.profile_add?.state;
  for (const [step, st] of [["profile_add", pre], ["after_test", s.after_test], ["after_health", s.after_health]]) {
    if (st?.unreadable) add("P1", "profile_row_unreadable", `its profile's row could not be read back (${step}), so no phantom-Connected check ran: ${String(st.error ?? "").slice(0, 200)}`);
  }
  // A row read back only after a wait (profileState's `reads`): a Minor, report-only, so read-after-write lag shows.
  const lag = [["profile_add", pre], ["after_test", s.after_test], ["after_health", s.after_health]].filter(([, st]) => st?.reads > 1 && !st.unreadable);
  if (lag.length) add("Minor", "profile_read_lag", `its profile's row was missing right after the hub's own write and read back only on a later read: ${lag.map(([step, st]) => `${step} ${st.reads} reads`).join(", ")}`);
  if (s.profile_add?.ok && s.profile_add.id && !pre) add("P1", "profile_row_unreadable", "integration.profile_add said ok, yet its row was never read back");
  // No id: nothing after it (secrets, Test connection, the phantom-Connected checks) could run.
  if (s.profile_add?.ok && !s.profile_add.id) add("P1", "profile_row_unreadable", "integration.profile_add said ok, yet its answer named no profile row, so no secret, check or phantom-Connected rule ran");
  if (pre && SAYS_CONNECTED.has(pre.auth_state) && !pre.last_tested_at && needsSignIn(m)) {
    add("P1", "phantom_connected_before_probe", `a new profile is \`${pre.auth_state}\` with no check run yet (last_tested_at empty): Settings shows "Connected" before any probe passed`, { systemic: true });
  }

  // ------------------------------------------------------------------ check
  const t = s.test;
  const post = s.after_test;
  if (t) {
    if (t.timedOut) add("P1", "probe_hang", `integration.profile_test did not answer in ${Math.round((t.ms ?? 0) / 1000)} s (non-TTY hang or a prompt waiting on stdin?)`);
    else if (t.ok === true && needsSignIn(m)) {
      const remoteOpen = s.remote?.cause === "open_without_auth";
      add(remoteOpen ? "P2" : "P1", "phantom_connected_test", `Test connection passed with ${m.secrets.length ? "synthetic secrets" : "no sign-in at all"} (way in \`${m.flow}\`${m.has_test ? "" : ", no test_args"})${remoteOpen ? ": the server answers unsigned" : ""}: "${t.summary ?? ""}"`);
    } else if (t.ok === false) {
      const why = String(t.error ?? "");
      if (/timed out after \d+/i.test(why)) add("P1", "probe_hang", `its check ran to the node's own timeout: ${why.slice(0, 160)} (non-TTY hang or a prompt waiting on stdin?)`);
      if (!needsSignIn(m) && post?.auth_state === "expired") add("P2", "keyless_marked_signed_out", `a keyless tool's failed check is kept as \`expired\` (Settings: "Sign in again") though there is nothing to sign in to: ${why.slice(0, 140)}`);
      // The program itself is missing, never a hint about something else (bsk doctor's "if the extension is not installed, ...").
      const notFound = post?.auth_state === "missing_binary" || /not installed on (?:this|that|its) machine|is not installed where Pill installs it/i.test(why);
      if (inst?.ok && notFound) add("P1", "installed_but_not_found", `installed, yet its check says: ${why.slice(0, 200)}`);
      const j = errorJargon(why);
      if (j.length) add("P2", "error_copy_jargon", `Test connection error leaks ${j.join(", ")}: "${why.slice(0, 160)}"`);
      if (!why.trim()) add("P2", "error_copy_empty", "Test connection failed with no reason");
    }
    if (t.ok === false && post && SAYS_CONNECTED.has(post.auth_state) && needsSignIn(m) && !t.timedOut) {
      // A network failure is held as transient (unreachable only on the second in a row), but a profile that never passed a check is not known good.
      const transient = /ENOTFOUND|lookup .* no such host|does not resolve|could not be reached|dial tcp|timed out|ECONNREFUSED|NETWORK/i.test(String(t.error ?? ""));
      add("P1", transient ? "phantom_connected_after_failed_test_transient" : "phantom_connected_after_failed_test", `Test connection failed${transient ? " (network error, held as transient)" : ""} yet the profile stays \`${post.auth_state}\` (Settings: "Connected")${post.last_tested_at ? "" : ", and nothing is recorded as tested"}: ${String(t.error ?? "").slice(0, 160)}`);
    }
  }
  const later = s.after_health;
  if (later && needsSignIn(m) && t?.ok === false && SAYS_CONNECTED.has(later.auth_state) && !SAYS_CONNECTED.has(post?.auth_state)) {
    add("P1", "phantom_connected_health", `the background health check turned a failing profile back to \`${later.auth_state}\``);
  }

  if (later && post && s.secrets?.ok && /not signed in/i.test(later.auth_reason ?? "") && !/not signed in/i.test(post.auth_reason ?? "")) {
    add("P2", "health_reason_drift", `the background check says "${later.auth_reason}" although a key is kept; Test connection said "${String(post.auth_reason ?? "").slice(0, 100)}"`);
  }

  // ----------------------------------------------------------------- remote
  const rp = s.remote;
  if (rp) {
    if (rp.verdict === "fail") add("P1", `remote_${rp.cause}`, `${rp.url}: ${rp.cause}${rp.initialize?.status ? ` (HTTP ${rp.initialize.status})` : rp.initialize?.error ? ` (${rp.initialize.error})` : ""}`);
    else if (rp.cause === "redirect") add("P1", "remote_redirect", `${rp.url} redirects (${rp.initialize?.status} → ${rp.initialize?.location ?? "?"}); the hub's check follows no redirect`);
    else if (rp.cause === "oauth_discovery_broken" && m.flow === "remote_mcp_oauth") add("P2", "remote_oauth_discovery_broken", `${rp.url}: 401 but no usable authorization-server metadata (${rp.authorization_server?.url ?? "-"} → ${rp.authorization_server?.status ?? "-"})`);
    else if (rp.cause === "ok_oauth_no_resource_metadata") add("Minor", "remote_no_resource_metadata", `${rp.url}: 401 without WWW-Authenticate resource_metadata (RFC 9728); discovery fell back to well-known paths`);
    else if (rp.cause === "handshake_refused" || /^http_/.test(rp.cause ?? "")) add("P2", "remote_handshake_unexpected", `${rp.url}: unsigned initialize answered HTTP ${rp.initialize?.status}`);
    if (rp.authorization_server && rp.authorization_server.status === 200 && m.flow === "remote_mcp_oauth") {
      if (!rp.authorization_server.registration_endpoint) add("Minor", "remote_no_dcr", `${rp.url}: no dynamic client registration endpoint (needs a pre-registered client)`);
      if (!rp.authorization_server.pkce_s256) add("Minor", "remote_no_pkce_advertised", `${rp.url}: S256 PKCE not advertised`);
    }
  }

  const p1 = findings.filter((f) => f.severity === "P1" && !f.systemic);
  if (r.error) status = "fail";
  else if (timedOut.length) status = "timeout";
  else if (status !== "env_missing" && p1.length) status = "fail";
  else if (status === "pass" && findings.some((f) => f.severity === "P2")) status = "warn";
  return { status, findings };
}

/** Whether a run must stop a release (`--gate`). */
export function gateBreaches(results) {
  return results.flatMap((r) =>
    r.findings
      .filter((f) => (f.severity === "P1" && !f.systemic) || /^phantom_/.test(f.kind) || /^install_/.test(f.kind))
      .map((f) => ({ id: r.id, ...f })),
  );
}

/**
 * A breach's reason on one line of a log: a redirect's status and `Location`, a failed step's own words. A server or a
 * program wrote part of it, so no control character or line break of its is kept (a CI log runs a line that begins `::`).
 */
export function noteLine(note, most = 400) {
  const line = String(note ?? "").replace(/[\s\p{Cc}]+/gu, " ").trim();
  return line.length > most ? `${line.slice(0, most)}…` : line;
}

export { INTERACTIVE_FLOWS };
