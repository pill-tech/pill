// A failover chain as the hub itself says one: cloud sandbox providers that run threads, added to a demo's hub in order,
// so `places.targets` offers `sandbox:auto` labelled by them (`Home Sandbox → boat.dev`). Nothing is stood in on the
// page. For the tests and the pictures of the failover badge (failover-picker.test.mjs, failover-shots.mjs, roles).

import { execFileSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;

export const FOUR_CHAIN = ["Home Sandbox", "Home Sandbox Heavy 2", "Home Sandbox Heavy 1", "boat.dev"];

/** A command to the demo's hub, refused or not as it says. */
export const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
/** As `cmd`, thrown when refused. */
export const must = (hub, name, args) => {
  const out = cmd(hub, name, args);
  if (out.ok !== true) throw new Error(`${name} ${J(args)}: ${J(out)}`);
  return out;
};
export const rows = (hub, kind) => {
  const o = JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString());
  return (Array.isArray(o) ? o : (o?.result ?? [])).map((r) => r?.row ?? r);
};

// A provider whose sandboxes run threads (`endpoint`) and that has none now; paused by its operator while `paused` is there.
const PLUGIN = `#!/bin/sh
case "$1" in
  describe) cat "$(dirname "$0")/describe.json" ;;
  list) printf '%s\\n' '{"sandboxes":[],"next":null}' ;;
  count) printf '%s\\n' '{"active":0}' ;;
  warm) printf '%s\\n' '{"bases":[],"next":null}' ;;
  *) if [ -f "$(dirname "$0")/paused" ]; then printf '%s\\n' '{"error":{"code":"provider_paused","message":"paused by operator"}}'; else printf '%s\\n' '{"error":{"code":"unavailable","message":"no room now"}}'; fi; exit 1 ;;
esac
`;

/** Adds the providers in order, in place of the demo's own (it runs threads too, and would come first). Gives their ids by name, the chain's words, `pause` to have its operator pause one from now on and `unpause` to let it go, and `done` to remove what it wrote. */
export function addChain(hub, names = FOUR_CHAIN) {
  for (const p of rows(hub, "workspace")[0].sandbox_providers ?? []) must(hub, "sandbox_provider.remove", { provider: p.id });
  const dir = mkdtempSync(join(tmpdir(), "pill-failover-"));
  names.forEach((name, i) => {
    const plugin = join(dir, `p${i}`, `pill-sandbox-p${i}`);
    mkdirSync(dirname(plugin), { recursive: true });
    writeFileSync(plugin, PLUGIN);
    chmodSync(plugin, 0o755);
    writeFileSync(join(dirname(plugin), "describe.json"), J({ api: 1, name, secrets: [], fields: { active_count: true, live_sandboxes: true }, capabilities: { endpoint: true } }));
    must(hub, "sandbox_provider.add", { kind: "custom", name, plugin });
  });
  const providers = rows(hub, "workspace")[0].sandbox_providers;
  const ids = Object.fromEntries(names.map((n) => [n, providers.find((p) => p.name === n).id]));
  return { ids, full: names.join(" → "), pause: (name) => writeFileSync(join(dir, `p${names.indexOf(name)}`, "paused"), ""), unpause: (name) => rmSync(join(dir, `p${names.indexOf(name)}`, "paused"), { force: true }), done: () => rmSync(dir, { recursive: true, force: true }) };
}
