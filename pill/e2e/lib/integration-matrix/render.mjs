// The connect matrix's Markdown scorecard: totals, findings by severity and
// root cause, every P1/P2 with its repro, the static UX/nativeness audit, the
// owner's connected built-ins, and the live-auth (Tier 3) candidates.

import { tally } from "./catalog.mjs";
import { diskLine } from "./disk.mjs";

const esc = (s) => String(s ?? "").replace(/\|/g, "\\|").replace(/\n/g, " ");
const row = (cells) => `| ${cells.map(esc).join(" | ")} |`;
const table = (head, rows) => [row(head), row(head.map(() => "---")), ...rows.map(row)].join("\n");

/** The Markdown report of a run (`report` as integration-connect-matrix.mjs writes it). */
export function renderMarkdown(report) {
  const { results, environment, totals } = report;
  const out = [];
  out.push(`# Integration connect matrix — ${report.os} (${report.tier === "1" ? "Tier 1" : report.tier})`);
  out.push("");
  out.push(table(["Key", "Value"], [
    ["Run", report.run_id],
    ["Commit", environment.commit ?? "-"],
    ["Started", report.started_at],
    ["Took", `${Math.round(report.ms / 1000)} s`],
    ["Host", `${environment.platform}/${environment.arch} · ${environment.os_release ?? ""}`],
    ["Disk", environment.disk ? diskLine(environment.disk) : "-"],
    ["Toolchains", Object.entries(environment.toolchains ?? {}).map(([k, v]) => `${k} ${v ?? "absent"}`).join(" · ")],
    ["Hub catalog", `${environment.hub_catalog_entries ?? "?"} entries`],
    ["Node", `${environment.node_capabilities ? JSON.stringify(environment.node_capabilities) : "-"}`],
    ["Concurrency", report.concurrency],
  ]));
  out.push("");
  out.push("## Totals");
  out.push("");
  out.push(table(["Status", "Count"], Object.entries(totals.by_status).map(([k, v]) => [k, v])));
  out.push("");
  out.push(table(["Severity", "Findings", "Manifests"], ["P1", "P2", "Minor"].map((s) => [s, totals.by_severity[s]?.findings ?? 0, totals.by_severity[s]?.manifests ?? 0])));
  out.push("");
  if (report.gate) out.push(`**Gate:** ${report.gate.breaches.length ? `FAIL — ${report.gate.breaches.length} breach(es)` : "PASS"}\n`);

  const crashed = results.filter((r) => r.error);
  if (crashed.length) {
    out.push(`## Harness errors (${crashed.length})`);
    out.push("");
    out.push("The matrix crashed on these: each is a P1 (`harness_crash`), the steps it ran before are in the JSON.");
    out.push("");
    for (const r of crashed) out.push(`- \`${r.id}\` (after ${Object.keys(r.steps ?? {}).join(", ") || "no step"}): \`${esc(String(r.error).split("\n")[0].slice(0, 300))}\``);
    out.push("");
  }

  out.push("## Live findings by kind");
  out.push("");
  const byKind = {};
  for (const r of results) for (const f of r.findings) (byKind[`${f.severity}\u0000${f.kind}`] ??= []).push(r.id);
  const kinds = Object.entries(byKind).sort((a, b) => a[0].localeCompare(b[0]) || b[1].length - a[1].length);
  out.push(table(["Severity", "Kind", "Count", "Manifests"], kinds.map(([k, ids]) => {
    const [sev, kind] = k.split("\u0000");
    return [sev, kind, ids.length, ids.length > 14 ? `${ids.slice(0, 14).join(", ")} … +${ids.length - 14}` : ids.join(", ")];
  })));
  out.push("");

  out.push("## Install root causes");
  out.push("");
  const inst = results.filter((r) => r.steps?.install && !r.unsupported && r.mode !== "remote_mcp");
  out.push(table(["Strategy", "Tried", "Installed", "Failed", "Timed out"], Object.keys(tally(inst, "strategy")).map((s) => {
    const xs = inst.filter((r) => r.strategy === s);
    return [s, xs.length, xs.filter((r) => r.steps.install.ok).length, xs.filter((r) => !r.steps.install.ok && !r.steps.install.timedOut).length, xs.filter((r) => r.steps.install.timedOut).length];
  })));
  out.push("");

  for (const sev of ["P1", "P2"]) {
    const rs = results.filter((r) => r.findings.some((f) => f.severity === sev && !f.systemic));
    out.push(`## Every ${sev} (${rs.length} manifests)`);
    out.push("");
    for (const r of rs) {
      out.push(`### \`${r.id}\` — ${r.strategy} · ${r.mode} · ${r.flow ?? "-"}`);
      for (const f of r.findings.filter((f) => f.severity === sev && !f.systemic)) out.push(`- **${f.kind}**: ${f.note}`);
      out.push(`- repro: \`${r.repro}\``);
      out.push("");
    }
  }
  const systemic = results.flatMap((r) => r.findings.filter((f) => f.systemic).map((f) => ({ id: r.id, ...f })));
  if (systemic.length) {
    out.push("## Systemic findings");
    out.push("");
    for (const [kind, xs] of Object.entries(Object.groupBy(systemic, (f) => f.kind))) out.push(`- **${xs[0].severity} ${kind}** (${xs.length} manifests): ${xs[0].note}`);
    out.push("");
  }

  out.push("## Owner's connected built-ins");
  out.push("");
  out.push(table(["Integration", "Status", "Install", "Check", "State after check", "Findings"], (report.owner_connected ?? []).map((id) => {
    const r = results.find((x) => x.id === id);
    if (!r) return [id, "not in run", "", "", "", ""];
    const s = r.steps ?? {};
    return [id, r.status, r.mode === "remote_mcp" ? "hosted" : s.install ? (s.install.ok ? `ok ${s.install.version ?? ""}` : "failed") : "-", s.test ? (s.test.ok ? "passed" : s.test.timedOut ? "hung" : "failed") : "-", s.after_test?.auth_state ?? "-", r.findings.filter((f) => f.severity !== "Minor").map((f) => `${f.severity} ${f.kind}`).join("; ") || "none"];
  })));
  out.push("");

  out.push("## Static UX & nativeness audit (all manifests)");
  out.push("");
  const st = report.static ?? [];
  const sk = {};
  for (const x of st) for (const n of x.notes) (sk[`${n.severity}\u0000${n.kind}`] ??= new Set()).add(x.id);
  out.push(table(["Severity", "Kind", "Count", "Manifests"], Object.entries(sk).sort((a, b) => a[0].localeCompare(b[0])).map(([k, set]) => {
    const ids = [...set];
    const [sev, kind] = k.split("\u0000");
    return [sev, kind, ids.length, ids.length > 12 ? `${ids.slice(0, 12).join(", ")} … +${ids.length - 12}` : ids.join(", ")];
  })));
  out.push("");

  out.push("## Tier 3 live-auth candidates");
  out.push("");
  out.push(table(["Integration", "Way in", "Why", "Needs"], (report.tier3 ?? []).map((c) => [c.id, c.flow, c.why, c.needs])));
  out.push("");

  out.push("## Every manifest");
  out.push("");
  out.push(table(["Id", "Status", "Strategy", "Mode", "Flow", "Install", "Check", "State", "Version run", "ms"], results.map((r) => {
    const s = r.steps ?? {};
    return [r.id, r.status, r.strategy, r.mode, r.flow ?? "-", r.unsupported ? "n/a (os)" : r.mode === "remote_mcp" ? (s.remote?.cause ?? "-") : s.install ? (s.install.ok ? "ok" : s.install.timedOut ? "timeout" : "fail") : "-", s.test ? (s.test.ok ? "pass" : s.test.timedOut ? "hang" : "fail") : "-", s.after_test?.auth_state ?? "-", s.version ? s.version.cause : "-", r.ms ?? ""];
  })));
  out.push("");
  return out.join("\n");
}
